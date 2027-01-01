//! Resolution-aware thumbnails; full RAW development is never a gallery operation.
mod raw;
pub use raw::RawStrip;

use crate::{
    ImageThumbnail,
    file_source::{FileSource, ReadCheck},
};
use image::ImageDecoder;
use std::{
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Loads a source-validated, resolution-specific thumbnail on a worker.
///
/// Reuses the existing compressed cache and per-source decode lock. RAW inputs
/// use embedded previews. Returns `None` for unavailable, changed, oversized or
/// cancelled sources; no layout or UI state is retained here.
pub fn load(
    path: &Path,
    edge: u32,
    orientation: u8,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    load_checked(
        path,
        edge,
        orientation,
        None,
        &ReadCheck::default(),
        cancelled,
    )
}

/// Loads a thumbnail after validating the caller's source observation, including cache hits.
pub fn load_checked(
    path: &Path,
    edge: u32,
    orientation: u8,
    expected: Option<&FileSource>,
    check: &ReadCheck,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let (mut file, source) = check.open(path, expected, cancelled).ok()?;
    let validate = || {
        check.validate(cancelled).ok()?;
        (FileSource::capture(path).ok()? == source && !cancelled.load(Ordering::Relaxed))
            .then_some(())
    };
    let cache = super::thumbnail_cache::path(&source, edge, orientation);
    let cached = || cache.as_deref().and_then(super::thumbnail_cache::load);
    if let Some(image) = cached() {
        validate()?;
        return Some(image);
    }
    let lock = source_lock(path)?;
    let _guard = lock.lock().ok()?;
    // Another resolution request may have produced this representation while
    // we waited. Retired decodes cannot overlap a replacement for the same file.
    validate()?;
    if let Some(image) = cached() {
        validate()?;
        return Some(image);
    }
    let result = decode_source(&mut file, path, edge, orientation, cancelled);
    source.check_file(&file).ok()?;
    validate()?;
    if let (Some(path), Some(image)) = (cache, &result) {
        super::thumbnail_cache::save(&path, image);
    }
    result
}

/// Decode from a retained ordinary input. The path is a format hint only.
/// Callers own the revision check and any validation of related files.
pub fn decode_source(
    file: &mut File,
    path: &Path,
    edge: u32,
    orientation: u8,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    let mime = crate::item::guess_image_mime(path);
    if matches!(mime.as_str(), "image/heic" | "image/heif" | "image/avif") {
        return crate::gallery_image::heif_thumbnail(file.try_clone().ok()?, edge, cancelled);
    }
    if crate::raw_image::is_raw_image_path(path) {
        let decoded = crate::raw_image::decode_with_preview_tags(
            file,
            edge,
            orientation,
            super::metadata::raw_preview_tags(path),
            cancelled,
        )?;
        return thumbnail_image(decoded, edge, cancelled);
    }
    let embedded = match mime.as_str() {
        "image/jpeg" | "image/jpg" => jpeg_preview(&mut *file, edge, orientation, cancelled),
        "image/tiff" => small_tiff(file, edge, orientation, cancelled).or_else(|| {
            crate::raw_image::exiftool_raster(file, edge, orientation, false, None, cancelled)
                .and_then(|image| thumbnail_image(image, edge, cancelled))
        }),
        _ => None,
    };
    if embedded.is_some() {
        return embedded;
    }
    let (bytes, _) =
        crate::file_source::read_held_snapshot(file, crate::item::MAX_IMAGE_SOURCE_BYTES).ok()?;
    raster(&bytes, &mime, edge, 1, cancelled)
}

// An embedded JPEG cannot improve a primary image that already fits.
// Bound the input independently of the output. Large or unsupported TIFFs
// retain their embedded-preview path, and RAW never reaches this branch.
fn small_tiff(
    file: &mut File,
    edge: u32,
    orientation: u8,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    let (bytes, _) = crate::file_source::read_held_snapshot(file, 1024 * 1024).ok()?;
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(&bytes), image::ImageFormat::Tiff);
    reader.limits(crate::item::raster_preview_limits());
    let (width, height) = reader.into_dimensions().ok()?;
    if width.max(height) > edge.min(1024) || cancelled.load(Ordering::Relaxed) {
        return None;
    }
    raster(&bytes, "image/tiff", edge, orientation, cancelled)
}

fn jpeg_preview(
    file: &mut File,
    edge: u32,
    orientation: u8,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    let exif = exif::Reader::new()
        .read_from_container(&mut std::io::BufReader::new(file))
        .ok()?;
    let field = |tag| {
        exif.get_field(tag, exif::In::THUMBNAIL)?
            .value
            .get_uint(0)
            .map(|value| value as usize)
    };
    let offset = field(exif::Tag::JPEGInterchangeFormat)?;
    let length = field(exif::Tag::JPEGInterchangeFormatLength)?;
    let bytes = exif.buf().get(offset..offset.checked_add(length)?)?;
    let size = imagesize::blob_size(bytes).ok()?;
    if size.width.max(size.height) < edge as usize {
        return None;
    }
    let orientation = field(exif::Tag::Orientation).map_or(orientation, |value| value as u8);
    raster(bytes, "image/jpeg", edge, orientation, cancelled)
}

