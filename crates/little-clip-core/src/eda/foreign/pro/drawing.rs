//! EasyEDA Pro 1.x JSON Lines, in mils. Preserve Cartesian source coordinates
//! here. The shared drawing renderer performs the one display Y inversion.
use super::{Archive, CANCELLED, Drawing, EasyEdaLayout, FAMILY, check_cancelled, zip_content};
use crate::eda::fabrication::arc;
use rayon::{iter::Either, prelude::*};
use serde::de::IgnoredAny as Skip;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

type Point = [f64; 2];
const MIL: f64 = 0.0254;
const MAX_ROW: usize = 64 << 10;

pub(super) struct Input {
    member: String,
    size: usize,
}

pub(super) fn plan(
    archive: &mut Archive<'_>,
    item: &EasyEdaLayout,
    remaining: &mut usize,
) -> Result<Input, String> {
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
    Ok(Input { member, size })
}

impl Input {
    pub(super) fn read(
        self,
        archive: &mut Archive<'_>,
        name: String,
        cancel: &AtomicBool,
    ) -> Result<Drawing, String> {
        check_cancelled(cancel, CANCELLED)?;
        let data = zip_content::entry(archive, &self.member, self.size)?;
        parse(&data, name, cancel)
    }
}

/// Debit layout sizes in manifest order before any parallel work. Cloned
/// ZIP cursors share the index and snapshot. Only small groups of substantial
/// boards benefit from splitting work across the shared Rayon pool.
pub(super) fn tiles(
    archive: &mut Archive<'_>,
    layouts: &[EasyEdaLayout],
    remaining: &mut usize,
    cancel: &AtomicBool,
) -> impl Iterator<Item = Result<Drawing, String>> {
    let before = *remaining;
    let plan: Vec<_> = layouts
        .iter()
        .map(|layout| plan(archive, layout, remaining))
        .collect();
    let shared = &*archive;
    let decode =
        move |input: Result<Input, String>| input?.read(&mut shared.clone(), String::new(), cancel);
    if layouts.len() > 1 && (256 << 10..=4 << 20).contains(&(before - *remaining)) {
        Either::Left(
            plan.into_par_iter()
                .map(decode)
                .collect::<Vec<_>>()
                .into_iter(),
        )
    } else {
        // Drop the previous tile before expanding the next large layout.
        Either::Right(plan.into_iter().map(decode))
    }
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
        if line.len() <= MAX_ROW {
            record(&mut tile, line)?;
        }
    }
    if tile.is_empty() {
        return Err("No supported layout geometry".into());
    }
    Ok(tile)
}

fn record(tile: &mut Drawing, line: &[u8]) -> Result<(), String> {
    let tag = line
        .strip_prefix(b"[")
        .map(<[u8]>::trim_ascii_start)
        .and_then(|s| s.strip_prefix(b"\""))
        .and_then(|s| s.split(|&b| b == b'"').next());
    // A routed board can have tens of thousands of regular trace records.
    // Ignore ids, flags and net strings without building a JSON tree. Other
    // revisions may add trailing fields, so keep the positional fallback.
    type Trace = (Skip, Skip, Skip, Skip, u64, f64, f64, f64, f64, f64, Skip);
    match tag {
        Some(b"LINE")
            if let Ok((_, _, _, _, id, x, y, end_x, end_y, w, _)) =
                serde_json::from_slice::<Trace>(line) =>
        {
            if let Some(layer) = layer(id) {
                tile.line(
                    layer,
                    [x * MIL, y * MIL],
                    [end_x * MIL, end_y * MIL],
                    w * MIL,
                );
            }
        }
        Some(b"LINE" | b"ARC" | b"VIA" | b"POLY" | b"PAD" | b"COMPONENT") => {
            let row: Value = serde_json::from_slice(line).map_err(|_| "Invalid PCB record")?;
            primitive(tile, &row);
        }
        _ => {}
    }
    Ok(())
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
