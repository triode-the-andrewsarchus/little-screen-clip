//! X11 RandR monitor discovery, DPI scaling, EWMH single-instance focus, and centering.

use super::{Placement, SCREEN_FRACTION};
use eframe::egui::{Pos2, Vec2};
use std::time::{Duration, Instant};
use x11rb::connection::Connection as _;
use x11rb::protocol::{
    randr::ConnectionExt as _,
    xproto::{
        self, Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ConfigureWindowAux,
        ConnectionExt as _, MapState, Window,
    },
};
use x11rb::rust_connection::RustConnection;

const WORKBENCH_CLASS: &str = "little-clip-workbench";

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_CLASS,
        RESOURCE_MANAGER,
        _XSETTINGS_SETTINGS,
        STRING,
        _NET_ACTIVE_WINDOW,
        _NET_SUPPORTING_WM_CHECK,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_WM_PID,
        _NET_CLIENT_LIST,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MonitorRect {
    name: Option<Atom>,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

impl MonitorRect {
    fn contains(self, px: i32, py: i32) -> bool {
        px >= self.x
            && py >= self.y
            && px
                < self
                    .x
                    .saturating_add(i32::try_from(self.width).unwrap_or(i32::MAX))
            && py
                < self
                    .y
                    .saturating_add(i32::try_from(self.height).unwrap_or(i32::MAX))
    }
}

fn connect_with_atoms() -> Result<(RustConnection, usize, Atoms), String> {
    let (conn, screen_num) = RustConnection::connect(None).map_err(|e| e.to_string())?;
    let atoms = Atoms::new(&conn)
        .map_err(|e| e.to_string())?
        .reply()
        .map_err(|e| e.to_string())?;
    Ok((conn, screen_num, atoms))
}

pub(super) fn discover_placement() -> Result<Placement, String> {
    let (conn, screen_num, atoms) = connect_with_atoms()?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;

    let monitors = query_monitors(&conn, root, screen);
    let focus = query_focus_point(&conn, root, &atoms);
    let monitor =
        select_monitor(&monitors, focus).ok_or_else(|| "No active X11 monitor".to_owned())?;
    let scale = resolve_scale(&conn, screen_num, root, &atoms);
    Ok(placement_for_monitor(monitor, scale))
}

pub(super) fn focus_existing() {
    let Ok((conn, screen_num, atoms)) = connect_with_atoms() else {
        return;
    };
    let root = conn.setup().roots[screen_num].root;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut target = None;
    while Instant::now() < deadline {
        target = find_workbench_window(&conn, root, &atoms, None, false);
        if target.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let Some(win) = target else { return };
    activate_window(&conn, root, win, &atoms);
}

pub(super) fn center_when_mapped(physical_pos: (i32, i32)) {
    std::thread::spawn(move || {
        let Ok((conn, screen_num, atoms)) = connect_with_atoms() else {
            return;
        };
        let root = conn.setup().roots[screen_num].root;
        let pid = std::process::id();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Some(win) = find_workbench_window(&conn, root, &atoms, Some(pid), true) {
                // Move-only: AGENTS.md forbids resizing an already mapped workbench popup.
                let _ = conn.configure_window(
                    win,
                    &ConfigureWindowAux::new()
                        .x(physical_pos.0)
                        .y(physical_pos.1),
                );
                let _ = conn.flush();
                return;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    });
}

fn query_monitors(
    conn: &RustConnection,
    root: Window,
    screen: &xproto::Screen,
) -> Vec<MonitorRect> {
    if let Ok(cookie) = conn.randr_get_monitors(root, true)
        && let Ok(reply) = cookie.reply()
    {
        let active: Vec<MonitorRect> = reply
            .monitors
            .into_iter()
            .filter(|mon| mon.width > 0 && mon.height > 0)
            .map(|mon| MonitorRect {
                name: Some(mon.name),
                x: i32::from(mon.x),
                y: i32::from(mon.y),
                width: u32::from(mon.width),
                height: u32::from(mon.height),
                primary: mon.primary,
            })
            .collect();
        if !active.is_empty() {
            return active;
        }
    }
    if let Ok(cookie) = conn.randr_get_screen_resources_current(root)
        && let Ok(res) = cookie.reply()
    {
        let primary_output = conn
            .randr_get_output_primary(root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.output);
        let crtcs: Vec<MonitorRect> = res
            .crtcs
            .into_iter()
            .filter_map(|crtc| conn.randr_get_crtc_info(crtc, res.config_timestamp).ok())
            .filter_map(|cookie| cookie.reply().ok())
            .filter(|info| info.width > 0 && info.height > 0)
            .map(|info| MonitorRect {
                name: None,
                x: i32::from(info.x),
                y: i32::from(info.y),
                width: u32::from(info.width),
                height: u32::from(info.height),
                primary: primary_output.is_some_and(|p| info.outputs.contains(&p)),
            })
            .collect();
        if !crtcs.is_empty() {
            return crtcs;
        }
    }
    vec![MonitorRect {
        name: None,
        x: 0,
        y: 0,
        width: u32::from(screen.width_in_pixels),
        height: u32::from(screen.height_in_pixels),
        primary: true,
    }]
}

fn query_focus_point(conn: &RustConnection, root: Window, atoms: &Atoms) -> Option<(i32, i32)> {
    if let Some(active) = read_cardinal_u32(conn, root, atoms._NET_ACTIVE_WINDOW, AtomEnum::WINDOW)
        && active != x11rb::NONE
        && let Some(geom) = conn.get_geometry(active).ok().and_then(|c| c.reply().ok())
        && let Some(coords) = conn
            .translate_coordinates(
                active,
                root,
                i16::try_from(geom.width / 2).unwrap_or(0),
                i16::try_from(geom.height / 2).unwrap_or(0),
            )
            .ok()
            .and_then(|c| c.reply().ok())
    {
        return Some((i32::from(coords.dst_x), i32::from(coords.dst_y)));
    }
    conn.query_pointer(root)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|ptr| (i32::from(ptr.root_x), i32::from(ptr.root_y)))
}

fn resolve_scale(conn: &RustConnection, screen: usize, root: Window, atoms: &Atoms) -> f32 {
    let override_scale = std::env::var("WINIT_X11_SCALE_FACTOR").unwrap_or_default();
    if let Ok(scale) = override_scale.trim().parse::<f32>()
        && scale.is_finite()
        && scale > 0.0
    {
        return scale.clamp(0.5, 8.0);
    }
    // winit uses XSETTINGS before the resource database when mapping the window.
    if !override_scale.eq_ignore_ascii_case("randr")
        && let Some(dpi) = query_xsettings_dpi(conn, screen, atoms._XSETTINGS_SETTINGS)
    {
        return (dpi / 96.0).clamp(0.5, 8.0);
    }
    if let Ok(cookie) = conn.get_property(
        false,
        root,
        atoms.RESOURCE_MANAGER,
        atoms.STRING,
        0,
        64 * 1024,
    ) && let Ok(reply) = cookie.reply()
        && let Ok(text) = std::str::from_utf8(&reply.value)
        && let Some(dpi) = parse_xft_dpi(text)
    {
        return (dpi / 96.0).clamp(0.5, 8.0);
    }
    1.0
}

fn query_xsettings_dpi(conn: &RustConnection, screen: usize, property: Atom) -> Option<f32> {
    let selection = conn
        .intern_atom(true, format!("_XSETTINGS_S{screen}").as_bytes())
        .ok()?
        .reply()
        .ok()?
        .atom;
    if selection == x11rb::NONE {
        return None;
    }
    let owner = conn
        .get_selection_owner(selection)
        .ok()?
        .reply()
        .ok()?
        .owner;
    if owner == x11rb::NONE {
        return None;
    }
    let reply = conn
        .get_property(false, owner, property, property, 0, 16 * 1024)
        .ok()?
        .reply()
        .ok()?;
    if reply.format != 8 || reply.bytes_after != 0 {
        return None;
    }
    parse_xsettings_dpi(&reply.value)
}

fn parse_xsettings_dpi(data: &[u8]) -> Option<f32> {
    let little_endian = match data.first()? {
        b'l' => true,
        b'B' => false,
        _ => cfg!(target_endian = "little"),
    };
    let word = |bytes| {
        if little_endian {
            u32::from_le_bytes(bytes)
        } else {
            u32::from_be_bytes(bytes)
        }
    };
    let count = word(data.get(8..12)?.try_into().ok()?);
    let mut settings = data.get(12..)?;
    for _ in 0..count {
        let (header, setting) = settings.split_first_chunk::<4>()?;
        let name_len = if little_endian {
            u16::from_le_bytes([header[2], header[3]])
        } else {
            u16::from_be_bytes([header[2], header[3]])
        };
        let name_len = usize::from(name_len);
        let name = setting.get(..name_len)?;
        // Names are padded to four bytes and followed by the last-change serial.
        let value = setting.get(name_len.next_multiple_of(4) + 4..)?;
        if name == b"Xft/DPI" {
            let dpi = word(*value.first_chunk()?) as i32;
            return (header[0] == 0 && dpi > 0).then_some(dpi as f32 / 1024.0);
        }
        let value_len = match header[0] {
            0 => 4,
            1 => {
                let len = usize::try_from(word(*value.first_chunk()?)).ok()?;
                4usize.checked_add(len.checked_next_multiple_of(4)?)?
            }
            2 => 8,
            _ => return None,
        };
        settings = value.get(value_len..)?;
    }
    None
}

fn find_workbench_window(
    conn: &RustConnection,
    root: Window,
    atoms: &Atoms,
    expected_pid: Option<u32>,
    require_viewable: bool,
) -> Option<Window> {
    let mut candidates = read_window_list(conn, root, atoms._NET_CLIENT_LIST);
    if candidates.is_empty()
        && let Some(tree) = conn.query_tree(root).ok().and_then(|c| c.reply().ok())
    {
        candidates = tree.children;
    }
    candidates
        .into_iter()
        .find(|&win| matches_workbench_window(conn, win, atoms, expected_pid, require_viewable))
}

fn matches_workbench_window(
    conn: &RustConnection,
    win: Window,
    atoms: &Atoms,
    expected_pid: Option<u32>,
    require_viewable: bool,
) -> bool {
    let Some(reply) = conn
        .get_property(false, win, atoms.WM_CLASS, atoms.STRING, 0, 256)
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return false;
    };
    if !wm_class_matches(&reply.value) {
        return false;
    }
    if let Some(pid) = expected_pid
        && read_cardinal_u32(conn, win, atoms._NET_WM_PID, AtomEnum::CARDINAL) != Some(pid)
    {
        return false;
    }
    if require_viewable {
        let Some(attrs) = conn
            .get_window_attributes(win)
            .ok()
            .and_then(|c| c.reply().ok())
        else {
            return false;
        };
        if attrs.map_state != MapState::VIEWABLE {
            return false;
        }
    }
    true
}

fn activate_window(conn: &RustConnection, root: Window, win: Window, atoms: &Atoms) {
    if read_cardinal_u32(conn, root, atoms._NET_SUPPORTING_WM_CHECK, AtomEnum::WINDOW).is_none() {
        let _ = conn.configure_window(
            win,
            &ConfigureWindowAux::new().stack_mode(xproto::StackMode::ABOVE),
        );
        let _ = conn.set_input_focus(xproto::InputFocus::PARENT, win, x11rb::CURRENT_TIME);
        let _ = conn.flush();
        return;
    }
    let target_desktop = read_cardinal_u32(conn, win, atoms._NET_WM_DESKTOP, AtomEnum::CARDINAL);
    let current_desktop =
        read_cardinal_u32(conn, root, atoms._NET_CURRENT_DESKTOP, AtomEnum::CARDINAL);
    let mask = xproto::EventMask::SUBSTRUCTURE_REDIRECT | xproto::EventMask::SUBSTRUCTURE_NOTIFY;
    if let (Some(target), Some(current)) = (target_desktop, current_desktop)
        && target != u32::MAX
        && target != current
    {
        let switch = ClientMessageEvent::new(
            32,
            root,
            atoms._NET_CURRENT_DESKTOP,
            ClientMessageData::from([target, x11rb::CURRENT_TIME, 0, 0, 0]),
        );
        let _ = conn.send_event(false, root, mask, switch);
    }
    let focus = ClientMessageEvent::new(
        32,
        win,
        atoms._NET_ACTIVE_WINDOW,
        ClientMessageData::from([2, x11rb::CURRENT_TIME, 0, 0, 0]),
    );
    let _ = conn.send_event(false, root, mask, focus);
    let _ = conn.flush();
}

fn read_cardinal_u32(
    conn: &RustConnection,
    win: Window,
    prop: Atom,
    kind: AtomEnum,
) -> Option<u32> {
    conn.get_property(false, win, prop, kind, 0, 1)
        .ok()?
        .reply()
        .ok()?
        .value32()?
        .next()
}

fn read_window_list(conn: &RustConnection, root: Window, prop: Atom) -> Vec<Window> {
    let Some(reply) = conn
        .get_property(false, root, prop, AtomEnum::WINDOW, 0, 4096)
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return Vec::new();
    };
    reply
        .value32()
        .map(|iter| iter.collect())
        .unwrap_or_default()
}

