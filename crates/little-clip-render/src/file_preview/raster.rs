//! Fit premultiplied thumbnails to the file card's drawing area.

use super::Preview;
use image::{GenericImageView, Rgba, RgbaImage, imageops::FilterType};
use little_clip_core::{
    ImageThumbnail, blend_image, file_inventory, file_source, gallery_image::thumbnail::RawStrip,
    raw_image,
};
use std::{path::Path, sync::atomic::AtomicBool};

#[cfg(test)]
mod tests;

pub(super) fn candidate(path: &Path) -> bool {
    raw_image::is_raw_image_path(path)
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("blend"))
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let ext = path.extension()?;
    let image = if ext.eq_ignore_ascii_case("blend") {
        blend_image::thumbnail(path, cancel).ok()?
    } else {
        // Most camera files already became an Image payload. A FileBatch
        // still needs the sensor fallback used by the Files preview worker.
        if ext.eq_ignore_ascii_case("cap") && !raw_image::phase_one_capture(path, cancel) {
            return None;
        }
        if ext.eq_ignore_ascii_case("raw") || ext.eq_ignore_ascii_case("gpr") {
            let header = file_source::read_file_bytes(path, 4, false, true).ok()?;
            if !matches!(header.as_slice(), b"II*\0" | b"MM\0*" | b"IIU\0") {
                return None;
            }
        }
        let revision = file_inventory::current_revision(path).ok()?;
        let strip = RawStrip::prepare(path, revision, cancel).ok()?;
        strip.finish(cancel).ok()?.1
    };
    fitted(image, false).map(Preview::thumbnail)
}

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
