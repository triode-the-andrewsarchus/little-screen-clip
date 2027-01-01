//! Bounded, read-only fabrication drawings. Archive paths remain logical names.
//! Neither format reads companion files or external symbol libraries.

mod archive;
mod ipc;
mod odb;
#[cfg(test)]
mod tests;

use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use std::{f64::consts::TAU, path::Path, sync::atomic::AtomicBool};

const CANCELLED: &str = "Fabrication preview cancelled";
type Point = [f64; 2];

/// Probe the XML root or archive member names. Only a bounded leading piece
/// of a compressed stream is needed during file classification.
pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    archive::format(path, prefix).map(|f| if f.is_ipc() { "IPC-2581" } else { "ODB++" })
}

/// Read one admitted fabrication snapshot.
///
/// # Errors
/// Fails on unreadable input, an ambiguous job, a budget limit or cancellation.
pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, CANCELLED)?;
    if bytes.len() > MAX_BYTES {
        return Err("Fabrication snapshot exceeds 32 MiB".into());
    }
    let format = archive::format(path, bytes).ok_or("Unrecognized fabrication file")?;
    if format.is_ipc() {
        let content = archive::xml(format, bytes, MAX_BYTES)?;
        ipc::read(&content, cancel)
    } else {
        let files = archive::job(format, bytes, false, cancel)?;
        odb::read(&files, cancel)
    }
}

pub(super) fn metrics(
    path: &Path,
    data: &[u8],
    out: &mut super::Inventory,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let format = archive::format(path, data).ok_or("Missing fabrication header")?;
    if format.is_ipc() {
        let bytes = archive::xml(format, data, 4 << 20)?;
        ipc::metrics(&bytes, out)
    } else {
        let files = archive::job(format, data, true, cancel)?;
        odb::metrics(&files, out)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Placement {
    pub origin: Point,
    pub angle: f64,
    pub mirror: bool,
}

impl Placement {
    pub(super) fn apply(self, [mut x, y]: Point) -> Point {
        if self.mirror {
            x = -x;
        }
        let (s, c) = self.angle.to_radians().sin_cos();
        [
            self.origin[0] + c * x - s * y,
            self.origin[1] + s * x + c * y,
        ]
    }

    fn rectangle(self, drawing: &mut Drawing, layer: &str, width: f64, height: f64) {
        let [x, y] = [width * 0.5, height * 0.5];
        let corners = [[-x, -y], [x, -y], [x, y], [-x, y]];
        drawing.polygon(layer, &corners.map(|p| self.apply(p)));
    }
}

/// A center-defined curve in a Cartesian drawing, tessellated to at most 72 chords.
pub(super) fn arc(
    drawing: &mut Drawing,
    layer: &str,
    [a, b, center]: [Point; 3],
    clockwise: bool,
    width: f64,
) {
    let [cx, cy] = center;
    let start = (a[1] - cy).atan2(a[0] - cx);
    let end = (b[1] - cy).atan2(b[0] - cx);
    let radius = (a[0] - cx).hypot(a[1] - cy);
    let mut sweep = (end - start).rem_euclid(TAU);
    if a == b {
        sweep = TAU;
    }
    if clockwise {
        sweep = if a == b { -TAU } else { sweep - TAU };
    }
    let segments = ((sweep.abs() * 72.0 / TAU).ceil() as u32).clamp(1, 72);
    let mut from = a;
    for i in 1..segments {
        let angle = start + sweep * f64::from(i) / f64::from(segments);
        let to = [cx + radius * angle.cos(), cy + radius * angle.sin()];
        drawing.line(layer, from, to, width);
        from = to;
    }
    drawing.line(layer, from, b, width);
}
