//! Stage a camera strip while the full metadata query is still outstanding.
use super::{source_lock, thumbnail_image};
use crate::{
    ImageThumbnail,
    file_inventory::check_revision,
    file_source::{FileSource, ReadCheck},
    gallery_image::{hash::THUMBNAIL_EDGE as EDGE, metadata, thumbnail_cache},
    raw_image,
};
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// A bounded, source-checked Files strip. No source locks or sensor bytes
/// are carried between worker jobs. The full camera header remains authoritative.
pub struct RawStrip {
    file: File,
    source: FileSource,
    path: std::path::PathBuf,
    revision: u64,
    preview: Prepared,
}

enum Prepared {
    Sensor,
    Developed(ImageThumbnail),
    Known(metadata::Metadata, Option<ImageThumbnail>),
    Pending(Early),
}

impl RawStrip {
    /// Try the gallery cache or extract a camera picture without running the
    /// full metadata query. Always call on a worker.
    ///
    /// # Errors
    /// Reports stale, invalid or cancelled sources.
    pub fn prepare(path: &Path, revision: u64, cancel: &AtomicBool) -> Result<Self, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if !raw_image::is_raw_image_path(path) {
            return Err("Expected a camera RAW file".into());
        }
        let check = ReadCheck::default();
        let (mut file, source) = check.open(path, None, cancel)?;
        check_revision(path, revision)?;
        let preview = if let Some(image) = cached_sensor(&source) {
            Prepared::Developed(image)
        } else if raw_image::prefer_dcs_sensor(path, &file) {
            Prepared::Sensor
        } else if let Some(header) = metadata::cached_header(path, revision) {
            let image = super::load_checked(
                path,
                EDGE,
                header.orientation,
                Some(&source),
                &check,
                cancel,
            );
            Prepared::Known(header, image)
        } else {
            let lock = source_lock(path).ok_or("RAW preview unavailable")?;
            let _guard = lock.lock().map_err(|_| "RAW preview interrupted")?;
            source.check_file(&file)?;
            Prepared::Pending(Early::read(&mut file, source.observed_size(), cancel))
        };
        let strip = Self {
            file,
            source,
            path: path.to_owned(),
            revision,
            preview,
        };
        strip.validate(cancel)?;
        Ok(strip)
    }

    fn validate(&self, cancel: &AtomicBool) -> Result<(), String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        self.source.check_file(&self.file)?;
        check_revision(&self.path, self.revision)
    }

    /// Transient pixels. Resolution and provisional orientation may change
    /// when the complete camera directory and metadata arrive.
    pub fn image(&self) -> Option<&ImageThumbnail> {
        match &self.preview {
            Prepared::Sensor => None,
            Prepared::Developed(image) => Some(image),
            Prepared::Known(_, image) => image.as_ref(),
            Prepared::Pending(early) => early.image(),
        }
    }

    fn header(&self, cancel: &AtomicBool) -> Result<metadata::Metadata, String> {
        self.validate(cancel)?;
        if let Prepared::Known(header, _) = &self.preview {
            return Ok(*header);
        }
        let header = metadata::probe_cancellable(&self.path, self.revision, cancel)?;
        self.validate(cancel)?;
        Ok(header)
    }

    /// Complete the Files strip after the camera header query. Call on a
    /// low-priority worker when [Self::image] is absent. Missing or uncalibrated
    /// camera pictures can require sensor development.
    ///
    /// # Errors
    /// Reports a changed source, cancellation or an unavailable header or image.
    pub fn finish(
        mut self,
        cancel: &AtomicBool,
    ) -> Result<(metadata::Metadata, ImageThumbnail), String> {
        let header = self.header(cancel)?;
        let may_develop = self.image().is_none();
        let early = match self.preview {
            Prepared::Known(_, Some(image)) | Prepared::Developed(image) => {
                return Ok((header, image));
            }
            Prepared::Sensor | Prepared::Known(_, None) => None,
            Prepared::Pending(early) => Some(early),
        };
        let lock = source_lock(&self.path).ok_or("RAW preview unavailable")?;
        let _guard = lock.lock().map_err(|_| "RAW preview interrupted")?;
        self.source.check_file(&self.file)?;
        let embedded = early
            .and_then(|early| early.finish(&mut self.file, &self.path, header.orientation, cancel));
        let (image, cache) = if let Some(image) = embedded {
            (
                image,
                thumbnail_cache::path(&self.source, EDGE, header.orientation),
            )
        } else if may_develop {
            develop(&self.path, &mut self.file, &self.source, cancel)
                .ok_or("Image preview unavailable")?
        } else {
            return Err("Image preview unavailable".into());
        };
        self.source.check_file(&self.file)?;
        check_revision(&self.path, self.revision)?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if let Some(cache) = cache {
            thumbnail_cache::save(&cache, &image);
        }
        Ok((header, image))
    }
}

