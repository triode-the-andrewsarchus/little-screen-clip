//! Count only fully framed metafile records. Preserve first-seen order for ties.
mod cgm;
mod fills;
mod windows;

use super::super::LayoutInfo;
use super::{Drawing, Render, Result, field_at, le16_at, le32_at, region};
use std::{cmp::Reverse, collections::HashMap, sync::atomic::Ordering};

const MAX_RECORDS: usize = 250_000;
type Counts = HashMap<u32, (usize, usize)>;

fn record(counts: &mut Counts, code: u32) {
    let order = counts.len();
    counts.entry(code).or_insert((0, order)).0 += 1;
}

fn summarize(doc: &mut Drawing, counts: Counts, names: &[(u32, &str)]) {
    let mut records: Vec<_> = counts.into_iter().collect();
    records.sort_unstable_by_key(|(_, (n, order))| (Reverse(*n), *order));
    doc.report.limited |= records.len() > 128;
    for (code, (count, _)) in records.into_iter().take(128) {
        let name = names.iter().find(|(key, _)| *key == code).map_or_else(
            || format!("Record 0x{code:04X}"),
            |(_, name)| (*name).to_owned(),
        );
        doc.row(
            name,
            count.to_string(),
            format!("Record type {code} · {count} occurrences"),
            None,
        );
    }
}

pub(super) fn inspect(
    doc: &mut Drawing,
    render: &Render<'_>,
    ext: &str,
    len: u64,
) -> Result<LayoutInfo> {
    let raw = region(render.file, 0, len)?;
    if ext == "cgm" {
        return cgm(doc, &raw, render);
    }
    let (mut offset, end, expected, names) = if ext == "emf" {
        (0, 14, Some(emf_header(doc, &raw)?), EMF)
    } else {
        (wmf_header(doc, &raw)?, 0, None, WMF)
    };
    let mut counts = Counts::new();
    let mut fills = windows::Fills::new(&raw, offset, render.edge);
    for number in 1..=MAX_RECORDS {
        if render.cancel.load(Ordering::Relaxed) {
            return Err("Metafile preview cancelled".into());
        }
        let (code, size) = windows_record(&raw[offset..], ext)?;
        if size > raw.len() - offset {
            return Err("Truncated metafile record".into());
        }
        if fills
            .as_mut()
            .is_some_and(|state| state.record(code, &raw[offset..offset + size]).is_none())
        {
            fills = None;
        }
        offset += size;
        record(&mut counts, code);
        if code == end {
            if offset != raw.len() || expected.is_some_and(|n| n != number) {
                return Err("Inconsistent metafile trailer".into());
            }
            doc.row(
                "Records",
                number.to_string(),
                format!("{} record types", counts.len()),
                None,
            );
            summarize(doc, counts, names);
            if let Some(state) = fills {
                state.picture.paint(doc, render);
            }
            return Ok(LayoutInfo {
                records: Some(number),
                paper_points: physical_frame(&raw, ext),
                ..Default::default()
            });
        }
    }
    Err("Metafile exceeds the record limit".into())
}

// Preserve physical frame sizes as points. Logical drawing coordinates
// without an explicit physical scale cannot be compared with pixel counts.
fn physical_frame(bytes: &[u8], ext: &str) -> Option<[f64; 2]> {
    let (bounds, inch) = if ext == "emf" {
        (emf_rectangle(bytes, 24).ok()?, 2540.)
    } else if bytes.starts_with(b"\xd7\xcd\xc6\x9a") {
        let n = |at| {
            field_at(bytes, at)
                .ok()
                .map(i16::from_le_bytes)
                .map(i64::from)
        };
        (
            [n(6)?, n(8)?, n(10)?, n(12)?],
            le16_at(bytes, 14).ok()? as f64,
        )
    } else {
        return None;
    };
    let [x, y, r, b] = bounds;
    if inch <= 0. || x == r || y == b {
        return None;
    }
    Some([
        (r - x).abs() as f64 * 72. / inch,
        (b - y).abs() as f64 * 72. / inch,
    ])
}

fn windows_record(bytes: &[u8], ext: &str) -> Result<(u32, usize)> {
    let first = le32_at(bytes, 0)?;
    if ext == "emf" {
        let size = le32_at(bytes, 4)?;
        if size < 8 || !size.is_multiple_of(4) {
            return Err("Invalid EMF record length".into());
        }
        Ok((first, size as usize))
    } else {
        let size = first
            .checked_mul(2)
            .filter(|&size| size >= 6)
            .ok_or("Invalid WMF record length")?;
        Ok((le16_at(bytes, 4)? as u32, size as usize))
    }
}