fn raster(
    bytes: &[u8],
    mime: &str,
    edge: u32,
    fallback_orientation: u8,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    let limits = crate::item::raster_preview_limits();
    if matches!(
        mime,
        "image/vnd.adobe.photoshop" | "application/x-krita" | "image/openraster"
    ) {
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        return ImageThumbnail::generate_with_limits(bytes, Some(mime), edge, edge, limits)
            .filter(|_| !cancelled.load(Ordering::Relaxed));
    }
    if bytes.starts_with(b"gimp xcf ") {
        return crate::xcf_image::render_rgba(bytes, Some((edge, edge)), cancelled)
            .ok()
            .map(ImageThumbnail::from_rgba);
    }
    if mime == "image/svg+xml" {
        let png = crate::svg_image::render_png(bytes, Some((edge, edge)), cancelled).ok()?;
        return ImageThumbnail::generate_with_limits(&png, Some("image/png"), edge, edge, limits);
    }
    let mut reader = crate::item::image_reader(bytes, Some(mime)).ok()?;
    reader.limits(limits.clone());
    let mut decoder = match reader.into_decoder() {
        Ok(decoder) => decoder,
        Err(_) => {
            return ImageThumbnail::generate_with_limits(bytes, Some(mime), edge, edge, limits);
        }
    };
    let orientation = decoder
        .orientation()
        .ok()
        .filter(|orientation| *orientation != image::metadata::Orientation::NoTransforms)
        .or_else(|| image::metadata::Orientation::from_exif(fallback_orientation))
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let mut decoded = image::DynamicImage::from_decoder(decoder).ok()?;
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    decoded.apply_orientation(orientation);
    thumbnail_image(decoded, edge, cancelled)
}

fn thumbnail_image(
    decoded: image::DynamicImage,
    edge: u32,
    cancelled: &AtomicBool,
) -> Option<ImageThumbnail> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let small = decoded
        .thumbnail(edge.min(decoded.width()), edge.min(decoded.height()))
        .to_rgba8();
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    Some(ImageThumbnail::from_rgba(small))
}

fn source_lock(path: &Path) -> Option<std::sync::Arc<std::sync::Mutex<()>>> {
    use std::{
        collections::BTreeMap,
        path::PathBuf,
        sync::{Arc, LazyLock, Mutex, Weak},
    };
    static ACTIVE: LazyLock<Mutex<BTreeMap<PathBuf, Weak<Mutex<()>>>>> =
        LazyLock::new(|| Mutex::new(BTreeMap::new()));
    let path = path.canonicalize().ok()?;
    let mut active = ACTIVE.lock().ok()?;
    active.retain(|_, lock| lock.strong_count() > 0);
    if let Some(lock) = active.get(&path).and_then(Weak::upgrade) {
        return Some(lock);
    }
    let lock = Arc::new(Mutex::new(()));
    active.insert(path, Arc::downgrade(&lock));
    Some(lock)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_thumbnail_applies_authorization_to_cached_pixels() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ordinary.png");
        image::RgbaImage::from_pixel(32, 16, image::Rgba([24, 64, 128, 255]))
            .save(&path)
            .unwrap();
        let cancelled = AtomicBool::new(false);
        assert!(load(&path, 24, 1, &cancelled).is_some());
        let source = FileSource::capture(&path).unwrap();
        let cache = super::super::thumbnail_cache::path(&source, 24, 1).unwrap();
        assert!(cache.is_file());
        let deny = ReadCheck::new(|_| Err("asset is outside the published result set".into()));
        assert!(load_checked(&path, 24, 1, None, &deny, &cancelled).is_none());
    }

    #[test]
    fn resolution_replacements_and_aliases_share_one_decode_lock() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("photo.png");
        let alias = directory.path().join("alias.png");
        std::fs::write(&path, b"header").unwrap();
        std::os::unix::fs::symlink(&path, &alias).unwrap();
        let first = source_lock(&path).unwrap();
        let replacement = source_lock(&alias).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &replacement));
        let guard = first.lock().unwrap();
        assert!(replacement.try_lock().is_err());
        drop(guard);
        assert!(replacement.try_lock().is_ok());
    }
    #[test]
    fn small_tiff_checks_bounds_and_retains_orientation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("small.tiff");
        image::RgbImage::from_pixel(48, 32, image::Rgb([12, 34, 56]))
            .save(&path)
            .unwrap();
        let mut file = File::open(&path).unwrap();
        let cancel = AtomicBool::new(false);
        assert!(small_tiff(&mut file, 47, 6, &cancel).is_none());
        let preview = small_tiff(&mut file, 48, 6, &cancel).unwrap();
        assert_eq!((preview.width, preview.height), (32, 48));
        assert_eq!(&preview.premultiplied_rgba[..4], &[12, 34, 56, 255]);
        assert!(small_tiff(&mut file, 48, 6, &AtomicBool::new(true)).is_none());
    }
    #[test]
    fn suitable_embedded_jpeg_is_used_without_decoding_the_primary_pixels() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("embedded.jpg");
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(
            160,
            80,
            image::Rgb([255, 0, 0]),
        ))
        .write_to(&mut jpeg, image::ImageFormat::Jpeg)
        .unwrap();
        let jpeg = jpeg.into_inner();
        let mut tiff = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 0, 0, 14, 0, 0, 0, 2, 0];
        for (tag, value) in [(0x0201_u16, 44_u32), (0x0202_u16, jpeg.len() as u32)] {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&4_u16.to_le_bytes());
            tiff.extend_from_slice(&1_u32.to_le_bytes());
            tiff.extend_from_slice(&value.to_le_bytes());
        }
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        tiff.extend_from_slice(&jpeg);
        let mut payload = b"Exif\0\0".to_vec();
        payload.extend_from_slice(&tiff);
        let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
        bytes.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
        bytes.extend_from_slice(&payload);
        // No primary SOF/entropy data exists: only the embedded preview is valid.
        std::fs::write(&path, bytes).unwrap();
        let preview = load(&path, 128, 1, &AtomicBool::new(false)).unwrap();
        assert_eq!((preview.width, preview.height), (128, 64));
        assert!(preview.premultiplied_rgba[0] > 200 && preview.premultiplied_rgba[2] < 50);
    }
}
