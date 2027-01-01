//! Camera RAW detection, embedded previews, and explicit sensor development.

mod external;
pub use external::develop_file;
pub(crate) use external::{develop_strip, embedded as libraw_preview};
mod optical_metadata;
pub use optical_metadata::focal_length_35mm;
mod radiometry;
pub use radiometry::{BracketFrame, BracketInfo, bracket_frame, bracket_info};

use crate::process::CommandRequest;
use flashraw::{
    CorruptionPolicy, DecodeOptions, FlashRaw, Limits, OutputFormat, PreviewEncoding, PreviewInfo,
};
use image::{DynamicImage, ImageDecoder, ImageFormat, RgbImage, RgbaImage, metadata::Orientation};
use std::{
    fs::File,
    io::Cursor,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Encoded input limit for developing a RAW file in Picture Studio.
pub const DEVELOP_MAX_BYTES: usize = 128 * 1024 * 1024;
const PREVIEW_SOURCE_MAX_BYTES: usize = 64 * 1024 * 1024;
const EMBEDDED_MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_DIMENSION: u32 = 16_384;
const MAX_DEVELOP_SAMPLES: u64 = 256 * 1024 * 1024;

/// A cheap suffix hint only. For shared .cap names, content workers must
/// confirm a Phase One header before choosing a camera over another reader.
pub fn is_raw_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "raw"
            | "cr2"
            | "cr3"
            | "crw"
            | "nef"
            | "nrw"
            | "arw"
            | "srf"
            | "sr2"
            | "dng"
            | "raf"
            | "orf"
            | "rw2"
            | "pef"
            | "srw"
            | "iiq"
            | "mos"
            | "3fr"
            | "fff"
            | "mrw"
            | "x3f"
            | "kdc"
            | "dcr"
            | "dcs"
            | "erf"
            | "mef"
            | "mdc"
            | "ari"
            | "bay"
            | "cap"
            | "drf"
            | "k25"
            | "gpr"
            | "rwl"
    )
}

/// Phase One camera captures share a suffix with packet traces. Only their
/// endian-specific RAW header is positive evidence for a camera file.
pub fn phase_one_capture(path: &Path, cancelled: &AtomicBool) -> bool {
    use std::io::Read;
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("cap"))
    {
        return false;
    }
    let Ok((mut file, source)) =
        crate::file_source::ReadCheck::default().open(path, None, cancelled)
    else {
        return false;
    };
    let mut signature = [0; 8];
    file.read_exact(&mut signature).is_ok()
        && matches!(&signature, b"MMMMRawT" | b"IIIITwaR")
        && source.check_file(&file).is_ok()
}

