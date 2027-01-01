//! Fit premultiplied thumbnails to the file card's drawing area.

use image::{GenericImageView, Rgba, RgbaImage, imageops::FilterType};
use little_clip_core::ImageThumbnail;

pub(super) fn fit(width: u32, height: u32) -> f32 {
    (320. / width as f32).min(192. / height as f32)
}

pub(super) fn fitted(image: ImageThumbnail, magnify: bool) -> Option<ImageThumbnail> {
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let scale = fit(image.width, image.height);
    let (scale, filter) = if magnify && scale > 1. {
        (scale.floor(), FilterType::Nearest)
    } else {
        (scale.min(1.), FilterType::Triangle)
    };
    if scale == 1. {
        return Some(image);
    }
    let image = RgbaImage::from_raw(image.width, image.height, image.premultiplied_rgba)?;
    Some(resize(&image, scale, filter))
}

pub(super) fn resize(
    image: &impl GenericImageView<Pixel = Rgba<u8>>,
    scale: f32,
    filter: FilterType,
) -> ImageThumbnail {
    let width = (image.width() as f32 * scale).round().max(1.) as u32;
    let height = (image.height() as f32 * scale).round().max(1.) as u32;
    ImageThumbnail {
        width,
        height,
        // Keep premultiplied channels, including transparency when resampling.
        premultiplied_rgba: image::imageops::resize(image, width, height, filter).into_raw(),
    }
}
