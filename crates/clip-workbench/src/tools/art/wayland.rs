//! One cursor-free frame on a private Wayland connection. Never use the clipboard.
use egui::{Color32, ColorImage};
use std::{fs::File, io::Read, os::fd::AsFd};
use wayland_client::{
    Connection, Dispatch, QueueHandle, WEnum, delegate_noop,
    protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool},
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self as frame, ZwlrScreencopyFrameV1 as Frame},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1 as Manager,
};

#[derive(Default)]
struct Capture {
    outputs: Vec<(wl_output::WlOutput, String, wl_output::Transform)>,
    manager: Option<Manager>,
    shm: Option<wl_shm::WlShm>,
    layout: Option<(wl_shm::Format, u32, u32, u32)>,
    inverted: bool,
    ready: bool,
    failed: bool,
}

delegate_noop!(Capture: ignore Manager);
delegate_noop!(Capture: ignore wl_shm::WlShm);
delegate_noop!(Capture: ignore wl_buffer::WlBuffer);
delegate_noop!(Capture: ignore wl_shm_pool::WlShmPool);

impl Dispatch<wl_registry::WlRegistry, ()> for Capture {
    fn event(
        s: &mut Self,
        r: &wl_registry::WlRegistry,
        e: wl_registry::Event,
        _: &(),
        _: &Connection,
        q: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = e
        {
            match interface.as_str() {
                "wl_output" => s.outputs.push((
                    r.bind(name, version.min(4), q, ()),
                    String::new(),
                    wl_output::Transform::Normal,
                )),
                "wl_shm" => s.shm = Some(r.bind(name, 1, q, ())),
                "zwlr_screencopy_manager_v1" => s.manager = Some(r.bind(name, 1, q, ())),
                _ => {}
            }
        }
    }
}
impl Dispatch<wl_output::WlOutput, ()> for Capture {
    fn event(
        s: &mut Self,
        output: &wl_output::WlOutput,
        e: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(pair) = s.outputs.iter_mut().find(|o| &o.0 == output) {
            match e {
                wl_output::Event::Name { name } => pair.1 = name,
                wl_output::Event::Geometry {
                    transform: WEnum::Value(t),
                    ..
                } => pair.2 = t,
                _ => {}
            }
        }
    }
}
impl Dispatch<Frame, ()> for Capture {
    fn event(
        s: &mut Self,
        _: &Frame,
        e: frame::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            frame::Event::Buffer {
                format: WEnum::Value(fmt),
                width,
                height,
                stride,
            } => s.layout = Some((fmt, width, height, stride)),
            frame::Event::Flags {
                flags: WEnum::Value(f),
            } => s.inverted = f.contains(frame::Flags::YInvert),
            frame::Event::Ready { .. } => s.ready = true,
            frame::Event::Failed => s.failed = true,
            _ => {}
        }
    }
}

fn connect() -> Result<(Capture, wayland_client::EventQueue<Capture>), Box<dyn std::error::Error>> {
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue();
    let q = queue.handle();
    let mut state = Capture::default();
    conn.display().get_registry(&q, ());
    queue.roundtrip(&mut state)?;
    queue.roundtrip(&mut state)?;
    Ok((state, queue))
}

pub(super) fn displays() -> Vec<String> {
    let Ok((state, _)) = connect() else {
        return Vec::new();
    };
    if state.manager.is_none() {
        return Vec::new();
    }
    state
        .outputs
        .into_iter()
        .map(|(_, name, _)| name)
        .filter(|n| !n.is_empty())
        .collect()
}

impl Capture {
    fn output(
        &self,
        preferred: Option<&str>,
    ) -> Result<(&wl_output::WlOutput, wl_output::Transform), &'static str> {
        if let [one] = self.outputs.as_slice()
            && preferred.is_none()
        {
            return Ok((&one.0, one.2));
        }
        let name = preferred
            .map(str::to_owned)
            .or_else(crate::popup::focused_output_name)
            .ok_or("Select a display to capture")?;
        self.outputs
            .iter()
            .find(|o| o.1 == name)
            .map(|o| (&o.0, o.2))
            .ok_or("Display unavailable")
    }
}

fn validate_layout(
    format: wl_shm::Format,
    w: u32,
    h: u32,
    stride: u32,
) -> Result<(u64, bool), String> {
    let bytes = u64::from(h) * u64::from(stride);
    if w == 0 || h == 0 || u64::from(stride) < 4 * u64::from(w) || bytes > 128 * 1024 * 1024 {
        return Err("Unsupported screen dimensions".into());
    }
    use wl_shm::Format::*;
    let bgr = match format {
        Xrgb8888 | Argb8888 => true,
        Xbgr8888 | Abgr8888 => false,
        _ => return Err(format!("Unsupported screen format {format:?}")),
    };
    Ok((bytes, bgr))
}