pub(crate) fn fallback_dimensions(path: &Path, cancel: &AtomicBool) -> Option<(u32, u32, u8)> {
    let (mut file, source) = crate::file_source::ReadCheck::default()
        .open(path, None, cancel)
        .ok()?;
    if let Some((w, h)) = external::dimensions(&file, cancel) {
        return Some((w, h, 1));
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let (bytes, _) =
        crate::file_source::read_held_snapshot(&mut file, PREVIEW_SOURCE_MAX_BYTES).ok()?;
    let raw = FlashRaw::open_with(&bytes, raw_limits()).ok()?;
    let info = raw.frame_info();
    source.check_file(&file).ok()?;
    Some((
        info.width,
        info.height,
        raw.metadata().orientation.exif() as u8,
    ))
}

/// Recognizes camera RAW signatures that distinguish RAW from ordinary raster images.
pub fn is_raw_image_bytes(bytes: &[u8]) -> bool {
    let Some(format) = flashraw::supports(bytes) else {
        return false;
    };
    // FlashRAW can identify TIFF-based formats from the camera make alone.
    // Rendered TIFFs carry the same make, so those formats need an extension hint.
    !matches!(image::guess_format(bytes), Ok(ImageFormat::Tiff))
        || matches!(
            format,
            flashraw::RawFormat::Dng | flashraw::RawFormat::Cr2 | flashraw::RawFormat::Mos
        )
}

/// An oriented, developed sRGB frame and its source camera details.
pub struct DevelopedImage {
    /// Cropped, EXIF-oriented pixels in sRGB.
    pub pixels: RgbaImage,
    /// Camera and capture details parsed from the same input.
    pub metadata: flashraw::RawMetadata,
    /// The caller requested a half-size development or the sensor exceeded the full-size budget.
    pub half_size: bool,
}

/// Develops sensor pixels from a bounded snapshot of a camera RAW file.
///
/// # Errors
/// Returns an error for unsupported, oversized, or corrupt input.
pub fn develop(bytes: &[u8]) -> Result<DevelopedImage, String> {
    develop_rgba(bytes, false)
}

fn develop_rgba(bytes: &[u8], half_size: bool) -> Result<DevelopedImage, String> {
    let mut options = decode_options(OutputFormat::Rgba8);
    if half_size {
        options.demosaic = flashraw::Demosaic::HalfSize;
    }
    let frame = decode_sensor(bytes, options)?;
    let flashraw::RawPixelData::U8(pixels) = frame.data else {
        return Err("RAW decoder did not return an 8-bit RGBA frame".into());
    };
    let pixels = RgbaImage::from_raw(frame.width, frame.height, pixels)
        .ok_or("RAW decoder returned an invalid RGBA buffer")?;
    Ok(DevelopedImage {
        half_size,
        pixels,
        metadata: frame.metadata,
    })
}

/// Develops an explicitly selected RAW exposure to oriented, unclipped linear
/// sRGB. This applies demosaicing, white balance and a color transform. The
/// returned samples are not unprocessed sensor counts.
///
/// # Errors
/// Returns an error for unsupported, corrupt or oversized sensor data.
/// Embedded display previews are never substituted.
pub fn develop_linear(bytes: &[u8]) -> Result<image::Rgb32FImage, String> {
    let frame = decode_sensor(bytes, decode_options(OutputFormat::LinearRgbF32))?;
    let flashraw::RawPixelData::F32(samples) = frame.data else {
        return Err("RAW decoder did not return a linear RGB frame".into());
    };
    let pixels = image::Rgb32FImage::from_raw(frame.width, frame.height, samples)
        .ok_or("RAW decoder returned an invalid linear buffer")?;
    let mut image = DynamicImage::ImageRgb32F(pixels);
    if let Some(orientation) = Orientation::from_exif(frame.orientation.exif() as u8) {
        image.apply_orientation(orientation);
    }
    Ok(image.into_rgb32f())
}

// Early DCS cameras omit per-shot multipliers. Unity gains leave the Bayer
// channels badly unbalanced, even after the conversion to sRGB.
fn needs_dcs_daylight(raw: &FlashRaw<'_>) -> bool {
    raw.format() == flashraw::RawFormat::Dcs
        && raw.frame_info().white_balance.is_none()
        && raw.frame_info().cfa.is_some()
}

/// LibRaw can return unbalanced sensor planes as a PPM thumbnail for old
/// Kodak cameras. Only bypass those when there is no rendered picture.
pub(crate) fn prefer_dcs_sensor(path: &Path, file: &File) -> bool {
    use std::os::unix::fs::FileExt;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dcs"))
    {
        return false;
    }
    let mut prefix = vec![0; 64 * 1024];
    let Ok(len) = file.read_at(&mut prefix, 0) else {
        return false;
    };
    FlashRaw::open_with(&prefix[..len], raw_limits())
        .is_ok_and(|raw| needs_dcs_daylight(&raw) && raw.previews().is_empty())
}

fn decode_sensor(bytes: &[u8], mut options: DecodeOptions) -> Result<flashraw::RawFrame, String> {
    let raw = open_sensor(bytes)?;
    if needs_dcs_daylight(&raw) {
        options.white_balance = flashraw::WhiteBalanceMode::Daylight;
    }
    raw.decode(options)
        .map_err(|error| format!("Failed to develop RAW image: {error}"))
}

fn open_sensor(bytes: &[u8]) -> Result<FlashRaw<'_>, String> {
    if bytes.len() > DEVELOP_MAX_BYTES {
        return Err("RAW file exceeds the 128 MiB opening limit".into());
    }
    let limits = raw_limits();
    let raw = FlashRaw::open_with(bytes, limits)
        .map_err(|error| format!("Failed to parse RAW image: {error}"))?;
    let sensor = raw.frame_info();
    limits
        .check_dims(sensor.width, sensor.height, 4)
        .map_err(|error| format!("RAW image exceeds the development limit: {error}"))?;
    Ok(raw)
}