fn emf_rectangle(bytes: &[u8], offset: usize) -> Result<[i64; 4]> {
    // Opposite signed 32-bit extrema are legal coordinates. Widen each
    // endpoint before taking their difference.
    let n = |pos| field_at(bytes, pos).map(i32::from_le_bytes).map(i64::from);
    Ok([n(offset)?, n(offset + 4)?, n(offset + 8)?, n(offset + 12)?])
}

fn emf_header(doc: &mut Drawing, bytes: &[u8]) -> Result<usize> {
    let expected = le32_at(bytes, 52)? as usize;
    if le32_at(bytes, 0)? != 1
        || le32_at(bytes, 4)? < 88
        || &bytes[40..44] != b" EMF"
        || le32_at(bytes, 48)? as usize != bytes.len()
        || expected < 2
    {
        return Err("Invalid enhanced metafile header".into());
    }
    let [x, y, right, bottom] = emf_rectangle(bytes, 8)?;
    doc.row(
        "Bounds",
        format!("{} × {} units", right - x + 1, bottom - y + 1),
        format!("Origin {x}, {y}"),
        None,
    );
    let [x, y, right, bottom] = emf_rectangle(bytes, 24)?;
    doc.row(
        "Frame",
        format!(
            "{} × {} mm",
            (right - x) as f64 / 100.,
            (bottom - y) as f64 / 100.
        ),
        "",
        None,
    );
    Ok(expected)
}

fn placeable_bounds(doc: &mut Drawing, raw: &[u8]) -> Result<()> {
    let n = |pos| field_at(raw, pos).map(i16::from_le_bytes).map(i32::from);
    let (x, y) = (n(6)?, n(8)?);
    doc.row(
        "Placeable bounds",
        format!("{} × {} units", n(10)? - x, n(12)? - y),
        format!("Origin {x}, {y} · {} units per inch", le16_at(raw, 14)?),
        None,
    );
    Ok(())
}

fn wmf_header(doc: &mut Drawing, raw: &[u8]) -> Result<usize> {
    let offset = if raw.starts_with(b"\xd7\xcd\xc6\x9a") {
        placeable_bounds(doc, raw)?;
        22
    } else {
        0
    };
    let bytes = raw
        .get(offset..)
        .filter(|b| b.len() >= 18)
        .ok_or("Incomplete WMF header")?;
    let len = u64::from(le32_at(bytes, 6)?) * 2;
    if !matches!(le16_at(bytes, 0)?, 1 | 2)
        || le16_at(bytes, 2)? != 9
        || !matches!(le16_at(bytes, 4)?, 0x100 | 0x300)
        || (len != raw.len() as u64 && len != bytes.len() as u64)
    {
        return Err("Invalid Windows metafile header".into());
    }
    doc.row(
        "Object table",
        format!("{} slots", le16_at(bytes, 10)?),
        format!(
            "Largest record · {} bytes",
            u64::from(le32_at(bytes, 12)?) * 2
        ),
        None,
    );
    Ok(offset + 18)
}

fn cgm(doc: &mut Drawing, bytes: &[u8], render: &Render<'_>) -> Result<LayoutInfo> {
    let mut records = bytes;
    if cgm_element(&mut records)? != 1 {
        return Err("Expected a binary CGM Begin Metafile element".into());
    }
    let mut pictures = [0usize; 3];
    let mut primitives = Counts::new();
    let mut fills = (render.edge > 0).then(cgm::Fills::default);
    for number in 1..MAX_RECORDS {
        if render.cancel.load(Ordering::Relaxed) {
            return Err("Metafile preview cancelled".into());
        }
        let start = records;
        let code = cgm_element(&mut records)?;
        let element = &start[..start.len() - records.len()];
        if fills
            .as_mut()
            .is_some_and(|state| state.record(code, element, render.edge).is_none())
        {
            fills = None;
        }
        match code {
            2 => {
                let [starts, bodies, ends] = pictures;
                if starts == 0 || starts != bodies || starts != ends {
                    return Err("Incomplete CGM picture".into());
                }
                let total: usize = primitives.values().map(|(count, _)| count).sum();
                doc.row(
                    "Pictures",
                    starts.to_string(),
                    "Binary Computer Graphics Metafile",
                    None,
                );
                doc.row("Graphics primitives", total.to_string(), "", None);
                summarize(doc, primitives, CGM);
                if let Some(picture) = fills.and_then(|state| state.picture) {
                    picture.paint(doc, render);
                }
                return Ok(LayoutInfo {
                    pages: Some(starts),
                    objects: Some(total),
                    records: Some(number + 1),
                    ..Default::default()
                });
            }
            key @ 3..=5 => pictures[usize::from(key - 3)] += 1,
            key if key >> 7 == 4 => record(&mut primitives, u32::from(key & 127)),
            _ => {}
        }
    }
    Err("CGM element limit exceeded".into())
}

