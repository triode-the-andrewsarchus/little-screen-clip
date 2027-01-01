//! Normalize enveloped fonts and extract a single glyph's outline without shaping.
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_skia::{Path, PathBuilder};
use ttf_parser::{Face, GlyphId, OutlineBuilder};

const MAX_FONT_BYTES: usize = 32 * 1024 * 1024;

/// Remove a WOFF/WOFF2 envelope after checking the declared and actual sizes.
/// Other blobs are returned unchanged for the face parser to validate.
pub fn decode(bytes: Vec<u8>, token: &AtomicBool) -> Result<Vec<u8>, String> {
    let signature = bytes.get(..4).unwrap_or_default();
    if !matches!(signature, b"wOFF" | b"wOF2") {
        return Ok(bytes);
    }
    cancelled(token)?;
    // WOFF2's decoder independently caps its directory-derived expansion and
    // reconstruction at 128 MiB; the header is only an additional admission check.
    let declared_size = word(&bytes, 16)? as usize;
    if declared_size == 0 || declared_size > MAX_FONT_BYTES {
        return Err("Decoded font preview is limited to 32 MiB".into());
    }
    let tables = u16::from_be_bytes(
        bytes
            .get(12..14)
            .ok_or("Truncated web font header")?
            .try_into()
            .map_err(|_| "Invalid web font header")?,
    ) as usize;
    if tables == 0 || tables > 4095 {
        return Err("Invalid web font table count".into());
    }
    let decoded = match signature {
        b"wOFF" => {
            validate_woff_tables(&bytes, tables, declared_size)?;
            wuff::decompress_woff1(&bytes)
        }
        _ => wuff::decompress_woff2(&bytes),
    }
    .map_err(|error| format!("Cannot decode web font: {error}"))?;
    cancelled(token)?;
    if decoded.len() > MAX_FONT_BYTES {
        return Err("Decoded font preview is limited to 32 MiB".into());
    }
    Ok(decoded)
}

// WOFF1's decoder trusts table origLength for allocation. Validate the entire
// reconstructed size, not just totalSfntSize, before allowing decompression.
fn validate_woff_tables(bytes: &[u8], tables: usize, declared_size: usize) -> Result<(), String> {
    let directory = bytes
        .get(44..44 + tables * 20)
        .ok_or("Truncated WOFF table directory")?;
    let mut total = 12 + tables * 16;
    for entry in directory.as_chunks::<20>().0.iter() {
        let compressed = word(entry, 8)? as usize;
        let original = word(entry, 12)? as usize;
        if compressed > original || original > MAX_FONT_BYTES {
            return Err("Invalid WOFF table length".into());
        }
        total = total
            .checked_add((original + 3) & !3)
            .ok_or("Invalid WOFF table size")?;
        if total > MAX_FONT_BYTES {
            return Err("Decoded font preview is limited to 32 MiB".into());
        }
    }
    if total != declared_size {
        return Err("Inconsistent WOFF decoded size".into());
    }
    Ok(())
}
fn word(bytes: &[u8], offset: usize) -> Result<u32, String> {
    super::field_at(bytes, offset).map(u32::from_be_bytes)
}

/// Return the offset and version of an uncompressed, unprotected EOT payload.
pub fn eot_payload(data: &[u8]) -> Result<(usize, u32), String> {
    let le = |at| word(data, at).map(u32::swap_bytes);
    let version = le(8)?;
    if le(0)? as usize != data.len()
        || data.get(34..36) != Some(b"LP")
        || !matches!(version, 0x10000 | 0x20001 | 0x20002)
    {
        return Err("Invalid Embedded OpenType header".into());
    }
    if le(12)? & (0x4 | 0x10000000) != 0 {
        return Err("Compressed or protected EOT payloads cannot be previewed".into());
    }
    let length = le(4)? as usize;
    let start = data
        .len()
        .checked_sub(length)
        .filter(|&n| n >= 82 && length >= 12)
        .ok_or("Invalid EOT payload length")?;
    Ok((start, version))
}

/// Obtain the filled path of a glyph in design units (positive y is up).
pub fn glyph_path(face: &Face<'_>, id: GlyphId) -> Option<Path> {
    let mut outline = Outline(PathBuilder::new());
    face.outline_glyph(id, &mut outline)?;
    outline.0.finish()
}

struct Outline(PathBuilder);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.0.close();
    }
}

fn cancelled(token: &AtomicBool) -> Result<(), String> {
    if token.load(Ordering::Relaxed) {
        Err("Preview cancelled".into())
    } else {
        Ok(())
    }
}