fn decode_options(output: OutputFormat) -> DecodeOptions {
    DecodeOptions {
        output,
        limits: raw_limits(),
        crop: true,
        preview_fallback: false,
        corruption_policy: CorruptionPolicy::Strict,
        threads: Some(2),
        ..Default::default()
    }
}

enum EmbeddedPixels {
    Jpeg(Vec<u8>),
    Rgb(RgbImage),
}

struct EmbeddedPreview {
    pub pixels: EmbeddedPixels,
    pub orientation: u8,
}

fn embedded_preview<T>(
    path: &Path,
    edge: u32,
    cancelled: &AtomicBool,
    accept: impl FnMut(EmbeddedPreview) -> Option<T>,
) -> Option<T> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let bytes = crate::file_source::read_file_snapshot(path, PREVIEW_SOURCE_MAX_BYTES).ok()?;
    select_embedded_preview(&bytes, edge, cancelled, accept)
}

fn select_embedded_preview<T>(
    bytes: &[u8],
    edge: u32,
    cancelled: &AtomicBool,
    mut accept: impl FnMut(EmbeddedPreview) -> Option<T>,
) -> Option<T> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let raw = FlashRaw::open_with(bytes, raw_limits()).ok()?;
    let mut candidates: Vec<_> = raw
        .previews()
        .iter()
        .filter_map(|preview| preview_candidate(&raw, preview))
        .collect();
    candidates.sort_by_key(|(_, _, size)| {
        if *size >= edge {
            (false, *size)
        } else {
            (true, u32::MAX - *size)
        }
    });
    for (preview, data, _) in candidates {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        if let Some(result) = materialize_preview(preview, data).and_then(&mut accept) {
            return (!cancelled.load(Ordering::Relaxed)).then_some(result);
        }
    }
    None
}

fn materialize_preview(preview: &PreviewInfo, data: &[u8]) -> Option<EmbeddedPreview> {
    let pixels = match preview.encoding {
        PreviewEncoding::Jpeg => EmbeddedPixels::Jpeg(data.to_vec()),
        PreviewEncoding::Rgb8 => EmbeddedPixels::Rgb(RgbImage::from_raw(
            preview.width,
            preview.height,
            data.to_vec(),
        )?),
        _ => return None,
    };
    Some(EmbeddedPreview {
        pixels,
        orientation: preview.orientation.exif() as u8,
    })
}

fn raw_limits() -> Limits {
    Limits::default()
        .with_max_dimension(MAX_DIMENSION)
        .with_max_samples(MAX_DEVELOP_SAMPLES)
}

fn preview_candidate<'a>(
    raw: &'a FlashRaw<'_>,
    preview: &'a PreviewInfo,
) -> Option<(&'a PreviewInfo, &'a [u8], u32)> {
    if preview.length > EMBEDDED_MAX_BYTES as u64 {
        return None;
    }
    let bytes = raw.preview_bytes(preview).ok()?;
    let (width, height) = match preview.encoding {
        PreviewEncoding::Rgb8 => {
            let samples = u64::from(preview.width)
                .checked_mul(u64::from(preview.height))?
                .checked_mul(3)?;
            if samples != bytes.len() as u64 || samples == 0 {
                return None;
            }
            (preview.width, preview.height)
        }
        PreviewEncoding::Jpeg => preview_dimensions(bytes)?,
        _ => return None,
    };
    let edge = width.max(height);
    (edge <= MAX_DIMENSION).then_some((preview, bytes, edge))
}

/// Decodes an oriented embedded RAW preview using a retained ordinary-file handle.
///
/// Seeks to the start for the bounded native read. ExifTool can supply an
/// embedded preview when native extraction is unavailable.
pub fn decode_embedded_preview(
    file: &mut File,
    edge: u32,
    fallback_orientation: u8,
    cancelled: &AtomicBool,
) -> Option<DynamicImage> {
    decode_with_preview_tags(file, edge, fallback_orientation, None, cancelled)
}

