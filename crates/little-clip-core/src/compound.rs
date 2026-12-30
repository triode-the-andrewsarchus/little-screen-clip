//! Bounded, read-only access to named streams and first-section property sets
//! shared by saved CAD documents and legacy Office previews.
use std::io::{Cursor, Read};

pub(crate) type Ole<'a> = cfb::CompoundFile<Cursor<&'a [u8]>>;
pub(crate) const SUMMARY: &str = "\u{5}SummaryInformation";

pub(crate) fn stream(doc: &mut Ole<'_>, name: &str, limit: usize) -> Option<Vec<u8>> {
    let n = doc.entry(name).ok()?.len();
    if n == 0 || n > limit as u64 {
        return None;
    }
    let mut data = vec![0; n as usize];
    doc.open_stream(name).ok()?.read_exact(&mut data).ok()?;
    Some(data)
}

pub(crate) fn u32_at(data: &[u8], offset: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*data.get(offset..)?.first_chunk()?) as usize)
}
pub(crate) fn wide(data: &[u8], units: usize) -> Option<String> {
    let raw = data.get(..units.min(256) * 2)?;
    let text = String::from_utf16_lossy(
        &raw.as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .take_while(|&c| c != 0)
            .collect::<Vec<_>>(),
    );
    (!text.trim().is_empty()).then(|| text.trim().into())
}

pub(crate) fn text(field: &[u8]) -> Option<String> {
    let n = u32_at(field, 4)?;
    let data = &field[8..];
    match u32_at(field, 0)? {
        31 if n <= data.len() / 2 => wide(data, n),
        30 => {
            let raw = data.get(..n)?.split(|&b| b == 0).next()?;
            let text = String::from_utf8_lossy(raw)
                .trim()
                .chars()
                .take(256)
                .collect::<String>();
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

/// Return each supported property id once, leaving the interpretation of
/// its typed data to the caller. Never traverse embedded document streams.
pub(crate) fn properties(data: &[u8]) -> Vec<(usize, &[u8])> {
    let mut fields = Vec::new();
    if !data.starts_with(&[0xfe, 0xff]) {
        return fields;
    }
    let Some(section) = u32_at(&data, 44).and_then(|start| data.get(start..)) else {
        return fields;
    };
    let Some(section) = u32_at(section, 0).and_then(|n| section.get(..n)) else {
        return fields;
    };
    let Some(n @ 1..=512) = u32_at(section, 4) else {
        return fields;
    };
    let Some(table) = section.get(8..8 + n * 8) else {
        return fields;
    };
    let mut seen = [false; 256];
    for entry in table.as_chunks::<8>().0 {
        let Some(id) = u32_at(entry, 0) else { continue };
        if id >= seen.len() || std::mem::replace(&mut seen[id], true) {
            continue;
        }
        let Some(field) = u32_at(entry, 4).and_then(|start| section.get(start..)) else {
            continue;
        };
        fields.push((id, field));
    }
    fields
}
