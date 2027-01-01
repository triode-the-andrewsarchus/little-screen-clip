//! Header-only probes and a persistent cache, independent of thumbnail decoding.
mod capture;
mod location;
pub use capture::Capture;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

use crate::file_source::FileSource;
use serde::{Deserialize, Serialize};
use std::{
    hash::{Hash, Hasher},
    io::{BufRead, BufReader, Seek},
    path::{Path, PathBuf},
    time::Duration,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
/// Photo header data, independent from thumbnails and layout.
pub struct Metadata {
    pub width: u32,
    pub height: u32,
    pub orientation: u8,
    /// Signed latitude and longitude in degrees, when both are available.
    pub location: Option<[f64; 2]>,
}
impl Metadata {
    /// Returns the displayed aspect after observed orientation.
    pub fn aspect(self) -> f32 {
        let ratio = self.width as f32 / self.height.max(1) as f32;
        if ratio <= 0.0 {
            return 1.0;
        }
        if (5..=8).contains(&self.orientation) {
            ratio.recip()
        } else {
            ratio
        }
    }
}

// The envelope invalidates old cache entries in place. They could contain a
// plausible orientation produced by narrowing an out-of-range source tag.
#[derive(Serialize, Deserialize)]
struct CachedMetadata {
    metadata: Metadata,
    #[serde(default)]
    raw_previews: Option<[bool; 3]>,
    #[serde(default, skip_serializing_if = "Capture::is_empty")]
    capture: Capture,
}

fn read_cache(path: &Path) -> Option<CachedMetadata> {
    let bytes = std::fs::read(path).ok()?;
    let cached: CachedMetadata = serde_json::from_slice(&bytes).ok()?;
    let value = cached.metadata;
    (value.width > 0 && value.height > 0 && (1..=8).contains(&value.orientation)).then_some(cached)
}

pub(super) fn raw_preview_tags(path: &Path) -> Option<[bool; 3]> {
    let revision = crate::file_inventory::current_revision(path).ok()?;
    read_cache(&cache_path(path, revision)?)?.raw_previews
}

pub(super) fn cached_header(path: &Path, revision: u64) -> Option<Metadata> {
    Some(read_cache(&cache_path(path, revision)?)?.metadata)
}

/// Probes a photo whose directory-enumeration revision is not available.
///
/// # Errors
/// Returns metadata failures or the same errors as [`probe`].
pub fn probe_current(path: &Path) -> Result<Metadata, String> {
    probe(path, crate::file_inventory::current_revision(path)?)
}

/// Probes ordinary source headers on a worker using the existing revision cache.
///
/// # Errors
/// Returns source/revision changes, guarded reads or unavailable header failures.
pub fn probe(path: &Path, revision: u64) -> Result<Metadata, String> {
    probe_cancellable(path, revision, &std::sync::atomic::AtomicBool::new(false))
}

/// Probes ordinary photo headers using the shared revision cache and cancellation.
///
/// Raster headers use guarded native readers; RAW metadata uses a bounded,
/// cancellable command without developing sensor pixels.
///
/// # Errors
/// Returns cancellation, source/revision changes, or unavailable header failures.
pub fn probe_cancellable(
    path: &Path,
    revision: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Metadata, String> {
    probe_with_capture(path, revision, cancel).map(|(metadata, _)| metadata)
}

/// Return the primary RAW capture tags from the same request that probes the
/// dimensions. For other images use [`Capture::embedded`] on a bounded prefix.
///
/// # Errors
/// Returns the same source and cancellation failures as [`probe_cancellable`].
pub fn probe_with_capture(
    path: &Path,
    revision: u64,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(Metadata, Capture), String> {
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Photo metadata cancelled".into());
    }
    let source = FileSource::capture(path)?;
    crate::file_inventory::check_revision(path, revision)?;
    let cache = cache_path(path, revision);
    if let Some(cached) = cache.as_deref().and_then(read_cache) {
        source.check()?;
        return Ok((cached.metadata, cached.capture));
    }
    let value = if crate::raw_image::is_raw_image_path(path) {
        let record = exiftool_metadata(path, cancel);
        raw_metadata(path, cancel, record.as_ref().ok())?
    } else {
        CachedMetadata {
            metadata: raster_metadata(path)?,
            raw_previews: None,
            capture: Capture::default(),
        }
    };
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Photo metadata cancelled".into());
    }
    source.check()?;
    if FileSource::capture(path)? != source {
        return Err("Photo changed while probing".into());
    }
    if let Some(cache) = cache {
        save_cache(&cache, &value);
    }
    Ok((value.metadata, value.capture))
}

fn raster_metadata(path: &Path) -> Result<Metadata, String> {
    let file = crate::file_source::open_regular_file(path, true).map_err(|e| e.to_string())?;
    let mime = crate::item::guess_image_mime(path);
    if matches!(mime.as_str(), "image/heic" | "image/heif" | "image/avif") {
        let context = super::read_context(file).ok_or("HEIF metadata unavailable")?;
        let primary = context.primary_image_handle().map_err(|e| e.to_string())?;
        return Ok(Metadata {
            width: primary.width(),
            height: primary.height(),
            orientation: 1,
            location: location::heif(&primary),
        });
    }
    let mut reader = BufReader::new(file);
    let dimensions = imagesize::reader_size(&mut reader).map_err(|e| e.to_string());
    reader.rewind().map_err(|e| e.to_string())?;
    let (orientation, location) = read_exif(&mut reader, &mime);
    let dimensions = dimensions.or_else(|_| {
        // SVG and hinted formats unsupported by imagesize still use core's
        // bounded header reader, never its raster decoding path.
        let bytes = crate::file_source::read_file_bytes(path, 256 * 1024, false, true)
            .map_err(|e| e.to_string())?;
        crate::item::read_image_dimensions_with_mime(
            &bytes,
            Some(&crate::item::guess_image_mime(path)),
        )
        .map(|(width, height)| imagesize::ImageSize {
            width: width as usize,
            height: height as usize,
        })
        .ok_or_else(|| "Photo dimensions unavailable".to_string())
    })?;
    Ok(Metadata {
        width: dimensions.width as u32,
        height: dimensions.height as u32,
        orientation,
        location,
    })
}

fn exif_orientation(value: Option<u64>) -> u8 {
    value.filter(|value| (1..=8).contains(value)).unwrap_or(1) as u8
}

fn read_exif(reader: &mut BufReader<std::fs::File>, mime: &str) -> (u8, Option<[f64; 2]>) {
    use image::ImageDecoder;
    if reader
        .fill_buf()
        .is_ok_and(|bytes| bytes.starts_with(&[0xff, 0xd8]))
    {
        // JPEG EXIF stops at SOS. The magic check excludes TIFF, which this
        // container reader would otherwise read to EOF.
        let exif = exif::Reader::new().read_from_container(reader).ok();
        let orientation = exif
            .as_ref()
            .and_then(|exif| exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY))
            .and_then(|field| field.value.get_uint(0))
            .map(u64::from);
        return (
            exif_orientation(orientation),
            exif.as_ref().and_then(location::exif),
        );
    }
    if mime == "image/tiff"
        && let Ok(mut decoder) = tiff::decoder::Decoder::new(&mut *reader)
    {
        let orientation = decoder
            .find_tag_unsigned::<u8>(tiff::tags::Tag::Orientation)
            .ok()
            .flatten()
            .filter(|value| (1..=8).contains(value))
            .unwrap_or(1);
        return (orientation, location::tiff(&mut decoder));
    }
    if !matches!(mime, "image/png" | "image/webp" | "image/tiff") {
        return (1, None);
    }
    if reader.rewind().is_err() {
        return (1, None);
    }
    let mut reader = image::ImageReader::new(reader);
    reader.limits(crate::item::raster_preview_limits());
    let Ok(mut decoder) = reader
        .with_guessed_format()
        .and_then(|reader| reader.into_decoder().map_err(std::io::Error::other))
    else {
        return (1, None);
    };
    let location = decoder
        .exif_metadata()
        .ok()
        .flatten()
        .and_then(location::exif_bytes);
    let orientation = decoder.orientation().map_or(1, |value| value.to_exif());
    (orientation, location)
}