pub(crate) const PREVIEW_TAGS: [&str; 3] = ["ThumbnailImage", "PreviewImage", "JpgFromRaw"];

pub(crate) fn decode_with_preview_tags(
    file: &mut File,
    edge: u32,
    fallback_orientation: u8,
    available: Option<[bool; 3]>,
    cancelled: &AtomicBool,
) -> Option<DynamicImage> {
    native_preview(file, edge, cancelled)
        .or_else(|| libraw_preview(file, fallback_orientation, cancelled))
        .or_else(|| exiftool_raster(file, edge, fallback_orientation, true, available, cancelled))
}

/// A prefix can contain a complete small picture even when the directory also
/// points to a much larger one. A partial directory is never authoritative for
/// choosing the final picture. Use only for transient display on a checked file.
pub(crate) fn prefix_preview(
    file: &File,
    size: u64,
    edge: u32,
    cancelled: &AtomicBool,
) -> Option<DynamicImage> {
    use std::os::unix::fs::FileExt;
    if cancelled.load(Ordering::Relaxed)
        || size <= 2 * 1024 * 1024
        || size > PREVIEW_SOURCE_MAX_BYTES as u64
    {
        return None;
    }
    let mut prefix = vec![0; 256 * 1024];
    file.read_exact_at(&mut prefix, 0).ok()?;
    let preview = select_embedded_preview(&prefix, edge, cancelled, Some)?;
    // Some camera readers shorten a JPEG span to fit the available bytes.
    // Skip partial JPEGs and avoid a second costly decode of a large image.
    if let EmbeddedPixels::Jpeg(bytes) = &preview.pixels {
        let (width, height) = preview_dimensions(bytes)?;
        if !bytes.ends_with(&[0xff, 0xd9]) || width.max(height) > 768 {
            return None;
        }
    }
    oriented_preview(preview)
}

/// FlashRaw provides orientation together with its embedded picture.
pub(crate) fn native_preview(
    file: &mut File,
    edge: u32,
    cancelled: &AtomicBool,
) -> Option<DynamicImage> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    crate::file_source::read_held_snapshot(file, PREVIEW_SOURCE_MAX_BYTES)
        .ok()
        .and_then(|(bytes, _)| select_embedded_preview(&bytes, edge, cancelled, oriented_preview))
}

fn oriented_preview(preview: EmbeddedPreview) -> Option<DynamicImage> {
    match preview.pixels {
        EmbeddedPixels::Jpeg(bytes) => {
            decode_preview(&bytes, Some("image/jpeg"), Some(preview.orientation))
        }
        EmbeddedPixels::Rgb(pixels) => {
            let mut image = DynamicImage::ImageRgb8(pixels);
            if let Some(orientation) = Orientation::from_exif(preview.orientation) {
                image.apply_orientation(orientation);
            }
            Some(image)
        }
    }
}

pub(crate) fn exiftool_raster(
    file: &File,
    edge: u32,
    orientation: u8,
    allow_smaller: bool,
    available: Option<[bool; 3]>,
    cancelled: &AtomicBool,
) -> Option<DynamicImage> {
    let mut largest = None;
    for (tag, present) in PREVIEW_TAGS.into_iter().zip(available.unwrap_or([true; 3])) {
        if !present {
            continue;
        }
        let Some(bytes) = exiftool_preview(file, &format!("-{tag}"), cancelled) else {
            continue;
        };
        let Some((width, height)) = preview_dimensions(&bytes) else {
            continue;
        };
        let size = width.max(height);
        if size < edge
            && (!allow_smaller || largest.as_ref().is_some_and(|(best, _)| size <= *best))
        {
            continue;
        }
        let Some(image) = decode_preview(&bytes, Some("image/jpeg"), Some(orientation)) else {
            continue;
        };
        if size >= edge {
            return Some(image);
        }
        largest = Some((size, image));
    }
    largest.map(|(_, image)| image)
}

