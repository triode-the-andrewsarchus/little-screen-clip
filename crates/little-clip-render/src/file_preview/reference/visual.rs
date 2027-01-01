use super::raster::{fit, resize};
use clip_file_formats::reference::{Swatch, sprite::Animation};
use image::{GenericImageView, RgbaImage, imageops::FilterType};
use little_clip_core::ImageThumbnail;
use tiny_skia::{Color, Paint, Pixmap, Rect, Transform};

pub(super) fn swatches(colors: &[Swatch]) -> Option<ImageThumbnail> {
    let stride = colors.len().div_ceil(96).max(1);
    let count = colors.len().div_ceil(stride) as u32;
    let columns = count.min(12);
    let rows = count.div_ceil(columns.max(1));
    let edge = (320 / columns.max(1)).min(196 / rows.max(1)).min(56);
    let mut pixmap = Pixmap::new(columns * edge, rows * edge)?;
    pixmap.fill(Color::from_rgba8(18, 22, 26, 255));
    let mut paint = Paint::default();
    for (index, swatch) in colors.iter().step_by(stride).enumerate() {
        let index = index as u32;
        let [r, g, b] = swatch.rgb;
        paint.set_color_rgba8(r, g, b, 255);
        let rect = Rect::from_xywh(
            (index % columns * edge + 2) as f32,
            (index / columns * edge + 2) as f32,
            (edge - 4) as f32,
            (edge - 4) as f32,
        )?;
        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
    }
    Some(ImageThumbnail {
        width: pixmap.width(),
        height: pixmap.height(),
        premultiplied_rgba: pixmap.take(),
    })
}

pub(super) fn frame(animation: &Animation, atlas: ImageThumbnail) -> Option<ImageThumbnail> {
    let image = RgbaImage::from_raw(atlas.width, atlas.height, atlas.premultiplied_rgba)?;
    let columns = animation.columns as u32;
    let count = animation.durations.len() as u32;
    if columns == 0 || count == 0 {
        return None;
    }
    let rows = count.div_ceil(columns);
    let width = image.width() / columns;
    let height = image.height() / rows;
    if width == 0 || height == 0 {
        return None;
    }
    let view = |index| {
        image.view(
            index % columns * width,
            index / columns * height,
            width,
            height,
        )
    };
    let face = (0..count)
        .map(view)
        .find(|frame| frame.pixels().any(|(_, _, pixel)| pixel[3] != 0))
        .unwrap_or_else(|| view(0));
    let scale = fit(width, height);
    let scale = if scale >= 1. { scale.floor() } else { scale };
    Some(resize(&*face, scale, FilterType::Nearest))
}