/// Ungrouped arguments preserve ExifTool's primary-tag selection when multiple
/// groups report different dimensions. Binary tags here return presence only.
pub const RAW_HEADER_ARGUMENTS: &[&str] = &[
    "-j",
    "-n",
    "-ImageWidth",
    "-ImageHeight",
    "-Orientation",
    "-Composite:GPSLatitude",
    "-Composite:GPSLongitude",
    "-PreviewImageWidth",
    "-PreviewImageHeight",
    "-ThumbnailImage",
    "-PreviewImage",
    "-JpgFromRaw",
    "-Make",
    "-Model",
    "-LensModel",
    "-LensID",
    "-FNumber",
    "-ISO",
    "-DateTimeOriginal",
    "-FocalLength",
    "-FocalLengthIn35mmFormat",
    "-ExposureTime",
    "-ExposureCompensation",
    "-ExposureProgram",
    "-MeteringMode",
    "-Flash",
    "-WhiteBalance",
    "-ColorTemperature",
    "-SubjectDistance",
    "-Rating",
    "-Label",
    "-Artist",
    "-Copyright",
    "-City",
    "-State",
    "-Country",
    "-Composite:GPSAltitude",
    "-BitsPerSample",
    "-Software",
    "-ColorSpace",
];

/// An optional header request to append to an existing RAW metadata process.
/// Only the primary input can populate the gallery cache, never an XMP file.
pub struct RawHeaderQuery<'a> {
    source: &'a FileSource,
    cache: PathBuf,
}

