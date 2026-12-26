//! Shared generated photo-header fixtures for host tests.
use image::{ImageEncoder, codecs::jpeg::JpegEncoder};
use std::path::Path;

/// Writes a small JPEG at 33.5 degrees latitude and 70.5 degrees longitude.
///
/// The supplied compass references select signs or deliberately invalid metadata.
/// Latitude and longitude references normally contain `N`/`S` and `E`/`W`,
/// respectively, followed by three zero bytes.
///
/// # Errors
/// Returns file creation or JPEG metadata/encoding failures.
pub fn write_gps_jpeg(
    path: &Path,
    latitude_ref: [u8; 4],
    longitude_ref: [u8; 4],
) -> image::ImageResult<()> {
    let mut encoder = JpegEncoder::new(std::fs::File::create(path)?);
    encoder
        .set_exif_metadata(gps_exif(latitude_ref, longitude_ref))
        .map_err(image::ImageError::Unsupported)?;
    encoder.write_image(&[128; 8 * 8 * 3], 8, 8, image::ExtendedColorType::Rgb8)
}

/// Returns a persisted header for assertions without probing the source.
///
/// This cache inspection supplies no source validation or content-read authorization.
pub fn cached_metadata(path: &Path, revision: u64) -> Option<super::Metadata> {
    let cache = super::cache_path(path, revision)?;
    let cached: super::CachedMetadata = serde_json::from_slice(&std::fs::read(cache).ok()?).ok()?;
    Some(cached.metadata)
}

fn gps_exif(latitude_ref: [u8; 4], longitude_ref: [u8; 4]) -> Vec<u8> {
    let mut exif = b"II*\0\x08\0\0\0".to_vec();
    // Primary IFD points at the GPS directory, which contains both axes and references.
    exif.extend([1, 0, 0x25, 0x88, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0]);
    exif.extend([4, 0]);
    for (tag, kind, count, value) in [
        (1u16, 2u16, 2u32, latitude_ref),
        (2, 5, 3, 80u32.to_le_bytes()),
        (3, 2, 2, longitude_ref),
        (4, 5, 3, 104u32.to_le_bytes()),
    ] {
        exif.extend(tag.to_le_bytes());
        exif.extend(kind.to_le_bytes());
        exif.extend(count.to_le_bytes());
        exif.extend(value);
    }
    exif.extend([0; 4]);
    for part in [33u32, 1, 30, 1, 0, 1, 70, 1, 30, 1, 0, 1] {
        exif.extend(part.to_le_bytes());
    }
    exif
}
