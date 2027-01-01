//! Plain board-view records, GenCAD layouts and Specctra router designs.
//! All component and network information is local to the admitted document.
mod boardview;
mod gencad;
mod specctra;
pub(super) use specctra::metrics as routing_metrics;
#[cfg(test)]
mod tests;

use super::{MAX_BYTES, check_cancelled, drawing::Drawing};
use std::{path::Path, sync::atomic::AtomicBool};

type Point = [f64; 2];
const GENCAD: &str = "GenCAD";
const SPECCTRA: &str = "Specctra DSN";
const BOARDVIEW: &str = "BoardView";
const OUTLINE: &str = "Board outline";

fn suffix(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    ["brd", "bvr", "cad", "gcd", "gencad", "dsn"]
        .into_iter()
        .find(|s| ext.eq_ignore_ascii_case(s))
}

pub fn candidate(path: &Path) -> bool {
    suffix(path).is_some()
}

pub fn detect(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let head = &prefix[..prefix.len().min(8192)];
    if head.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    match suffix(path)? {
        "brd" if text.lines().take(2).any(|s| s.starts_with("BRDOUT: ")) => Some(BOARDVIEW),
        "bvr"
            if matches!(
                text.lines().next(),
                Some("BVRAW_FORMAT_1" | "BVRAW_FORMAT_3")
            ) =>
        {
            Some(BOARDVIEW)
        }
        "cad" | "gcd" | "gencad"
            if text.starts_with("$HEADER")
                && text
                    .lines()
                    .take(32)
                    .any(|s| s.trim_start().starts_with("GENCAD ")) =>
        {
            Some(GENCAD)
        }
        "dsn"
            if text.starts_with("(pcb ")
                && (text.contains("(structure") || text.contains("(parser")) =>
        {
            Some(SPECCTRA)
        }
        _ => None,
    }
}

pub fn read(path: &Path, bytes: &[u8], cancel: &AtomicBool) -> Result<Drawing, String> {
    check_cancelled(cancel, "Layout import cancelled")?;
    if bytes.len() > MAX_BYTES {
        return Err("Layout exceeds 32 MiB".into());
    }
    let kind = detect(path, bytes).ok_or("Unrecognized board interchange header")?;
    let title = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    let mut drawing = Drawing::new(
        kind,
        title,
        if kind == BOARDVIEW {
            "source units"
        } else {
            "mm"
        },
    );
    match kind {
        GENCAD => gencad::parse(&mut drawing, text, cancel)?,
        SPECCTRA => specctra::parse(&mut drawing, text, cancel)?,
        _ => boardview::parse(&mut drawing, text, cancel)?,
    }
    Ok(drawing)
}

fn number(s: &str) -> Result<f64, String> {
    s.parse::<f64>()
        .ok()
        .filter(|n| n.abs() < 1e10)
        .ok_or_else(|| "Invalid layout coordinate".into())
}

fn point(words: &[&str], index: usize, scale: f64) -> Result<Point, String> {
    let pair = words
        .get(index..index + 2)
        .ok_or("Missing layout coordinates")?;
    Ok([number(pair[0])? * scale, number(pair[1])? * scale])
}

fn detail(out: &mut Drawing, key: &str, value: &str) {
    if out.details.len() < 4096 {
        out.details.push((
            key.chars().take(96).collect(),
            value.chars().take(180).collect(),
        ));
    }
}

fn unit(value: &str) -> Result<f64, String> {
    match value.to_ascii_lowercase().as_str() {
        "mm" => Ok(1.),
        "mil" | "mils" => Ok(0.0254),
        "um" | "micron" => Ok(0.001),
        "inch" | "inches" => Ok(25.4),
        "cm" => Ok(10.),
        _ => Err("Unsupported board unit".into()),
    }
}

// Both GenCAD and Specctra instantiate reusable library patterns. Bound the
// expanded count, including parts no longer visible after the drawing limit.
#[derive(Default)]
struct Pattern {
    pins: Vec<(Point, f64)>,
    edges: Vec<(Point, Point)>,
}
#[derive(Default)]
struct Placements {
    items: usize,
    expanded: usize,
    pins: usize,
    unresolved: usize,
}

struct Placement<'a> {
    reference: &'a str,
    origin: Point,
    angle: f64,
    mirrored: bool,
    back: bool,
}

impl Placements {
    fn place(
        &mut self,
        out: &mut Drawing,
        part: Placement<'_>,
        pattern: Option<&Pattern>,
    ) -> Result<(), String> {
        self.items += 1;
        out.label("Reference", part.origin, part.reference);
        let Some(pattern) = pattern else {
            self.unresolved += 1;
            return Ok(());
        };
        self.expanded += pattern.pins.len() + pattern.edges.len();
        if self.expanded > 150_000 {
            return Err("Expanded component geometry exceeds the layout limit".into());
        }
        let (s, c) = part.angle.to_radians().sin_cos();
        let transform = |[x, y]: Point| {
            let x = if part.mirrored { -x } else { x };
            [
                part.origin[0] + x * c - y * s,
                part.origin[1] + x * s + y * c,
            ]
        };
        for &(a, b) in &pattern.edges {
            out.line(
                if part.back {
                    "Bottom parts"
                } else {
                    "Top parts"
                },
                transform(a),
                transform(b),
                0.,
            );
        }
        self.pins += pattern.pins.len();
        for &(at, radius) in &pattern.pins {
            out.circle(
                if part.back { "Bottom pins" } else { "Top pins" },
                transform(at),
                radius,
                true,
            );
        }
        Ok(())
    }

    fn describe(&self, out: &mut Drawing, nets: usize) {
        out.title = format!(
            "{} · {} parts · {} pins · {nets} nets",
            out.title, self.items, self.pins
        );
        if self.unresolved != 0 {
            out.notes.push(format!(
                "{} placed parts lack a matching pattern.",
                self.unresolved
            ));
        }
        out.notes.push("Pin shapes and via sizes are approximate. Compare covers drawn geometry and labels, excluding routing rules and electrical connectivity.".into());
    }
}
