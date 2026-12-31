//! Saved EasyEDA Standard routing, in hundredths of an inch.
//! Library records embed their pad positions in board space. Ignore script,
//! model, image and live pour data and never follow a project reference.
use crate::eda::{check_cancelled, drawing::Drawing, foreign};
use std::sync::atomic::AtomicBool;

#[derive(serde::Deserialize)]
struct Layout {
    head: Header,
    shape: Vec<String>,
}

#[derive(serde::Deserialize)]
struct Header {
    #[serde(rename = "docType")]
    kind: serde_json::Value,
}

pub(super) fn draw(
    out: &mut Drawing,
    bytes: &[u8],
    limit: usize,
    cancel: &AtomicBool,
) -> Option<()> {
    let owned;
    let data = if bytes.starts_with(b"PK\x03\x04") {
        let archive = crate::zip_content::archive(bytes).ok()?;
        owned = foreign::standard_project(archive, limit).ok()?;
        owned.as_slice()
    } else {
        bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)
    };
    let board: Layout = serde_json::from_slice(data).ok()?;
    if board.head.kind != 3 && board.head.kind != "3" {
        return None;
    }
    for item in &board.shape {
        check_cancelled(cancel, "Routing cancelled").ok()?;
        if item.starts_with("LIB~") {
            for child in item.split("#@$").skip(1) {
                check_cancelled(cancel, "Routing cancelled").ok()?;
                if child.starts_with("PAD~") {
                    record(out, child);
                }
            }
        } else {
            record(out, item);
        }
    }
    Some(())
}

fn mm(value: &str) -> Option<f64> {
    let v = value.parse::<f64>().ok()? * 0.254;
    v.is_finite().then_some(v)
}

fn point(x: &str, y: &str) -> Option<[f64; 2]> {
    Some([mm(x)?, -mm(y)?])
}

fn trace_layer(layer: &str) -> Option<&'static str> {
    match layer.parse::<u8>().ok()? {
        1 => Some("Top copper"),
        2 => Some("Bottom copper"),
        10 => Some("Board outline"),
        21..=50 => Some("Inner copper"),
        _ => None,
    }
}

fn record(out: &mut Drawing, item: &str) -> Option<()> {
    let mut fields = item.split('~');
    let f: [&str; 12] = std::array::from_fn(|_| fields.next().unwrap_or_default());
    match f[0] {
        "TRACK" | "ARC" => {
            let layer = trace_layer(f[2])?;
            let width = mm(f[1])?;
            if f[0] == "TRACK" {
                track(out, layer, width, f[4])
            } else {
                arc(out, layer, width, f[4])
            }
        }
        "VIA" => {
            let at = point(f[1], f[2])?;
            let diameter = mm(f[3])?;
            let drill = mm(f[5])?;
            out.circle("Vias", at, diameter * 0.5, true);
            out.circle("Drills", at, drill, true);
            Some(())
        }
        "PAD" => pad(out, &f),
        _ => None,
    }
}

fn track(out: &mut Drawing, layer: &str, width: f64, points: &str) -> Option<()> {
    let mut coords = points.split_ascii_whitespace();
    let mut at = point(coords.next()?, coords.next()?)?;
    for _ in 0..65_536 {
        let Some(x) = coords.next() else { break };
        let next = point(x, coords.next()?)?;
        out.line(layer, at, next, width);
        at = next;
    }
    Some(())
}

fn pad(out: &mut Drawing, f: &[&str; 12]) -> Option<()> {
    let layer = match f[6] {
        "1" => "Top pads",
        "2" => "Bottom pads",
        "11" => "Through pads",
        _ => return None,
    };
    let round = match f[1] {
        "RECT" => false,
        "ELLIPSE" | "OVAL" => true,
        _ => return None,
    };
    let at = point(f[2], f[3])?;
    out.land(
        layer,
        at,
        [mm(f[4])?, mm(f[5])?],
        f[11].parse().ok()?,
        round,
    );
    if let Some(radius) = mm(f[9]).filter(|&r| r > 0.) {
        out.circle("Drills", at, radius, true);
    }
    Some(())
}

// A single circular SVG arc. The Y inversion also reverses the sweep.
fn arc(out: &mut Drawing, layer: &str, width: f64, path: &str) -> Option<()> {
    let mut coords = path.split_ascii_whitespace();
    let ["M", ax, ay, "A", rx, ry, _, large, cw, bx, by] =
        std::array::from_fn(|_| coords.next().unwrap_or_default())
    else {
        return None;
    };
    let r = mm(rx)?;
    if r <= 0. || r != mm(ry)? || coords.next().is_some() {
        return None;
    }
    let a = point(ax, ay)?;
    let b = point(bx, by)?;
    let chord = (a[0] - b[0]).hypot(a[1] - b[1]);
    let small = 2. * (chord / (2. * r)).min(1.).asin();
    let angle = match large {
        "0" => small,
        "1" => std::f64::consts::TAU - small,
        _ => return None,
    };
    let sweep = match cw {
        "0" => angle,
        "1" => -angle,
        _ => return None,
    };
    super::trace(out, layer, a, b, width, sweep);
    Some(())
}