fn cgm_element(bytes: &mut &[u8]) -> Result<u16> {
    let header = u16::from_be_bytes(field_at(bytes, 0)?);
    *bytes = &bytes[2..];
    let short = header & 31;
    for _ in 0..4096 {
        let part = if short == 31 {
            let part = u16::from_be_bytes(field_at(bytes, 0)?);
            *bytes = &bytes[2..];
            part
        } else {
            short
        };
        let len = usize::from(part & 0x7fff).next_multiple_of(2);
        *bytes = bytes.get(len..).ok_or("Truncated CGM element")?;
        if part & 0x8000 == 0 {
            return Ok(header >> 5);
        }
    }
    Err("CGM partition limit exceeded".into())
}

const EMF: &[(u32, &str)] = &[
    (1, "Header"),
    (3, "Polygon"),
    (4, "Polyline"),
    (14, "End"),
    (27, "Move to"),
    (33, "Save state"),
    (34, "Restore state"),
    (35, "Transform"),
    (37, "Select object"),
    (38, "Pen"),
    (39, "Brush"),
    (40, "Delete object"),
    (42, "Ellipse"),
    (43, "Rectangle"),
    (54, "Line to"),
    (59, "Begin path"),
    (60, "End path"),
    (62, "Fill path"),
    (64, "Stroke path"),
    (70, "Comment"),
    (81, "Bitmap"),
    (82, "Font"),
    (83, "Text"),
    (84, "Unicode text"),
    (85, "Bézier"),
    (86, "Polygon"),
    (87, "Polyline"),
];

const WMF: &[(u32, &str)] = &[
    (0, "End"),
    (0x20B, "Window origin"),
    (0x20C, "Window extent"),
    (0x214, "Move to"),
    (0x213, "Line to"),
    (0x12D, "Select object"),
    (0x1F0, "Delete object"),
    (0x2FA, "Pen"),
    (0x2FB, "Font"),
    (0x2FC, "Brush"),
    (0x324, "Polygon"),
    (0x325, "Polyline"),
    (0x418, "Ellipse"),
    (0x41B, "Rectangle"),
    (0x521, "Text"),
    (0xA32, "Extended text"),
    (0xF43, "Bitmap"),
];