fn develop(
    path: &Path,
    file: &mut File,
    source: &FileSource,
    cancel: &AtomicBool,
) -> Option<(ImageThumbnail, Option<std::path::PathBuf>)> {
    // A previous hover or listing may have populated this revision while we
    // waited for the per-source lock. Never send its pixels to the gallery.
    if let Some(image) = cached_sensor(source) {
        return Some((image, None));
    }
    let decoded = raw_image::develop_strip(path, file, cancel)?;
    let image = thumbnail_image(decoded, EDGE, cancel)?;
    Some((image, thumbnail_cache::developed(source, EDGE)))
}

fn cached_sensor(source: &FileSource) -> Option<ImageThumbnail> {
    let image = thumbnail_cache::load(&thumbnail_cache::developed(source, EDGE)?)?;
    (image.width <= EDGE && image.height <= EDGE).then_some(image)
}

enum Early {
    Prefix(ImageThumbnail),
    Native(ImageThumbnail),
    // A failed LibRaw attempt must not be repeated on the final pass.
    LibRaw(u8, Option<ImageThumbnail>),
}

impl Early {
    fn read(file: &mut File, size: u64, cancel: &AtomicBool) -> Self {
        if let Some(image) = raw_image::prefix_preview(file, size, EDGE, cancel)
            .and_then(|image| thumbnail_image(image, EDGE, cancel))
        {
            return Self::Prefix(image);
        }
        if let Some(image) = raw_image::native_preview(file, EDGE, cancel)
            .and_then(|image| thumbnail_image(image, EDGE, cancel))
        {
            return Self::Native(image);
        }
        // Match the gallery default for cameras with no orientation tag.
        // If the full query disagrees, finish re-decodes before caching.
        let orientation = orientation_hint(file).unwrap_or(1);
        let image = raw_image::libraw_preview(file, orientation, cancel)
            .and_then(|image| thumbnail_image(image, EDGE, cancel));
        Self::LibRaw(orientation, image)
    }

    fn image(&self) -> Option<&ImageThumbnail> {
        match self {
            Self::Prefix(image) | Self::Native(image) => Some(image),
            Self::LibRaw(_, image) => image.as_ref(),
        }
    }

    fn finish(
        self,
        file: &mut File,
        path: &Path,
        orientation: u8,
        cancel: &AtomicBool,
    ) -> Option<ImageThumbnail> {
        let libraw = match self {
            Self::Prefix(_) => {
                return super::decode_source(file, path, EDGE, orientation, cancel);
            }
            Self::Native(image) => return Some(image),
            Self::LibRaw(hint, Some(image)) if hint == orientation => return Some(image),
            Self::LibRaw(_, None) => None,
            Self::LibRaw(_, Some(_)) => raw_image::libraw_preview(file, orientation, cancel),
        };
        let decoded = libraw.or_else(|| {
            raw_image::exiftool_raster(
                file,
                EDGE,
                orientation,
                true,
                metadata::raw_preview_tags(path),
                cancel,
            )
        })?;
        thumbnail_image(decoded, EDGE, cancel)
    }
}

