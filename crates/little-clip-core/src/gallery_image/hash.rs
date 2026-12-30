//! Shared gallery preprocessing and versioned appearance hashes.
use crate::{file_source::FileSource, preview_cache::Cache};
use std::{
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Reuses the displayed SHA-256 for a guarded photo revision on a worker.
/// Use [`FileSource::sha256`] directly when verifying content for an operation.
///
/// # Errors
/// Returns a changed source, read error, timeout or cancellation.
pub fn exact_for_preview(
    source: &FileSource,
    file: &File,
    cancelled: &AtomicBool,
) -> Result<String, String> {
    static DIGESTS: Cache<(), String> = Cache::new(16 * 1024);
    source.check_file(file)?;
    let digest = DIGESTS.load(source, (), cancelled, || {
        let value = source.sha256(file, cancelled, Duration::from_secs(10))?;
        let bytes = value.capacity() + size_of::<String>();
        Ok((value, bytes))
    })?;
    Ok((*digest).clone())
}

/// Recovers straight RGBA pixels from the existing premultiplied thumbnail.
pub fn straight_pixels(thumbnail: &crate::ImageThumbnail) -> Option<image::RgbaImage> {
    let mut pixels = thumbnail.premultiplied_rgba.clone();
    clip_kernels::pixels::unpremultiply(&mut pixels);
    image::RgbaImage::from_raw(thumbnail.width, thumbnail.height, pixels)
}

/// Parses only the dHash field; version and mean-color bits are not distances.
pub fn parse_dhash(encoded: &str) -> Option<u64> {
    (encoded.len() == 20
        && encoded.starts_with('1')
        && encoded.bytes().all(|b| b.is_ascii_hexdigit()))
    .then(|| u64::from_str_radix(&encoded[4..], 16).ok())
    .flatten()
}

/// Uses shared gallery preprocessing without full-file hashing or analysis.
///
/// Run on a worker. Header/thumbnail caches and source guards are the same as
/// photo rows; raw formats use embedded previews rather than development.
///
/// # Errors
/// Returns guarded-source, revision, thumbnail or hash-representation failures.
pub fn perceptual(path: &Path, revision: u64, cancelled: &AtomicBool) -> Result<u64, String> {
    let source = FileSource::capture(path)?;
    let (_, thumbnail) = thumbnail(path, revision, cancelled)?;
    let image = straight_pixels(&thumbnail).ok_or("Invalid image thumbnail")?;
    let hash = parse_dhash(&difference_hash(&image)).ok_or("Invalid perceptual hash")?;
    source.check()?;
    crate::file_inventory::check_revision(path, revision)?;
    Ok(hash)
}

pub(super) const THUMBNAIL_EDGE: u32 = 256;

/// Loads the existing 256-pixel hash input with observed source orientation.
///
/// # Errors
/// Returns metadata, cancellation or unavailable-preview failures.
pub fn thumbnail(
    path: &Path,
    revision: u64,
    cancelled: &AtomicBool,
) -> Result<(super::metadata::Metadata, crate::ImageThumbnail), String> {
    let dimensions = super::metadata::probe_cancellable(path, revision, cancelled)?;
    if cancelled.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let thumbnail = super::thumbnail::load(path, THUMBNAIL_EDGE, dimensions.orientation, cancelled)
        .ok_or("Image preview unavailable")?;
    Ok((dimensions, thumbnail))
}

/// Encodes the existing versioned mean-color and luminance-difference hash.
///
/// Four format bits and twelve coarse color bits precede 64 dHash bits. This
/// describes appearance, not source identity; use [`parse_dhash`] for distance.
pub fn difference_hash(image: &image::RgbaImage) -> String {
    let gray = image::DynamicImage::ImageRgba8(image.clone()).into_luma8();
    let small = image::imageops::resize(&gray, 9, 8, image::imageops::FilterType::Triangle);
    let mut hash = 0_u64;
    for y in 0..8 {
        for x in 0..8 {
            hash = (hash << 1) | u64::from(small[(x, y)][0] > small[(x + 1, y)][0]);
        }
    }
    let mut sums = [0_u64; 3];
    let mut weight = 0_u64;
    for pixel in image.pixels() {
        let alpha = u64::from(pixel[3]);
        weight += alpha;
        for channel in 0..3 {
            sums[channel] += u64::from(pixel[channel]) * alpha;
        }
    }
    let color = sums.map(|sum| (sum / weight.max(1)) as u8 >> 4);
    format!("1{:x}{:x}{:x}{hash:016x}", color[0], color[1], color[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cached_display_hash_still_needs_the_same_live_source_and_handle() {
        let photo = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(photo.path(), b"old").unwrap();
        let source = FileSource::capture(photo.path()).unwrap();
        let token = AtomicBool::new(false);
        let read = |s: &FileSource, file: &File| exact_for_preview(s, file, &token);
        let first = read(&source, photo.as_file()).unwrap();
        assert_eq!(read(&source, photo.as_file()).unwrap(), first);
        token.store(true, Ordering::Relaxed);
        assert!(read(&source, photo.as_file()).is_err());
        token.store(false, Ordering::Relaxed);
        let other = tempfile::NamedTempFile::new_in(photo.path().parent().unwrap()).unwrap();
        std::fs::write(other.path(), b"new").unwrap();
        assert!(read(&source, other.as_file()).is_err());
        let replaced = other.persist(photo.path()).unwrap();
        assert!(read(&source, photo.as_file()).is_err());
        let new = FileSource::capture_file(&replaced).unwrap();
        let current = read(&new, &replaced).unwrap();
        assert_ne!(current, first);
        assert_eq!(
            current,
            new.sha256(&replaced, &token, Duration::MAX).unwrap()
        );
    }
}