pub(super) fn parse_xft_dpi(resources: &str) -> Option<f32> {
    for line in resources.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() == "Xft.dpi"
            && let Ok(dpi) = value.trim().parse::<f32>()
            && dpi.is_finite()
            && dpi > 0.0
        {
            return Some(dpi);
        }
    }
    None
}

pub(super) fn select_monitor(
    monitors: &[MonitorRect],
    focus: Option<(i32, i32)>,
) -> Option<MonitorRect> {
    if let Some((px, py)) = focus
        && let Some(&found) = monitors.iter().find(|mon| mon.contains(px, py))
    {
        return Some(found);
    }
    monitors
        .iter()
        .copied()
        .find(|mon| mon.primary)
        .or_else(|| monitors.first().copied())
}

pub(super) fn placement_for_monitor(monitor: MonitorRect, scale: f32) -> Placement {
    let scale = scale.clamp(0.5, 8.0);
    let logical_w = (monitor.width as f32 / scale * SCREEN_FRACTION)
        .floor()
        .max(1.0);
    let logical_h = (monitor.height as f32 / scale * SCREEN_FRACTION)
        .floor()
        .max(1.0);
    let phys_w = (logical_w * scale).round();
    let phys_h = (logical_h * scale).round();
    let phys_x = monitor.x + ((monitor.width as f32 - phys_w) * 0.5).round() as i32;
    let phys_y = monitor.y + ((monitor.height as f32 - phys_h) * 0.5).round() as i32;
    Placement {
        size: Vec2::new(logical_w, logical_h),
        logical_position: Some(Pos2::new(phys_x as f32 / scale, phys_y as f32 / scale)),
        physical_position: Some((phys_x, phys_y)),
    }
}

