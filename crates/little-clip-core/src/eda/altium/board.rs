//! First-pass copper in Altium 6 board snapshots. The final KiCad import
//! still owns layer statistics, zones, routing totals and the full viewer.
use super::{
    CompoundFile, Cursor, Drawing, Path, check_cancelled, footprint::Primitive, frame, stream,
};
use std::{collections::BTreeMap, sync::atomic::AtomicBool};

const STREAMS: [(&str, u8); 5] = [
    ("Tracks6/Data", 4),
    ("Arcs6/Data", 1),
    ("Fills6/Data", 6),
    ("Pads6/Data", 2),
    ("Vias6/Data", 3),
];

pub(super) fn metrics(board: &mut super::Container<'_>, out: &mut crate::eda::Inventory) {
    // PCB 6 sections store their record count in a separate four-byte
    // Header stream, so the routing streams can stay unopened.
    let mut count = |name: &str| -> Option<usize> {
        let data = stream(board, Path::new(name), &mut 4).ok()?;
        Some(u32::from_le_bytes(data.try_into().ok()?) as usize)
    };
    out.components = count("Components6/Header");
    out.vias = count("Vias6/Header");
    out.nets = count("Nets6/Header");
    if let Ok(info) = stream(board, Path::new("Board6/Data"), &mut (1 << 20))
        && let Ok((_, fields)) = frame(&mut info.as_slice())
        && let Some(points) = outline(fields)
    {
        out.outline(points);
    }
}

pub(in crate::eda) fn draw(
    bytes: &[u8],
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut board = CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut budget = 3 << 20;
    let header = stream(&mut board, Path::new("FileHeaderSix"), &mut budget)?;
    if !header.starts_with(b"\x13\0\0\0\x13PCB 6.0 Binary File") {
        return Err("Unsupported board version".into());
    }
    let info = stream(&mut board, Path::new("Board6/Data"), &mut budget)?;
    let contour = outline(frame(&mut info.as_slice())?.1).ok_or("Missing board outline")?;
    out.closed_path("Board outline", &contour, false, 0.05);
    let mut remaining = 24_000_usize;
    for (name, kind) in STREAMS {
        check_cancelled(cancel, "Board preview cancelled")?;
        if !board.is_stream(name) {
            continue;
        }
        let data = stream(&mut board, Path::new(name), &mut budget)?;
        draw_stream(&data, kind, out, &mut remaining, cancel)?;
    }
    Ok(())
}

fn draw_stream(
    mut records: &[u8],
    kind: u8,
    out: &mut Drawing,
    remaining: &mut usize,
    cancel: &AtomicBool,
) -> Result<(), String> {
    while !records.is_empty() {
        if remaining.is_multiple_of(128) {
            check_cancelled(cancel, "Board preview cancelled")?;
        }
        if *remaining == 0 {
            return Err("Board preview record limit".into());
        }
        *remaining -= 1;
        let (id, object) = Primitive::read(&mut records)?;
        if id != kind {
            return Err("Unexpected board primitive".into());
        }
        if let Some(layer) = object.board_layer(kind) {
            object.render(out, kind, layer)?;
        }
    }
    Ok(())
}

// Only the perimeter vertices affect framing. Curved board edges use
// chords until the complete importer supplies the exact boundary.
fn outline(fields: &[u8]) -> Option<Vec<[f64; 2]>> {
    let mut points = BTreeMap::<usize, [Option<f64>; 2]>::new();
    for field in fields.split(|b| *b == b'|') {
        let (axis, rest) = match field {
            [b'V', b'X', rest @ ..] => (0, rest),
            [b'V', b'Y', rest @ ..] => (1, rest),
            _ => continue,
        };
        let (i, value) = std::str::from_utf8(rest).ok()?.split_once('=')?;
        let index = i.parse::<usize>().ok()?;
        let mm = value.trim().strip_suffix("mil")?.parse::<f64>().ok()? * 0.0254;
        if index >= 4096 || !mm.is_finite() || mm.abs() > 10_000. {
            return None;
        }
        points.entry(index).or_default()[axis] = Some(mm);
    }
    if points.len() < 3 {
        return None;
    }
    points
        .into_iter()
        .enumerate()
        .map(|(i, (index, [x, y]))| (index == i).then_some([x?, y?]))
        .collect()
}