/// Extracts an image preview and its dimensions for clipboard image items.
///
/// # Errors
/// Returns an error when no usable preview can be produced.
pub fn extract_raw_image_preview(path: &Path) -> Result<(Vec<u8>, u32, u32), String> {
    let cancelled = AtomicBool::new(false);
    if let Some(encoded) = embedded_preview(path, u32::MAX, &cancelled, clipboard_jpeg) {
        return Ok(encoded);
    }

    let file =
        crate::file_source::open_regular_file(path, true).map_err(|error| error.to_string())?;
    for tag in ["-PreviewImage", "-JpgFromRaw", "-ThumbnailImage"] {
        if let Some(bytes) = exiftool_preview(&file, tag, &cancelled)
            && let Some(image) = decode_preview(&bytes, None, None)
        {
            return Ok((bytes, image.width(), image.height()));
        }
    }

    // The clipboard's existing converter fallback is independent of the gallery path.
    let output = CommandRequest::new("magick")
        .arg_content_file_with_suffix(path, "[0]")
        .map_err(|error| error.to_string())?
        .args(["-resize", "1600x1200>", "jpeg:-"])
        .timeout(Duration::from_secs(5))
        .max_output_bytes(EMBEDDED_MAX_BYTES)
        .run();
    if let Ok(output) = output
        && output.status.success()
        && !output.stdout_truncated
        && let Some(image) = decode_preview(&output.stdout, Some("image/jpeg"), None)
    {
        return Ok((output.stdout, image.width(), image.height()));
    }
    Err(format!(
        "Could not extract camera RAW preview from {path:?}"
    ))
}

fn clipboard_jpeg(preview: EmbeddedPreview) -> Option<(Vec<u8>, u32, u32)> {
    let mut image = match preview.pixels {
        EmbeddedPixels::Jpeg(bytes) => {
            let image = decode_preview(&bytes, Some("image/jpeg"), None)?;
            if preview.orientation == 1 {
                return Some((bytes, image.width(), image.height()));
            }
            image
        }
        EmbeddedPixels::Rgb(image) => DynamicImage::ImageRgb8(image),
    };
    if let Some(orientation) = Orientation::from_exif(preview.orientation) {
        image.apply_orientation(orientation);
    }
    let image = image.into_rgb8();
    let mut jpeg = Cursor::new(Vec::new());
    image.write_to(&mut jpeg, ImageFormat::Jpeg).ok()?;
    Some((jpeg.into_inner(), image.width(), image.height()))
}

fn decode_preview(
    bytes: &[u8],
    mime: Option<&str>,
    fallback_orientation: Option<u8>,
) -> Option<DynamicImage> {
    let mut reader = crate::item::image_reader(bytes, mime).ok()?;
    let mut limits = crate::item::raster_preview_limits();
    reader.limits(limits.clone());
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = fallback_orientation.and_then(|fallback| {
        decoder
            .orientation()
            .ok()
            .filter(|orientation| *orientation != Orientation::NoTransforms)
            .or_else(|| Orientation::from_exif(fallback))
    });
    limits.reserve(decoder.total_bytes()).ok()?;
    decoder.set_limits(limits).ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        image.apply_orientation(orientation);
    }
    Some(image)
}

fn exiftool_preview(file: &File, tag: &str, cancelled: &AtomicBool) -> Option<Vec<u8>> {
    if cancelled.load(Ordering::Relaxed) {
        return None;
    }
    let output = CommandRequest::new("exiftool")
        .preview_worker()
        .die_with_parent()
        .args(["-config", "", "-b", tag])
        .arg_owned_content_file(file.try_clone().ok()?)
        .ok()?
        .timeout(Duration::from_secs(5))
        .max_output_bytes(EMBEDDED_MAX_BYTES)
        .run_cancellable(cancelled)
        .ok()?;
    (output.status.success() && !output.stdout_truncated && !output.stdout.is_empty())
        .then_some(output.stdout)
}

fn preview_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    let size = imagesize::blob_size(bytes).ok()?;
    let width = u32::try_from(size.width).ok()?;
    let height = u32::try_from(size.height).ok()?;
    (width > 0 && height > 0 && width.max(height) <= MAX_DIMENSION).then_some((width, height))
}

#[cfg(test)]
mod tests;
