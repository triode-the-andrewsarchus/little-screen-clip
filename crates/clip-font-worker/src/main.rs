//! Normalize legacy outlines in the read-only preview sandbox. No font source,
//! PostScript interpreter or filesystem lookup is passed to the desktop host.
#![forbid(unsafe_code)]

mod cff;
mod opentype;
mod sfd;
#[cfg(test)]
mod tests;

use opentype::Outlines;
use read_fonts::{
    ps::{FontMatrix, type1::Type1Font},
    types::GlyphId,
};
use std::{
    io::{self, Read, Write},
    process::ExitCode,
};

const MAX_BYTES: usize = 32 << 20;
const MAX_GLYPHS: usize = 16_384;
const MAX_COMMANDS: usize = 2_000_000;

fn main() -> io::Result<ExitCode> {
    let mut bytes = Vec::new();
    std::fs::File::open("/input")?
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    let ext = std::env::args().nth(1).unwrap_or_default();
    let Some(data) = convert(&ext, &bytes) else {
        // Request the original fontTools reader before publishing any bytes.
        return Ok(ExitCode::from(3));
    };
    io::stdout().lock().write_all(&data)?;
    Ok(ExitCode::SUCCESS)
}

fn convert(ext: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    match ext {
        "pfa" if bytes.starts_with(b"%!") => type1(bytes),
        "pfb" if bytes.starts_with(b"\x80\x01") => type1(bytes),
        "sfd" => sfd::read(str::from_utf8(bytes).ok()?),
        _ => None,
    }
}

fn type1(bytes: &[u8]) -> Option<Vec<u8>> {
    let font = Type1Font::new(bytes).ok()?;
    // Match the original 1000-unit preview. Leave multiple masters and
    // nonstandard transforms or .notdef reordering to the specialist.
    if font.upem() != 1000
        || font.matrix() != FontMatrix::IDENTITY
        || font.multiple_master().is_some()
        || font.remapped_gid(GlyphId::NOTDEF) != GlyphId::NOTDEF
        || font.num_glyphs() as usize > MAX_GLYPHS
    {
        return None;
    }
    let mut out = Outlines::default();
    let mut path = Vec::new();
    for (id, name) in font.glyph_names() {
        path.clear();
        // draw() snaps unscaled coordinates down to whole font units.
        // Preserve fractional operands until the preview's single round.
        let width = font.evaluate_charstring(id, &mut path).ok()??.to_f32();
        if !(0.0..=32767.0).contains(&width) {
            return None;
        }
        out.add(
            id.to_u32(),
            name,
            None,
            width.round_ties_even() as u16,
            &path,
        )?;
    }
    if out.len() != font.num_glyphs() as usize {
        return None;
    }
    out.build(800, 200, [
        (0, font.notice()),
        (1, font.family_name()),
        (2, font.weight()),
        (4, font.full_name()),
        (5, font.version()),
        (6, font.name()),
        (10, Some("Type 1 outlines. Unicode mapping uses Adobe glyph names. Hints and companion metrics are omitted.")),
    ])
}
