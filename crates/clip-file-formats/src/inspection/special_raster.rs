//! Bounded artwork previews with native codecs restricted to disposable sandboxes.
mod bpg;
mod jxr;

use super::{AtomicBool, File, ImageThumbnail, Inspection, Report, artwork, sandbox};
use std::os::unix::fs::FileExt;
use std::sync::atomic::Ordering;

/// The stored image size after applying the orientation declared by the container.
pub fn raster_dimensions(file: &File, ext: &str) -> Result<(u32, u32), String> {
    match ext {
        "bpg" => bpg::dimensions(file),
        "jxr" | "wdp" => jxr::dimensions(file),
        "dpx" | "dupx" => artwork::frame_dimensions(file),
        _ => Err("Unknown raster format".into()),
    }
}

pub(super) fn read(file: &File, ext: &str, token: &AtomicBool) -> Result<Inspection, String> {
    let mut signature = [0; 4];
    file.read_exact_at(&mut signature, 0)
        .map_err(|_| "Truncated image signature")?;
    match (ext, &signature) {
        ("bpg", b"BPG\xfb") => bpg::read(file, token),
        ("jxr" | "wdp", b"II\xbc\x00" | b"II\xbc\x01") => jxr::read(file, ext, token),
        _ => Err(format!("Unexpected signature for {ext} image")),
    }
}

pub(super) fn thumbnail(image: image::RgbaImage, premultiplied: bool) -> ImageThumbnail {
    let (width, height) = image.dimensions();
    let thumb = if premultiplied {
        ImageThumbnail {
            width,
            height,
            premultiplied_rgba: image.into_raw(),
        }
    } else {
        ImageThumbnail::from_rgba(image)
    };
    if width.max(height) <= 1440 {
        return thumb;
    }
    // Average premultiplied colors, so fully transparent pixels never tint edges.
    let buf = image::RgbaImage::from_raw(width, height, thumb.premultiplied_rgba)
        .expect("same RGBA dimensions");
    let scaled = image::DynamicImage::ImageRgba8(buf)
        .thumbnail(1440, 1440)
        .into_rgba8();
    ImageThumbnail {
        width: scaled.width(),
        height: scaled.height(),
        premultiplied_rgba: scaled.into_raw(),
    }
}

fn finish(
    mut report: Report,
    preview: Result<ImageThumbnail, String>,
    token: &AtomicBool,
) -> Result<Inspection, String> {
    if token.load(Ordering::Relaxed) {
        return Err("Image preview cancelled".into());
    }
    let image = match preview {
        Ok(image) => Some(image),
        Err(reason) => {
            report.row("Header only", reason, "");
            report.limited = true;
            None
        }
    };
    Ok(artwork::single(report, "Image", image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::{Visual, fixture};

    #[test]
    fn reject_short_and_mismatched_files_before_decoder_launch() {
        let token = AtomicBool::new(false);
        assert!(read(&tempfile::tempfile().unwrap(), "jxr", &token).is_err());
        for (name, ext) in [("coast.bpg", "wdp"), ("peaks.jxr", "bpg")] {
            let error = read(&fixture(name), ext, &token).err().unwrap();
            assert!(error.contains("signature"), "{error}");
            assert!(raster_dimensions(&fixture(name), ext).is_err());
        }
    }

    #[test]
    #[ignore = "requires bubblewrap and FFmpeg HEVC only"]
    fn bpg_renders_without_python() {
        check_preview("coast.bpg", "bpg", [250, 210, 174]);
    }

    #[test]
    #[ignore = "requires bubblewrap and JxrDecApp"]
    fn jpeg_xr_sandbox_returns_original_dimensions_and_color() {
        check_preview("peaks.jxr", "jxr", [243, 147, 131]);
        check_preview("aurora.wdp", "wdp", [89, 191, 176]);
    }

    fn check_preview(name: &str, ext: &str, sky: [u8; 3]) {
        let token = AtomicBool::new(false);
        let data = read(&fixture(name), ext, &token).unwrap();
        let image = data
            .image
            .unwrap_or_else(|| panic!("No preview for {name}"));
        assert_eq!((image.width, image.height), (160, 96));
        assert!(matches!(data.report.visual, Visual::Artwork(_)));
        assert!(!data.report.limited);
        let rgba = &image.premultiplied_rgba;
        for (value, expected) in rgba.iter().zip(sky) {
            assert!(value.abs_diff(expected) < 16, "{name} {:?}", &rgba[..4]);
        }
        assert_eq!(rgba[3], 255);
    }
}
