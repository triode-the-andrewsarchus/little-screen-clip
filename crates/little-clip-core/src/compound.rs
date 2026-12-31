//! Bounded, read-only access to named streams and first-section property sets
//! shared by saved CAD documents and legacy Office previews.
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, codecs::bmp::BmpDecoder};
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
    let Some(section) = u32_at(data, 44).and_then(|start| data.get(start..)) else {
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
    // Include unknown properties when delimiting byte ranges. A malformed
    // clipboard length must never expose a picture from the next field.
    let entries = table.as_chunks::<8>().0;
    let mut bounds = entries
        .iter()
        .filter_map(|e| u32_at(e, 4))
        .filter(|&offset| (8 + table.len()..section.len()).contains(&offset))
        .collect::<Vec<_>>();
    bounds.push(section.len());
    bounds.sort_unstable();
    let mut seen = [false; 256];
    for entry in entries {
        let Some(id) = u32_at(entry, 0) else { continue };
        if id >= seen.len() || std::mem::replace(&mut seen[id], true) {
            continue;
        }
        let Some(start) = u32_at(entry, 4) else {
            continue;
        };
        let Ok(index) = bounds.binary_search(&start) else {
            continue;
        };
        let Some(&end) = bounds.get(index + 1) else {
            continue;
        };
        let field = &section[start..end];
        fields.push((id, field));
    }
    fields
}

pub(crate) const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

pub(crate) fn locate(haystack: &[u8], needle: &[u8], limit: usize) -> Option<usize> {
    haystack[..haystack.len().min(limit)]
        .windows(needle.len())
        .position(|w| w == needle)
}

/// Decode only a recognized preview at the named property's declared offset.
/// Accept platform and format words in front of a bitmap, never an attachment.
pub(crate) fn clipboard_image(
    field: &[u8],
    picture: impl Fn(&[u8]) -> Option<crate::ImageThumbnail>,
) -> Option<crate::ImageThumbnail> {
    if u32_at(field, 0)? != 71 {
        return None;
    }
    let bytes = field.get(8..)?.get(..u32_at(field, 4)?)?;
    if let Some(start) = locate(bytes, PNG, 96) {
        return picture(&bytes[start..]);
    }
    // VT_CF may have a platform marker and a clipboard format before the DIB.
    [8, 4, 0]
        .into_iter()
        .find_map(|at| picture(bytes.get(at..)?))
}

/// Read only saved raster data, with the caller's dimension and allocation budgets.
pub(crate) fn decode_picture(data: &[u8], edge: u32, max_alloc: u64) -> Option<DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(edge);
    limits.max_image_height = Some(edge);
    limits.max_alloc = Some(max_alloc);
    if matches!(u32_at(data, 0), Some(40 | 108 | 124)) {
        let mut decoder = BmpDecoder::new_without_file_header(Cursor::new(data)).ok()?;
        decoder.set_limits(limits).ok()?;
        DynamicImage::from_decoder(decoder).ok()
    } else {
        let fmt = image::guess_format(data).ok()?;
        if !matches!(fmt, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Bmp) {
            return None;
        }
        let mut reader = ImageReader::with_format(Cursor::new(data), fmt);
        reader.limits(limits);
        reader.decode().ok()
    }
}