pub(super) fn capture(preferred: Option<&str>) -> Result<ColorImage, Box<dyn std::error::Error>> {
    let (mut state, mut queue) = connect()?;
    let q = queue.handle();
    let manager = state
        .manager
        .take()
        .ok_or("This Wayland compositor does not offer wlr screen capture")?;
    let (output, transform) = state.output(preferred)?;
    let frame = manager.capture_output(0, output, &q, ());
    queue.roundtrip(&mut state)?;
    let (format, w, h, stride) = state.layout.ok_or("Screen capture denied or unavailable")?;
    let (bytes, bgr) = validate_layout(format, w, h, stride)?;
    let mut file = File::from(rustix::fs::memfd_create(
        "clip-art",
        rustix::fs::MemfdFlags::CLOEXEC,
    )?);
    file.set_len(bytes)?;
    let pool = state
        .shm
        .take()
        .ok_or("Shared memory unavailable")?
        .create_pool(file.as_fd(), bytes as i32, &q, ());
    let buffer = pool.create_buffer(0, w as i32, h as i32, stride as i32, format, &q, ());
    frame.copy(&buffer);
    while !state.ready && !state.failed {
        queue.blocking_dispatch(&mut state)?;
    }
    if state.failed {
        return Err("The compositor could not capture the screen".into());
    }
    read_pixels(
        &mut file,
        w as usize,
        h as usize,
        stride as usize,
        bgr,
        state.inverted,
    )
    .map(|image| orient(image, transform))
    .map_err(Into::into)
}

fn read_pixels(
    reader: &mut impl Read,
    w: usize,
    h: usize,
    stride: usize,
    bgr: bool,
    inverted: bool,
) -> std::io::Result<ColorImage> {
    let mut row = vec![0; stride];
    let mut image = ColorImage::filled([w, h], Color32::BLACK);
    for y in 0..h {
        reader.read_exact(&mut row)?;
        let start = if inverted { h - 1 - y } else { y } * w;
        for (pixel, src) in image.pixels_mut()[start..start + w]
            .iter_mut()
            .zip(row.as_chunks::<4>().0.iter())
        {
            *pixel = if bgr {
                Color32::from_rgb(src[2], src[1], src[0])
            } else {
                Color32::from_rgb(src[0], src[1], src[2])
            };
        }
    }
    Ok(image)
}
#[test]
fn handles_padding_vertical_flip_and_channel_order() {
    let bytes = [1, 2, 3, 0, 0, 0, 0, 0, 4, 5, 6, 255, 0, 0, 0, 0];
    let image = read_pixels(&mut &bytes[..], 1, 2, 8, true, true).unwrap();
    assert_eq!(
        image.pixels(),
        [Color32::from_rgb(6, 5, 4), Color32::from_rgb(3, 2, 1)]
    );
}

// wl_output describes the physical buffer orientation independently of YInvert.
fn orient(mut image: ColorImage, transform: wl_output::Transform) -> ColorImage {
    use wl_output::Transform::*;
    let [w, h] = image.resolution();
    if matches!(transform, Flipped | Flipped90 | Flipped180 | Flipped270) {
        for row in image.pixels_mut().chunks_exact_mut(w) {
            row.reverse();
        }
    }
    match transform {
        wl_output::Transform::_180 | Flipped180 => image.pixels_mut().reverse(),
        wl_output::Transform::_90 | Flipped90 | wl_output::Transform::_270 | Flipped270 => {
            let mut out = ColorImage::filled([h, w], Color32::BLACK);
            let ccw = matches!(transform, wl_output::Transform::_90 | Flipped90);
            for y in 0..h {
                for x in 0..w {
                    let point = if ccw { (y, w - 1 - x) } else { (h - 1 - y, x) };
                    out[point] = image[(x, y)];
                }
            }
            return out;
        }
        _ => {}
    }
    image
}

#[test]
fn output_transform_applies_after_frame_orientation() {
    use wl_output::Transform::*;
    let input = ColorImage::new([2, 1], vec![Color32::RED, Color32::BLUE]);
    let rotated = orient(input.clone(), wl_output::Transform::_90);
    assert_eq!(rotated.resolution(), [1, 2]);
    assert_eq!(orient(rotated.clone(), wl_output::Transform::_270), input);
    assert_eq!(orient(rotated, Flipped180).pixels(), input.pixels());
}
