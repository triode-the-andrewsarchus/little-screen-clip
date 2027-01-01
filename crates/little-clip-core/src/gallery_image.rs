//! Select an embedded HEIF preview before decoding the primary image.
pub mod classic;
pub mod cursor;
pub mod hash;
pub mod metadata;
pub mod thumbnail;
mod thumbnail_cache;

use crate::ImageThumbnail;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_HEIF_PIXELS: u64 = 32 * 1024 * 1024;

/// Reads the primary HEIF image's displayed dimensions, including native crop/rotation.
/// Inspects container metadata through a seekable stream without decoding pixels.
pub fn heif_dimensions(file: std::fs::File) -> Option<(u32, u32)> {
    let context = read_context(file)?;
    let handle = context.primary_image_handle().ok()?;
    Some((handle.width(), handle.height()))
}

/// Decodes the smallest suitable HEIF thumbnail (or its primary image).
/// Returns `None` for unsupported containers, cancelled work, or oversized rasters.
pub fn heif_thumbnail(
    file: std::fs::File,
    edge: u32,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    use libheif_rs::{ColorSpace, LibHeif, RgbChroma};
    let context = read_context(file)?;
    let primary = context.primary_image_handle().ok()?;
    let mut ids = vec![0; primary.number_of_thumbnails()];
    primary.thumbnail_ids(&mut ids);
    let mut choices: Vec<_> = ids
        .into_iter()
        .filter_map(|id| primary.thumbnail(id).ok())
        .collect();
    choices.push(primary);
    choices.sort_by_key(|handle| u64::from(handle.width()) * u64::from(handle.height()));
    let handle = choices
        .iter()
        .find(|handle| handle.width().max(handle.height()) >= edge)
        .or_else(|| choices.last())?;
    if cancelled.load(Ordering::Relaxed)
        || u64::from(handle.width()) * u64::from(handle.height()) > MAX_HEIF_PIXELS
    {
        return None;
    }
    let decoded = LibHeif::new()
        .decode(handle, ColorSpace::Rgb(RgbChroma::Rgba), None)
        .ok()?;
    let planes = decoded.planes();
    let plane = planes.interleaved?;
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let image = rgba_plane(plane.width, plane.height, plane.stride, plane.data)?;
    let target = (edge.min(image.width()), edge.min(image.height()));
    let small = image::DynamicImage::ImageRgba8(image)
        .thumbnail(target.0, target.1)
        .to_rgba8();
    Some(ImageThumbnail::from_rgba(small))
}

fn rgba_plane(width: u32, height: u32, stride: usize, data: &[u8]) -> Option<image::RgbaImage> {
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) > MAX_HEIF_PIXELS {
        return None;
    }
    let row_bytes = (width as usize).checked_mul(4)?;
    let rows = height as usize;
    let required = (rows - 1).checked_mul(stride)?.checked_add(row_bytes)?;
    if stride < row_bytes || data.len() < required {
        return None;
    }
    let mut pixels = Vec::with_capacity(row_bytes.checked_mul(rows)?);
    for row in data.chunks(stride).take(rows) {
        pixels.extend_from_slice(row.get(..row_bytes)?);
    }
    image::RgbaImage::from_raw(width, height, pixels)
}

fn read_context(file: std::fs::File) -> Option<libheif_rs::HeifContext<'static>> {
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    let reader = libheif_rs::StreamReader::new(std::io::BufReader::new(file), metadata.len());
    libheif_rs::HeifContext::read_from_reader(Box::new(reader)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn rgba_plane_strips_padding_and_rejects_short_rows() {
        let data = [1, 2, 3, 4, 99, 5, 6, 7, 8];
        let image = rgba_plane(1, 2, 5, &data).unwrap();
        assert_eq!(image.into_raw(), [1, 2, 3, 4, 5, 6, 7, 8]);
        assert!(rgba_plane(1, 2, 5, &data[..8]).is_none());
        assert!(rgba_plane(1, 2, 3, &data).is_none());
        assert!(rgba_plane(1, 2, 0, &data).is_none());
        assert!(rgba_plane(u32::MAX, 2, usize::MAX, &[]).is_none());
    }
    #[test]
    fn heif_and_avif_previews_obey_requested_resolution_and_cancellation() {
        for extension in ["heic", "avif"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(format!("gradient.{extension}"));
            let dimensions = heif_dimensions(std::fs::File::open(&path).unwrap()).unwrap();
            assert!(dimensions.0 > 0 && dimensions.1 > 0);
            let thumbnail = heif_thumbnail(
                std::fs::File::open(&path).unwrap(),
                32,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert!(thumbnail.width <= 32 && thumbnail.height <= 32);
            assert_eq!(
                thumbnail.premultiplied_rgba.len(),
                (thumbnail.width * thumbnail.height * 4) as usize
            );
            assert!(
                heif_thumbnail(
                    std::fs::File::open(&path).unwrap(),
                    32,
                    &AtomicBool::new(true)
                )
                .is_none()
            );
        }
    }
}