impl<'a> RawHeaderQuery<'a> {
    /// Returns a request only for an uncached, current RAW input.
    pub fn missing(source: &'a FileSource) -> Option<Self> {
        let path = source.path();
        if !crate::raw_image::is_raw_image_path(path) {
            return None;
        }
        let cache = cache_path(path, crate::file_inventory::current_revision(path).ok()?)?;
        source.check().ok()?;
        read_cache(&cache)
            .is_none()
            .then_some(Self { source, cache })
    }

    /// Accepts one primary-file record from [RAW_HEADER_ARGUMENTS]. Unavailable
    /// or stale records leave the independent header reader in charge.
    pub fn accept(self, record: &serde_json::Value, cancel: &std::sync::atomic::AtomicBool) {
        if let Ok(value) = raw_metadata(self.source.path(), cancel, Some(record))
            && !cancel.load(std::sync::atomic::Ordering::Relaxed)
            && self.source.check().is_ok()
        {
            save_cache(&self.cache, &value);
        }
    }
}

fn raw_metadata(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    record: Option<&serde_json::Value>,
) -> Result<CachedMetadata, String> {
    let raw_previews = record
        .filter(|record| record.get("Error").is_none() && record.get("Warning").is_none())
        .map(|record| crate::raw_image::PREVIEW_TAGS.map(|tag| record.get(tag).is_some()));
    let result = record
        .ok_or("RAW metadata unavailable".to_owned())
        .and_then(raw_dimensions);
    let metadata = sensor_dimensions(path, cancel, result)?;
    Ok(CachedMetadata {
        metadata,
        raw_previews,
        capture: record.map(Capture::raw).unwrap_or_default(),
    })
}

fn sensor_dimensions(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
    mut result: Result<Metadata, String>,
) -> Result<Metadata, String> {
    // A Mamiya file may have only a thumbnail in IFD0. Keep its orientation
    // and GPS tags but ask the RAW header reader for the sensor dimensions.
    if result.as_ref().is_ok_and(|m| m.width.max(m.height) > 512) {
        return result;
    }
    if let Some((width, height, orientation)) = crate::raw_image::fallback_dimensions(path, cancel)
    {
        match &mut result {
            Ok(m) => (m.width, m.height) = (width, height),
            Err(_) => {
                return Ok(Metadata {
                    width,
                    height,
                    orientation,
                    location: None,
                });
            }
        }
    }
    result
}

fn exiftool_metadata(
    path: &Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<serde_json::Value, String> {
    let output = crate::process::CommandRequest::new("exiftool")
        .preview_worker()
        .args(["-config", ""])
        .args(RAW_HEADER_ARGUMENTS)
        .arg_content_file(path)
        .map_err(|error| error.to_string())?
        .timeout(Duration::from_secs(5))
        .max_output_bytes(16 * 1024)
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() || output.stdout_truncated {
        return Err("RAW metadata unavailable".into());
    }
    let values: Vec<serde_json::Value> =
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    values
        .into_iter()
        .next()
        .ok_or("RAW metadata unavailable".into())
}

fn raw_dimensions(value: &serde_json::Value) -> Result<Metadata, String> {
    let dimension = |key, fallback| {
        value[key]
            .as_u64()
            .or_else(|| value[fallback].as_u64())
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0)
    };
    let (width, height) = (
        dimension("ImageWidth", "PreviewImageWidth"),
        dimension("ImageHeight", "PreviewImageHeight"),
    );
    if width == 0 || height == 0 {
        return Err("RAW dimensions unavailable".into());
    }
    Ok(Metadata {
        width,
        height,
        orientation: exif_orientation(value["Orientation"].as_u64()),
        location: value["GPSLatitude"]
            .as_f64()
            .zip(value["GPSLongitude"].as_f64())
            .and_then(|(lat, lon)| location::validated(lat, lon)),
    })
}

