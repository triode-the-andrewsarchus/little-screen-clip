//! Render a few glyphs from one admitted font without loading related files.

use super::{Preview, Summary};
use clip_file_formats::inspection::{
    self, Visual, outline,
    visual::{BitmapFont, Glyph, Kind},
};
use little_clip_core::{
    ImageThumbnail,
    file_format::{Format, inspection_extension, lowercase_extension},
    file_source::ReadCheck,
};
use std::{
    borrow::Cow,
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use tiny_skia::{Color, FillRule, Paint, Pixmap, PremultipliedColorU8, Transform};
use ttf_parser::{Face, GlyphId, name_id};

#[cfg(test)]
mod tests;

const SAMPLE: [char; 4] = ['A', 'a', '0', '&'];
const INK: [u8; 4] = [235, 239, 246, 255];

fn extension(path: &Path) -> Option<Cow<'_, str>> {
    let ext = lowercase_extension(path)?;
    let ext = if ext == "gz" {
        inspection_extension(path)?
    } else {
        ext
    };
    (Format::for_path(path) == Some(Format::Font)
        || matches!(
            ext.as_ref(),
            "afm"
                | "pfm"
                | "fnt"
                | "fon"
                | "bdf"
                | "pcf"
                | "pcf.gz"
                | "psf"
                | "psf.gz"
                | "psfu"
                | "psfu.gz"
        ))
    .then_some(ext)
}