const CGM: &[(u32, &str)] = &[
    (1, "Polyline"),
    (2, "Disjoint polyline"),
    (3, "Markers"),
    (4, "Text"),
    (5, "Restricted text"),
    (6, "Append text"),
    (7, "Polygon"),
    (8, "Polygon set"),
    (9, "Cell array"),
    (11, "Rectangle"),
    (12, "Circle"),
    (13, "Circular arc"),
    (17, "Ellipse"),
    (18, "Elliptical arc"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };

    const CGM: &[u8] = include_bytes!("../../../../tests/fixtures/harbor.cgm");
    const WMF: &[u8] = include_bytes!("../../../../tests/fixtures/harbor.wmf");
    const EMF: &[u8] = include_bytes!("../../../../tests/fixtures/harbor.emf");

    fn native(ext: &str, data: &[u8], edge: u32) -> Drawing {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(data).unwrap();
        let mut doc = Drawing::new(ext);
        doc.page("Artwork").unwrap();
        let render = Render {
            file: &file,
            edge,
            cancel: &AtomicBool::new(false),
            deadline: Instant::now() + Duration::from_secs(12),
        };
        inspect(&mut doc, &render, ext, data.len() as u64).unwrap();
        doc
    }

    #[test]
    fn flat_fills_keep_the_viewport_and_palette_without_a_converter() {
        for (ext, bytes, height, sky) in [
            ("wmf", WMF, 900, [135, 188, 220]),
            ("emf", EMF, 908, [244, 183, 118]),
            ("cgm", CGM, 900, [175, 215, 186]),
        ] {
            let doc = native(ext, bytes, 1440);
            let image = &doc.art.previews[0].1;
            assert_eq!((image.width, image.height), (1440, height));
            assert_eq!(&image.premultiplied_rgba[..3], &sky);
            let colors = doc
                .art
                .elements
                .iter()
                .filter_map(|el| el.color)
                .collect::<Vec<_>>();
            assert_eq!(colors.len(), 11);
            assert_eq!(colors[0], sky);
            assert_eq!(doc.art.elements.len(), doc.report.rows.len());
        }
    }

    #[test]
    fn unsupported_late_records_discard_all_fills_and_swatches() {
        // Keep record lengths intact so metadata is still available, but
        // require the general importer to interpret the whole picture.
        let mut wmf = WMF.to_vec();
        let last = wmf.windows(2).rposition(|b| b == [0xf0, 1]).unwrap();
        wmf[last..last + 2].copy_from_slice(&0x0213u16.to_le_bytes());
        let mut emf = EMF.to_vec();
        let last = emf.len() - 20 - 12;
        assert_eq!(le32_at(&emf, last), Ok(40));
        emf[last] = 84;
        let mut cgm = CGM.to_vec();
        let last = cgm.len() - 4;
        cgm.splice(last..last, [0x40, 0x20]); // polyline
        for (ext, bytes) in [("emf", emf), ("wmf", wmf), ("cgm", cgm)] {
            let doc = native(ext, &bytes, 160);
            assert!(doc.art.previews.is_empty(), "{ext}");
            assert!(!doc.report.rows.is_empty());
            assert!(doc.art.elements.iter().all(|el| el.color.is_none()));
        }
    }

    #[test]
    fn opposite_window_corner_and_signed_extent_flip_the_vertical_axis() {
        let mut data = WMF.to_vec();
        let bottom = i16::from_le_bytes(field_at(&data, 12).unwrap());
        let mut offset = 40;
        while offset < data.len() {
            let (code, len) = windows_record(&data[offset..], "wmf").unwrap();
            let y = &mut data[offset + 6..offset + len];
            match code {
                0x20b => y[..2].copy_from_slice(&bottom.to_le_bytes()),
                0x20c => y[..2].copy_from_slice(&(-bottom).to_le_bytes()),
                _ => (),
            }
            offset += len;
        }
        let sample = |source: &[u8], row: usize| {
            let doc = native("wmf", source, 160);
            let img = &doc.art.previews[0].1;
            field_at::<4>(&img.premultiplied_rgba, (row * 160 + 5) * 4).unwrap()
        };
        assert_ne!(sample(WMF, 5), sample(WMF, 94));
        assert_eq!(sample(WMF, 5), sample(&data, 94));
        assert_eq!(sample(WMF, 94), sample(&data, 5));
    }

    #[test]
    fn split_cgm_elements_use_word_padding_for_each_partition() {
        let data = [0, 63, 0x80, 3, 1, 2, 3, 0, 0, 2, 4, 5, 0, 64];
        for end in 0..12 {
            assert!(cgm_element(&mut &data[..end]).is_err());
        }
        let mut bytes = data.as_slice();
        assert_eq!(cgm_element(&mut bytes).unwrap(), 1);
        assert_eq!(cgm_element(&mut bytes).unwrap(), 2);
        assert!(bytes.is_empty());
    }

    #[test]
    fn emf_bounds_include_both_extreme_coordinates() {
        let mut header = [0; 88];
        header[0] = 1;
        header[4] = 88;
        header[8..12].copy_from_slice(&i32::MIN.to_le_bytes());
        header[16..20].copy_from_slice(&i32::MAX.to_le_bytes());
        header[40..44].copy_from_slice(b" EMF");
        header[48] = 88;
        header[52] = 2;
        let mut doc = Drawing::new("EMF");
        assert_eq!(emf_header(&mut doc, &header).unwrap(), 2);
        assert_eq!(doc.report.rows[0].value, "4294967296 × 1 units");
        assert!(emf_header(&mut doc, &header[..52]).is_err());
    }
}
