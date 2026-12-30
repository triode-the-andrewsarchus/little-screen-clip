//! EasyEDA Pro 1.x JSON Lines, in mils. Preserve Cartesian source coordinates
//! here. The shared drawing renderer performs the one display Y inversion.
use super::{Archive, CANCELLED, Drawing, EasyEdaLayout, FAMILY, check_cancelled, zip_content};
use crate::eda::fabrication::arc;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

type Point = [f64; 2];
const MIL: f64 = 0.0254;
const MAX_ROW: usize = 64 << 10;

pub(super) fn layout(
    archive: &mut Archive<'_>,
    item: &EasyEdaLayout,
    remaining: &mut usize,
    cancel: &AtomicBool,
) -> Result<Drawing, String> {
    let member = item.member();
    // Charge before decompression, including damaged members. A failed read
    // must not reset the project-wide expansion budget for the next tile.
    let size = archive
        .by_name(&member)
        .map_err(|_| "Missing layout")?
        .size();
    let size = usize::try_from(size).map_err(|_| "Layout too large")?;
    *remaining = remaining
        .checked_sub(size)
        .ok_or("Project expansion limit")?;
    let data = zip_content::entry(archive, &member, size)?;
    parse(&data, item.name.clone(), cancel)
}

fn parse(data: &[u8], name: String, cancel: &AtomicBool) -> Result<Drawing, String> {
    let mut lines = data
        .split(|&b| b == b'\n')
        .map(<[u8]>::trim_ascii)
        .filter(|line| !line.is_empty());
    let header = lines
        .next()
        .filter(|line| line.len() <= 1024)
        .ok_or("No PCB header")?;
    let header: Value = serde_json::from_slice(header).map_err(|_| "Invalid PCB header")?;
    if header[0] != "DOCTYPE"
        || header[1] != "PCB"
        || !header[2].as_str().is_some_and(|v| v.starts_with("1."))
    {
        return Err("Unsupported PCB version".into());
    }
    let mut tile = Drawing::new(FAMILY, name, "mm");
    for (i, line) in lines.enumerate() {
        if i % 256 == 0 {
            check_cancelled(cancel, CANCELLED)?;
        }
        if line.len() <= MAX_ROW && visible(line) {
            let row: Value = serde_json::from_slice(line).map_err(|_| "Invalid PCB record")?;
            primitive(&mut tile, &row);
        }
    }
    if tile.is_empty() {
        return Err("No supported layout geometry".into());
    }
    Ok(tile)
}

fn visible(line: &[u8]) -> bool {
    let tag = line
        .strip_prefix(b"[")
        .map(<[u8]>::trim_ascii_start)
        .and_then(|s| s.strip_prefix(b"\""))
        .and_then(|s| s.split(|&b| b == b'"').next());
    matches!(
        tag,
        Some(b"LINE" | b"ARC" | b"VIA" | b"POLY" | b"PAD" | b"COMPONENT")
    )
}

fn layer(id: u64) -> Option<&'static str> {
    Some(match id {
        1 => "Top copper",
        2 => "Bottom copper",
        3 => "Top silk",
        4 => "Bottom silk",
        11 => "Board outline",
        15..=44 => "Inner copper",
        _ => return None,
    })
}

fn point(row: &Value, i: usize) -> Option<Point> {
    Some([row[i].as_f64()? * MIL, row[i + 1].as_f64()? * MIL])
}

fn primitive(tile: &mut Drawing, row: &Value) -> Option<()> {
    let tag = row[0].as_str()?;
    match tag {
        "COMPONENT" => tile.circle("Parts", point(row, 4)?, 0.32, true),
        "PAD" => tile.circle("Pins", point(row, 6)?, 0.22, true),
        "VIA" => tile.circle("Vias", point(row, 5)?, row[8].as_f64()? * MIL * 0.5, true),
        _ => trace(tile, layer(row[4].as_u64()?)?, tag, row)?,
    }
    Some(())
}

fn trace(tile: &mut Drawing, layer: &str, tag: &str, row: &Value) -> Option<()> {
    match tag {
        "LINE" => tile.line(
            layer,
            point(row, 5)?,
            point(row, 7)?,
            row[9].as_f64()? * MIL,
        ),
        "ARC" => bend(
            tile,
            layer,
            point(row, 5)?,
            point(row, 7)?,
            row[9].as_f64()?,
            row[10].as_f64()? * MIL,
        )?,
        "POLY" => path(tile, layer, &row[6], row[5].as_f64()? * MIL)?,
        _ => return None,
    }
    Some(())
}

fn bend(tile: &mut Drawing, layer: &str, a: Point, b: Point, angle: f64, width: f64) -> Option<()> {
    if !(1e-6..360.).contains(&angle.abs()) || a == b {
        return None;
    }
    let k = 0.5 / (angle.to_radians() * 0.5).tan();
    let center = [
        (a[0] + b[0]) * 0.5 - (b[1] - a[1]) * k,
        (a[1] + b[1]) * 0.5 + (b[0] - a[0]) * k,
    ];
    arc(tile, layer, [a, b, center], angle < 0., width);
    Some(())
}

fn path(tile: &mut Drawing, layer: &str, data: &Value, width: f64) -> Option<()> {
    if data[0] == "CIRCLE" {
        tile.circle(layer, point(data, 1)?, data[3].as_f64()? * MIL, false);
        return Some(());
    }
    let mut from = point(data, 0)?;
    let mut i = 2;
    while i < data.as_array()?.len() {
        let angle = match data[i].as_str() {
            Some("L") => {
                i += 1;
                None
            }
            Some("ARC" | "CARC") => {
                i += 2;
                Some(data[i - 1].as_f64()?)
            }
            None => None,
            _ => return None,
        };
        let to = point(data, i)?;
        if let Some(degrees) = angle {
            bend(tile, layer, from, to, degrees, width)?;
        } else {
            tile.line(layer, from, to, width);
        }
        from = to;
        i += 2;
    }
    Some(())
}