pub(super) fn wm_class_matches(raw: &[u8]) -> bool {
    raw.split(|b| *b == 0)
        .any(|part| part == WORKBENCH_CLASS.as_bytes())
}

fn label(conn: &RustConnection, m: &MonitorRect) -> String {
    m.name
        .and_then(|atom| conn.get_atom_name(atom).ok()?.reply().ok())
        .and_then(|reply| String::from_utf8(reply.name).ok())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| format!("{}×{} at {},{}", m.width, m.height, m.x, m.y))
}
pub(crate) fn displays() -> Result<Vec<String>, String> {
    let (conn, num, _) = connect_with_atoms()?;
    let screen = &conn.setup().roots[num];
    Ok(query_monitors(&conn, screen.root, screen)
        .iter()
        .map(|m| label(&conn, m))
        .collect())
}
/// Keep the popup visible in display thumbnails. Hide it for measurements.
pub(crate) fn capture(
    preferred: Option<&str>,
    preview: bool,
) -> Result<(egui::ColorImage, Pos2), String> {
    let (conn, screen_num, atoms) = connect_with_atoms()?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let win = find_workbench_window(&conn, root, &atoms, Some(std::process::id()), true)
        .ok_or("Cannot locate the workbench window")?;
    let monitors = query_monitors(&conn, root, screen);
    let m = match preferred {
        Some(name) => monitors.into_iter().find(|m| label(&conn, m) == name),
        None => select_monitor(&monitors, query_focus_point(&conn, root, &atoms)),
    }
    .ok_or("X11 monitor unavailable")?;
    let size = [m.width as usize, m.height as usize];
    validate_capture(&conn, screen, size)?;
    if !preview {
        conn.unmap_window(win)
            .map_err(|e| e.to_string())?
            .check()
            .map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(100));
    }
    let capture = conn
        .get_image(
            xproto::ImageFormat::Z_PIXMAP,
            root,
            m.x as i16,
            m.y as i16,
            m.width as u16,
            m.height as u16,
            u32::MAX,
        )
        .map_err(|e| e.to_string())
        .and_then(|c| c.reply().map_err(|e| e.to_string()));
    if !preview {
        conn.map_window(win)
            .map_err(|e| e.to_string())?
            .check()
            .map_err(|e| e.to_string())?;
    }
    let data = capture?.data;
    if data.len() != size[0] * size[1] * 4 {
        return Err("Incomplete X11 screen image".into());
    }
    let pixels = data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| egui::Color32::from_rgb(p[2], p[1], p[0]))
        .collect();
    Ok((
        egui::ColorImage::new(size, pixels),
        Pos2::new(m.x as f32, m.y as f32),
    ))
}