// Only consult an explicit, valid primary TIFF orientation in a short prefix.
// Never let the EXIF container reader buffer the entire RAW or cache this hint.
fn orientation_hint(file: &File) -> Option<u8> {
    let mut prefix = vec![0; 64 * 1024];
    let len = file.read_at(&mut prefix, 0).ok()?;
    prefix.truncate(len);
    let exif = exif::Reader::new()
        .continue_on_error(true)
        .read_raw(prefix)
        .or_else(|error| error.distill_partial_result(|_| {}))
        .ok()?;
    let value = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)?
        .value
        .get_uint(0)?;
    (1..=8).contains(&value).then_some(value as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_inventory::current_revision;
    use std::fs;

    const ORIENTED: &[u8] = include_bytes!("../../../tests/fixtures/raw/oriented-preview.dng");

    #[test]
    fn prefix_picture_is_replaced_before_cache_publication() {
        // Move the 12 × 6 blue preview beyond the first read, leaving the
        // 8 × 4 red one in place. Both have an explicit 90° orientation.
        let mut bytes = ORIENTED.to_vec();
        let offset = 3 * 1024 * 1024u32;
        assert_eq!(&bytes[312..316], &1844u32.to_le_bytes());
        bytes[312..316].copy_from_slice(&offset.to_le_bytes());
        bytes.resize(offset as usize, 0);
        bytes.extend_from_slice(&ORIENTED[1844..2060]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("staged.dng");
        fs::write(&path, bytes).unwrap();
        let cancel = AtomicBool::new(false);
        let strip = RawStrip::prepare(&path, current_revision(&path).unwrap(), &cancel).unwrap();
        let first = strip.image().unwrap();
        assert_eq!((first.width, first.height), (4, 8));
        assert_eq!(&first.premultiplied_rgba[..3], &[220, 30, 10]);
        let cache = thumbnail_cache::path(&strip.source, EDGE, 6).unwrap();
        assert!(!cache.exists());
        metadata::RawHeaderQuery::missing(&strip.source)
            .unwrap()
            .accept(
                &serde_json::json!({"ImageWidth": 2400, "ImageHeight": 1600, "Orientation": 6}),
                &cancel,
            );
        let (_, result) = strip.finish(&cancel).unwrap();
        assert_eq!((result.width, result.height), (6, 12));
        assert_eq!(&result.premultiplied_rgba[..3], &[20, 40, 200]);
        assert_eq!(
            thumbnail_cache::load(&cache).unwrap().premultiplied_rgba,
            result.premultiplied_rgba
        );
    }

    #[test]
    fn early_pixels_match_the_final_and_cached_oriented_thumbnail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image.dng");
        fs::write(&path, ORIENTED).unwrap();
        let rev = current_revision(&path).unwrap();
        let source = FileSource::capture(&path).unwrap();
        let cancel = AtomicBool::new(false);
        for cold in [true, false] {
            let strip = RawStrip::prepare(&path, rev, &cancel).unwrap();
            let query = metadata::RawHeaderQuery::missing(&source);
            assert_eq!(query.is_some(), cold);
            let progress = strip.image().cloned();
            if let Some(query) = query {
                query.accept(
                    &serde_json::json!({
                        "ImageWidth": 2400, "ImageHeight": 1600, "Orientation": 6
                    }),
                    &cancel,
                );
            }
            let (header, result) = strip.finish(&cancel).unwrap();
            assert_eq!(header.orientation, 6);
            assert!(result.width < result.height);
            assert_eq!(
                progress.unwrap().premultiplied_rgba,
                result.premultiplied_rgba
            );
        }
    }

    #[test]
    fn missing_preview_develops_once_then_reuses_the_oriented_sensor_strip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sensor.dng");
        // End the IFD chain after the primary sensor and remove both previews.
        let mut bytes = ORIENTED[..1844].to_vec();
        assert_eq!(&bytes[226..230], &230u32.to_le_bytes());
        bytes[226..230].fill(0);
        fs::write(&path, bytes).unwrap();
        let rev = current_revision(&path).unwrap();
        let cancel = false.into();
        let strip = RawStrip::prepare(&path, rev, &cancel).unwrap();
        assert!(strip.image().is_none());
        let sensor = thumbnail_cache::developed(&strip.source, EDGE).unwrap();
        metadata::RawHeaderQuery::missing(&strip.source)
            .unwrap()
            .accept(
                &serde_json::json!({"ImageWidth": 32, "ImageHeight": 20, "Orientation": 6}),
                &cancel,
            );
        let (_, developed) = strip.finish(&cancel).unwrap();
        assert!(developed.height > developed.width);
        assert!(sensor.is_file());
        let warm = RawStrip::prepare(&path, rev, &cancel).unwrap();
        assert!(matches!(warm.preview, Prepared::Developed(_)));
        assert_eq!(
            warm.image().unwrap().premultiplied_rgba,
            developed.premultiplied_rgba
        );
        assert_eq!(
            warm.finish(&cancel).unwrap().1.premultiplied_rgba,
            developed.premultiplied_rgba
        );
    }

    #[test]
    fn sensor_cache_is_strip_only_and_stale_results_are_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cached.dng");
        fs::write(&path, ORIENTED).unwrap();
        let source = FileSource::capture(&path).unwrap();
        let revision = current_revision(&path).unwrap();
        let cancel = false.into();
        let sensor = thumbnail_cache::developed(&source, EDGE).unwrap();
        let gallery = thumbnail_cache::path(&source, EDGE, 6).unwrap();
        let image = ImageThumbnail::from_rgba(image::RgbaImage::from_pixel(
            4,
            4,
            image::Rgba([3, 5, 7, 255]),
        ));
        thumbnail_cache::save(&sensor, &image);
        let strip = RawStrip::prepare(&path, revision, &cancel).unwrap();
        assert_eq!(
            strip.image().unwrap().premultiplied_rgba,
            image.premultiplied_rgba
        );
        assert!(!gallery.exists());
        let ordinary = super::super::load(&path, EDGE, 6, &cancel).unwrap();
        assert_eq!((ordinary.width, ordinary.height), (6, 12));
        fs::write(&path, b"new contents").unwrap();
        assert!(strip.finish(&cancel).is_err());
        assert!(RawStrip::prepare(&path, revision, &cancel).is_err());
    }

    #[test]
    fn invalidation_between_stages_prevents_cache_publication() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("raw.dng");
        fs::write(&path, ORIENTED).unwrap();
        let source = FileSource::capture(&path).unwrap();
        let cache = thumbnail_cache::path(&source, EDGE, 6).unwrap();
        let rev = current_revision(&path).unwrap();
        let cancel = AtomicBool::new(false);
        let strip = RawStrip::prepare(&path, rev, &cancel).unwrap();
        assert!(strip.image().is_some());
        cancel.store(true, Ordering::Relaxed);
        assert!(strip.finish(&cancel).is_err());
        assert!(RawStrip::prepare(&path, rev, &cancel).is_err());
        cancel.store(false, Ordering::Relaxed);
        let strip = RawStrip::prepare(&path, rev, &cancel).unwrap();
        fs::write(&path, b"replaced").unwrap();
        assert!(strip.finish(&cancel).is_err());
        assert!(RawStrip::prepare(&path, rev, &cancel).is_err());
        assert!(!cache.exists());
    }
}
