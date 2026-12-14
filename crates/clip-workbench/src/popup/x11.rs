//! EWMH single-instance window activation for X11 sessions.

use std::time::{Duration, Instant};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{
    self, Atom, AtomEnum, ClientMessageData, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as _, Window,
};
use x11rb::rust_connection::RustConnection;

const WORKBENCH_CLASS: &str = "little-clip-workbench";

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_CLASS,
        STRING,
        _NET_ACTIVE_WINDOW,
        _NET_SUPPORTING_WM_CHECK,
        _NET_CURRENT_DESKTOP,
        _NET_WM_DESKTOP,
        _NET_CLIENT_LIST,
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

pub(super) fn focus_existing() {
    let Ok((conn, screen_num, atoms)) = connect_with_atoms() else {
        return;
    };
    let root = conn.setup().roots[screen_num].root;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut target = None;
    while Instant::now() < deadline {
        target = find_workbench_window(&conn, root, &atoms);
        if target.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let Some(win) = target else { return };
    activate_window(&conn, root, win, &atoms);
}

fn find_workbench_window(conn: &RustConnection, root: Window, atoms: &Atoms) -> Option<Window> {
    let mut candidates = read_window_list(conn, root, atoms._NET_CLIENT_LIST);
    if candidates.is_empty()
        && let Some(tree) = conn.query_tree(root).ok().and_then(|c| c.reply().ok())
    {
        candidates = tree.children;
    }
    candidates
        .into_iter()
        .find(|&win| matches_workbench_window(conn, win, atoms))
}

fn matches_workbench_window(conn: &RustConnection, win: Window, atoms: &Atoms) -> bool {
    let Some(reply) = conn
        .get_property(false, win, atoms.WM_CLASS, atoms.STRING, 0, 256)
        .ok()
        .and_then(|c| c.reply().ok())
    else {
        return false;
    };
    wm_class_matches(&reply.value)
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

pub(super) fn wm_class_matches(raw: &[u8]) -> bool {
    raw.split(|b| *b == 0)
        .any(|part| part == WORKBENCH_CLASS.as_bytes())
}

/// Hide only this process's popup while reading the monitor underneath it.
pub(crate) fn capture() -> Result<(egui::ColorImage, Pos2), String> {
    let (conn, screen_num, atoms) = connect_with_atoms()?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let win = find_workbench_window(&conn, root, &atoms, Some(std::process::id()), true)
        .ok_or("Cannot locate the workbench window")?;
    let m = select_monitor(
        &query_monitors(&conn, root, screen),
        query_focus_point(&conn, root, &atoms),
    )
    .ok_or("No active X11 monitor")?;
    let size = [m.width as usize, m.height as usize];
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
    conn.unmap_window(win)
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(100));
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
    conn.map_window(win)
        .map_err(|e| e.to_string())?
        .check()
        .map_err(|e| e.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
