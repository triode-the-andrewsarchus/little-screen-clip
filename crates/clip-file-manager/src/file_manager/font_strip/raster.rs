use super::Document;
use clip_file_formats::inspection::outline::glyph_path;
use little_clip_core::ImageThumbnail;
use std::sync::atomic::{AtomicBool, Ordering};
use tiny_skia::{FillRule, Paint, Pixmap, Transform};

pub(super) fn draw(
    pixmap: &mut Pixmap,
    face: &ttf_parser::Face<'_>,
    text: &str,
    row: f32,
    height: f32,
    color: [u8; 3],
    token: &AtomicBool,
) -> Option<()> {
    let extent = (f32::from(face.ascender()) - f32::from(face.descender()))
        .max(f32::from(face.units_per_em()));
    let scale = (height - 2.0).max(1.0) / extent;
    let advance = text
        .chars()
        .filter_map(|c| face.glyph_index(c))
        .map(|g| f32::from(face.glyph_hor_advance(g).unwrap_or(0)))
        .sum::<f32>();
    let scale = scale.min((pixmap.width() as f32 - 4.0).max(1.0) / advance.max(1.0));
    let baseline = row + (height - extent * scale) / 2.0 + f32::from(face.ascender()) * scale;
    let mut x = if text.chars().count() <= 2 {
        ((pixmap.width() as f32 - advance * scale) / 2.0).max(2.0)
    } else {
        2.0
    };
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], 255);
    for ch in text.chars() {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        let Some(glyph) = face.glyph_index(ch) else {
            x += f32::from(face.units_per_em()) * scale * 0.5;
            continue;
        };
        if let Some(path) = glyph_path(face, glyph) {
            pixmap.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::from_row(scale, 0.0, 0.0, -scale, x, baseline),
                None,
            );
        }
        x += f32::from(face.glyph_hor_advance(glyph).unwrap_or(0)) * scale;
    }
    Some(())
}
pub(super) fn thumbnail(document: &Document, token: &AtomicBool) -> Option<ImageThumbnail> {
    let face = ttf_parser::Face::parse(&document.bytes, 0).ok()?;
    let mut pixmap = Pixmap::new(128, 128)?;
    let letters = if face.glyph_index('A').is_some() {
        "Aa".to_string()
    } else {
        document.sample.chars().take(2).collect()
    };
    draw(&mut pixmap, &face, &letters, 0.0, 128.0, [255; 3], token)?;
    Some(ImageThumbnail {
        width: 128,
        height: 128,
        premultiplied_rgba: pixmap.take(),
    })
}
pub(in crate::file_manager) fn render(
    document: &Document,
    width: u32,
    height: u32,
    color: [u8; 3],
    token: &AtomicBool,
) -> Option<ImageThumbnail> {
    let width = width.clamp(1, 4096);
    let height = height.clamp(1, 512);
    let face = ttf_parser::Face::parse(&document.bytes, 0).ok()?;
    let mut pixmap = Pixmap::new(width, height)?;
    let row_height = height as f32 / document.sample.lines().count().max(1) as f32;
    for (index, text) in document.sample.lines().enumerate() {
        draw(
            &mut pixmap,
            &face,
            text,
            index as f32 * row_height,
            row_height,
            color,
            token,
        )?;
    }
    Some(ImageThumbnail {
        width,
        height,
        premultiplied_rgba: pixmap.take(),
    })
}