pub(super) fn candidate(path: &Path) -> bool {
    extension(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let ext = extension(path)?;
    let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    if matches!(ext.as_ref(), "fnt" | "pfm")
        && inspection::probe::recognize(&file, path, cancel) != Some(ext.as_ref())
    {
        return None;
    }
    let preview = if Format::for_path(path) == Some(Format::Font) {
        read_outline(&mut file, &ext, cancel)?
    } else {
        read_asset(&mut file, &ext, cancel)?
    };
    source.check_file(&file).ok()?;
    (!cancel.load(Ordering::Relaxed)).then_some(preview)
}

fn read_outline(file: &mut File, ext: &str, cancel: &AtomicBool) -> Option<Preview> {
    let mut bytes = inspection::outline_bytes(file, ext, cancel).ok()?;
    if ext == "eot" {
        let (start, _) = outline::eot_payload(&bytes).ok()?;
        bytes.drain(..start);
    }
    let bytes = outline::decode(bytes, cancel).ok()?;
    let face = Face::parse(&bytes, 0).ok()?;
    if let Some(image) = outline_specimen(&face, cancel) {
        return Some(Preview::thumbnail(image));
    }

    let family = [name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY]
        .into_iter()
        .find_map(|id| {
            face.names()
                .into_iter()
                .filter(|name| name.name_id == id && name.is_unicode())
                .min_by_key(|name| name.language_id != 0x409)
                .and_then(|name| name.to_string())
        })
        .unwrap_or_default();
    let mut summary = Summary::new(format!("{} font", ext.to_uppercase()), family);
    summary.row("Glyphs", face.number_of_glyphs().to_string());
    summary.row("Weight", face.weight().to_number().to_string());
    if let Some(faces) = ttf_parser::fonts_in_collection(&bytes) {
        summary.row("Faces", faces.to_string());
    }
    Some(Preview::Summary(summary))
}

fn read_asset(file: &mut File, ext: &str, cancel: &AtomicBool) -> Option<Preview> {
    let inspection = inspection::read_strip(file, ext, cancel).ok()?;
    let report = inspection.report;
    let Visual::Asset(asset) = report.visual else {
        return None;
    };
    match &asset.kind {
        Kind::Font(faces) => {
            if let Some(image) = faces.iter().find_map(|font| bitmap_specimen(font, cancel)) {
                return Some(Preview::thumbnail(image));
            }
        }
        Kind::Metrics(_) => {}
        _ => return None,
    }

    let mut summary = Summary::new(report.title, report.summary);
    for row in report.rows.iter().take(6) {
        summary.row(&row.name, &row.value);
    }
    Some(Preview::Summary(summary))
}

fn select<T>(
    ids: impl Iterator<Item = u32>,
    cancel: &AtomicBool,
    mut decode: impl FnMut(u32) -> Option<T>,
) -> Vec<T> {
    let mut glyphs = Vec::with_capacity(SAMPLE.len());
    let mut selected = Vec::with_capacity(SAMPLE.len());
    for id in ids.take(512) {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !selected.contains(&id)
            && let Some(glyph) = decode(id)
        {
            selected.push(id);
            glyphs.push(glyph);
            if glyphs.len() == SAMPLE.len() {
                break;
            }
        }
    }
    glyphs
}

fn outline_specimen(face: &Face<'_>, cancel: &AtomicBool) -> Option<ImageThumbnail> {
    // Glyph IDs also work for icon fonts and faces with a non-Unicode cmap.
    let ids = SAMPLE
        .into_iter()
        .filter_map(|ch| face.glyph_index(ch).map(|id| id.0))
        .chain(1..face.number_of_glyphs())
        .map(u32::from);
    let glyphs = select(ids, cancel, |id| {
        let path = outline::glyph_path(face, GlyphId(id as u16))?;
        let bounds = path.bounds();
        (bounds.width() > 0. && bounds.height() > 0.).then_some(path)
    });
    let mut paint = Paint::default();
    paint.set_color_rgba8(INK[0], INK[1], INK[2], INK[3]);
    specimen(
        &glyphs,
        |path| {
            let b = path.bounds();
            [b.width(), b.top(), b.bottom()]
        },
        |pixmap, path, [center, baseline], scale| {
            let b = path.bounds();
            pixmap.fill_path(
                path,
                &paint,
                FillRule::Winding,
                Transform::from_row(
                    scale,
                    0.,
                    0.,
                    -scale,
                    center - (b.left() + b.right()) * scale / 2.,
                    baseline,
                ),
                None,
            );
        },
    )
}

fn bitmap_specimen(font: &BitmapFont, cancel: &AtomicBool) -> Option<ImageThumbnail> {
    let ids = SAMPLE
        .into_iter()
        .map(u32::from)
        .chain(font.glyphs.keys().copied());
    let mut used = Vec::with_capacity(SAMPLE.len());
    let glyphs = select(ids, cancel, |id| {
        let glyph = *font.glyphs.get(&id)?;
        let position = (glyph.x, glyph.y, glyph.width, glyph.height);
        if used.contains(&position) || !has_ink(font, glyph) {
            return None;
        }
        used.push(position);
        Some(glyph)
    });
    specimen(
        &glyphs,
        |glyph| {
            let top = f32::from(glyph.top);
            [glyph.width as f32, top - glyph.height as f32, top]
        },
        |pixmap, glyph, position, scale| paint_bitmap(pixmap, font, *glyph, position, scale),
    )
}

fn has_ink(font: &BitmapFont, glyph: Glyph) -> bool {
    (0..glyph.height).any(|y| {
        let start = (glyph.y + y) * font.width + glyph.x;
        font.mask[start..start + glyph.width]
            .iter()
            .any(|&alpha| alpha != 0)
    })
}

fn paint_bitmap(
    pixmap: &mut Pixmap,
    font: &BitmapFont,
    glyph: Glyph,
    [center, baseline]: [f32; 2],
    scale: f32,
) {
    let w = (glyph.width as f32 * scale).round().max(1.) as usize;
    let h = (glyph.height as f32 * scale).round().max(1.) as usize;
    let x = (center - w as f32 / 2.).round() as usize;
    let y = (baseline - f32::from(glyph.top) * scale).round() as usize;
    let stride = pixmap.width() as usize;
    let ink = PremultipliedColorU8::from_rgba(INK[0], INK[1], INK[2], INK[3]).unwrap();
    let pixels = pixmap.pixels_mut();
    for row in 0..h {
        let begin = (glyph.y + row * glyph.height / h) * font.width + glyph.x;
        for column in 0..w {
            if font.mask[begin + column * glyph.width / w] != 0 {
                pixels[(y + row) * stride + x + column] = ink;
            }
        }
    }
}

fn specimen<T>(
    glyphs: &[T],
    bounds: impl Fn(&T) -> [f32; 3],
    mut draw: impl FnMut(&mut Pixmap, &T, [f32; 2], f32),
) -> Option<ImageThumbnail> {
    if glyphs.is_empty() {
        return None;
    }
    let width = (glyphs.len() as u32 * 80).max(112);
    let height = 112;
    let column = width as f32 / glyphs.len() as f32;
    let [widest, bottom, top] = glyphs
        .iter()
        .map(bounds)
        .fold([0_f32; 3], |[w, lo, hi], [width, bottom, top]| {
            [w.max(width), lo.min(bottom), hi.max(top)]
        });
    let scale = ((column - 14.) / widest).min((height as f32 - 20.) / (top - bottom));
    let baseline = height as f32 / 2. + (top + bottom) * scale / 2.;
    let background = Color::from_rgba8(18, 22, 26, 255);
    let mut pixmap = Pixmap::new(width, height)?;
    pixmap.fill(background);
    for (index, glyph) in glyphs.iter().enumerate() {
        draw(
            &mut pixmap,
            glyph,
            [(index as f32 + 0.5) * column, baseline],
            scale,
        );
    }
    let pixels = pixmap.pixels();
    pixels
        .iter()
        .any(|pixel| *pixel != pixels[0])
        .then(|| ImageThumbnail {
            width,
            height,
            premultiplied_rgba: pixmap.take(),
        })
}