fn cache_path(path: &Path, revision: u64) -> Option<PathBuf> {
    let root = crate::config::user_cache_dir()?;
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hash);
    revision.hash(&mut hash);
    if crate::raw_image::is_raw_image_path(path) {
        "raw-sensor-capture-v3".hash(&mut hash);
    }
    if crate::item::guess_image_mime(path) == "image/svg+xml" {
        "svg-xml-dimensions-v2".hash(&mut hash);
    }
    Some(
        root.join("little-screen-clip/gallery-metadata-v2")
            .join(format!("{:016x}.json", hash.finish())),
    )
}
fn save_cache(path: &Path, value: &CachedMetadata) {
    let Some(parent) = path.parent() else {
        return;
    };
    let _ = std::fs::create_dir_all(parent);
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(parent)
        && serde_json::to_writer(file.as_file_mut(), value).is_ok()
    {
        let _ = file.persist(path);
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{cached_metadata, write_gps_jpeg};
    use super::*;
    use image::{ImageEncoder, codecs::jpeg::JpegEncoder};

    #[test]
    fn raw_batch_preserves_orientation_and_only_skips_known_missing_tags() {
        use std::sync::atomic::AtomicBool;
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("primary.nef");
        std::fs::write(&path, b"test camera").unwrap();
        let source = FileSource::capture(&path).unwrap();
        let record = serde_json::json!({
            "ImageWidth": 11664, "ImageHeight": 8748, "Orientation": 6,
            "GPSLatitude": 18.5, "GPSLongitude": -65.3, "PreviewImage": "(Binary data)"
        });
        let active = AtomicBool::new(false);
        RawHeaderQuery::missing(&source)
            .unwrap()
            .accept(&record, &AtomicBool::new(true));
        assert!(raw_preview_tags(&path).is_none());
        RawHeaderQuery::missing(&source)
            .unwrap()
            .accept(&record, &active);
        assert!(RawHeaderQuery::missing(&source).is_none());
        let header = probe_current(&path).unwrap();
        assert_eq!(
            (header.width, header.height, header.orientation),
            (11664, 8748, 6)
        );
        assert_eq!(header.location, Some([18.5, -65.3]));
        assert_eq!(raw_preview_tags(&path), Some([false, true, false]));
        std::fs::write(&path, b"replaced").unwrap();
        assert!(raw_preview_tags(&path).is_none());
        assert!(RawHeaderQuery::missing(&source).is_none());
        let fresh = FileSource::capture(&path).unwrap();
        let mut warning = record;
        warning["Warning"] = "Incomplete tags".into();
        RawHeaderQuery::missing(&fresh)
            .unwrap()
            .accept(&warning, &active);
        assert!(raw_preview_tags(&path).is_none());
    }

    #[test]
    fn jpeg_orientation_is_validated_before_narrowing_to_one_byte() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("orientation.jpg");
        for (tag, expected) in [(0_u16, 1), (6, 6), (9, 1), (262, 1)] {
            let mut exif = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
            exif.extend_from_slice(&tag.to_le_bytes());
            exif.extend_from_slice(&[0; 6]);
            let mut encoder = JpegEncoder::new(std::fs::File::create(&path).unwrap());
            encoder.set_exif_metadata(exif).unwrap();
            encoder
                .write_image(&[128; 8 * 4 * 3], 8, 4, image::ExtendedColorType::Rgb8)
                .unwrap();
            assert_eq!(raster_metadata(&path).unwrap().orientation, expected);
        }
        assert_eq!(exif_orientation(Some(u64::MAX)), 1);
        assert_eq!(exif_orientation(Some(8)), 8);
    }

    #[test]
    fn jpeg_headers_publish_signed_gps_and_require_both_references() {
        let directory = tempfile::tempdir().unwrap();
        for (name, reference, expected) in [
            ("mapped.jpg", *b"W\0\0\0", Some([-33.5, -70.5])),
            ("invalid.jpg", *b"?\0\0\0", None),
        ] {
            let path = directory.path().join(name);
            write_gps_jpeg(&path, *b"S\0\0\0", reference).unwrap();
            assert_eq!(probe_current(&path).unwrap().location, expected);
            assert_eq!(probe_current(&path).unwrap().location, expected);
        }
    }
    #[test]
    fn cancelled_photo_headers_do_not_return_cached_results() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("header.png");
        image::RgbImage::new(48, 32).save(&path).unwrap();
        let revision = crate::file_inventory::current_revision(&path).unwrap();
        assert_eq!(probe(&path, revision).unwrap().width, 48);
        assert_eq!(
            cached_metadata(&path, revision)
                .expect("Fixture requires a writable metadata cache")
                .width,
            48
        );
        assert!(
            probe_cancellable(&path, revision, &std::sync::atomic::AtomicBool::new(true))
                .unwrap_err()
                .contains("cancelled")
        );
    }
}
