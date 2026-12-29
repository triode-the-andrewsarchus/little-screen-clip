//! Proteus ISIS root sheet. Style/name anchors follow the verified record
//! layouts published in Fretzzz/proteus-mcp docs/FORMAT.md.
use super::{AtomicBool, Drawing, MAX_BYTES, check_cancelled, xml};
use crate::zip_content;

pub(super) const MAGIC: &[u8] = b"ISIS SCHEMATIC FILE\x1a";
pub(super) fn project(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let mut zip = zip_content::archive(bytes)?;
    let manifest = zip_content::entry(&mut zip, "PROJECT.XML", 1024 * 1024)?;
    let doc = xml(&manifest)?;
    if !doc.root_element().has_tag_name("PROJECT") {
        return Err("Missing Proteus project header".into());
    }
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name("PROJECT") || n.has_tag_name("TIMESTAMP"))
        .take(2)
    {
        for key in ["TITLE", "AUTHOR", "REV", "DOCNO", "RELEASE", "FILEVER"] {
            if let Some(value) = node.attribute(key).filter(|s| !s.is_empty()) {
                out.details
                    .push((key.into(), value.chars().take(160).collect()));
            }
        }
    }
    for name in zip.file_names().flatten().take(100) {
        out.details
            .push(("Member".into(), name.chars().take(160).collect()));
    }
    if zip.index_for_name("ROOT.DSN").is_some() {
        let circuit = zip_content::entry(&mut zip, "ROOT.DSN", MAX_BYTES)?;
        sheet(&circuit, out, cancel)?;
    }
    Ok(())
}

fn position(data: &[u8]) -> [f64; 2] {
    let scalar = |s: &[u8]| f64::from(i32::from_le_bytes(s.try_into().unwrap())) / 100_000.;
    [scalar(&data[..4]), scalar(&data[4..8])]
}

fn label(data: &[u8], start: usize, out: &mut Drawing) {
    let left = start.saturating_sub(80);
    let Some(font) = data[left..start]
        .iter()
        .rposition(|&v| v == 255)
        .map(|i| i + left)
    else {
        return;
    };
    let Some(end) = font.checked_sub(32) else {
        return;
    };
    let Some(n) = (1..=end.saturating_sub(2).min(120))
        .find(|n| data[end - n - 2..end - n] == [255, *n as u8])
    else {
        return;
    };
    let text = encoding_rs::WINDOWS_1252.decode(&data[end - n..end]).0;
    if text.chars().any(char::is_control) {
        return;
    }
    if data[font + 1] == 1 {
        out.label("Labels", position(&data[end..font]), &text)
    }
    if out.details.len() < 4096 {
        let kind = if data[start + 1..].starts_with(b"COMPONENT ID") {
            "Component"
        } else {
            "Label"
        };
        out.details.push((kind.into(), text.into_owned()));
    }
}

fn wire(data: &[u8], offset: usize, end: usize, budget: &mut usize, out: &mut Drawing) {
    // The style prefix is two bytes shorter in ISIS 8.09 than in
    // some later files. Require the length marker for either variant.
    if ![22, 24]
        .into_iter()
        .any(|delta| offset > delta && data[offset - delta..offset - delta + 4] == [29, 0, 0, 0])
    {
        return;
    }
    let Some(header) = data.get(end..end + 4) else {
        return;
    };
    if header[..2] != [0, 0] {
        return;
    } // named wires contain an intervening label
    let n = u16::from_le_bytes([header[2], header[3]]) as usize;
    if n < 2 || n > *budget {
        return;
    }
    let Some(points) = data.get(end + 4..end + 4 + 8 * n) else {
        return;
    };
    *budget -= n;
    let layer = if data[offset + 2] == b'B' {
        "Buses"
    } else {
        "Wires"
    };
    let mut previous = position(points);
    for next in points[8..].as_chunks::<8>().0.iter().map(|p| position(p)) {
        out.line(layer, previous, next, 0.);
        previous = next;
    }
}

pub(super) fn sheet(data: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    if !data.starts_with(MAGIC) {
        return Err("Invalid ISIS schematic header".into());
    }
    let boundary = regex::bytes::Regex::new(r"ISIS CIRCUIT FILE\x1a").map_err(|e| e.to_string())?;
    let mut sheets = boundary.split(data);
    let Some(sheet) = sheets.nth(1) else {
        return Err("Missing ISIS circuit".into());
    };
    let markers = regex::bytes::Regex::new(
        r"\x02\x7f(?:BUS )?WIRE\x00|\x00(?:COMPONENT (?:VALUE|ID)|(?:WIRE|TERMINAL) LABEL)\x00",
    )
    .map_err(|e| e.to_string())?;
    let mut budget = 100_000;
    for marker in markers.find_iter(sheet).take(100_000) {
        check_cancelled(cancel, "ISIS cancelled")?;
        if sheet[marker.start()] == 2 {
            wire(sheet, marker.start(), marker.end(), &mut budget, out)
        } else {
            label(sheet, marker.start(), out)
        }
    }
    out.notes.push("Partial root sheet with unlabelled wire paths and stored labels. Named wire paths, symbol artwork, PCB layout and subsheets are omitted.".into());
    Ok(())
}