fn validate_capture(
    conn: &RustConnection,
    screen: &xproto::Screen,
    size: [usize; 2],
) -> Result<(), String> {
    let format = conn
        .setup()
        .pixmap_formats
        .iter()
        .find(|f| f.depth == screen.root_depth);
    if screen.root_depth != 24
        || format.is_none_or(|f| f.bits_per_pixel != 32)
        || conn.setup().image_byte_order != xproto::ImageOrder::LSB_FIRST
        || size[0] * size[1] > 33_554_432
    {
        return Err("Unsupported X11 screen size or pixel format".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_xft_dpi_handles_valid_and_invalid_entries() {
        assert_eq!(
            parse_xft_dpi("Xcursor.size: 24\nXft.dpi:\t144\n"),
            Some(144.0)
        );
        assert_eq!(parse_xft_dpi("Xft.dpi: 96"), Some(96.0));
        assert_eq!(parse_xft_dpi("Xft.dpi: 0"), None);
        assert_eq!(parse_xft_dpi("Xft.dpi: NaN"), None);
        assert_eq!(parse_xft_dpi("Xcursor.size: 24"), None);
    }

    #[test]
    fn xsettings_dpi_skips_padded_strings_and_supports_both_byte_orders() {
        let little = b"l\0\0\0\0\0\0\0\x02\0\0\0\x01\0\x03\0Foo\0\0\0\0\0\x03\0\0\0abc\0\0\0\x07\0Xft/DPI\0\0\0\0\0\0\0\x03\0";
        let big = b"B\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\x07Xft/DPI\0\0\0\0\0\0\x03\0\0";
        assert_eq!(parse_xsettings_dpi(little), Some(192.0));
        assert_eq!(parse_xsettings_dpi(big), Some(192.0));
        assert_eq!(parse_xsettings_dpi(&little[..little.len() - 1]), None);
    }

    #[test]
    fn select_monitor_picks_focused_output_with_primary_fallback() {
        let monitors = [
            MonitorRect {
                name: None,
                x: 0,
                y: 0,
                width: 1920,
                height: 1080,
                primary: true,
            },
            MonitorRect {
                name: None,
                x: 1920,
                y: 0,
                width: 3840,
                height: 2160,
                primary: false,
            },
        ];
        assert_eq!(
            select_monitor(&monitors, Some((2500, 900))),
            Some(monitors[1])
        );
        assert_eq!(
            select_monitor(&monitors, Some((100, 100))),
            Some(monitors[0])
        );
        assert_eq!(
            select_monitor(&monitors, Some((-50, 100))),
            Some(monitors[0])
        );
        assert_eq!(select_monitor(&monitors, None), Some(monitors[0]));
    }

    #[test]
    fn placement_for_monitor_centers_and_scales_consistently() {
        let mon_1x = MonitorRect {
            name: None,
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            primary: true,
        };
        let p1 = placement_for_monitor(mon_1x, 1.0);
        assert_eq!(p1.size, Vec2::new(1766.0, 993.0));
        assert_eq!(p1.physical_position, Some((77, 44)));
        assert_eq!(p1.logical_position, Some(Pos2::new(77.0, 44.0)));

        let mon_2x = MonitorRect {
            name: None,
            x: 1920,
            y: 0,
            width: 3840,
            height: 2160,
            primary: false,
        };
        let p2 = placement_for_monitor(mon_2x, 2.0);
        assert_eq!(p2.size, Vec2::new(1766.0, 993.0));
        assert_eq!(p2.physical_position, Some((1920 + 154, 87)));
        assert_eq!(p2.logical_position, Some(Pos2::new(1037.0, 43.5)));
    }

    #[test]
    fn wm_class_matching_checks_nul_separated_segments() {
        assert!(wm_class_matches(
            b"little-clip-workbench\0little-clip-workbench\0"
        ));
        assert!(wm_class_matches(b"\0little-clip-workbench\0"));
        assert!(!wm_class_matches(
            b"clip-file-manager\0little-clip-file-manager\0"
        ));
        assert!(!wm_class_matches(b"little-clip-workbench-extra\0"));
    }
}
