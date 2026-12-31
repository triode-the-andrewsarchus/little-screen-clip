//! Isolated native helpers for embedded images, reduced strips and explicit opening.
use super::{DEVELOP_MAX_BYTES, DevelopedImage, MAX_DEVELOP_SAMPLES, MAX_DIMENSION};
use crate::{
    file_source::{FileSource, ReadCheck},
    process::{CommandRequest, build_resource},
};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use rustix::process::Resource;
use std::{
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Develop a file-backed snapshot, preferring the in-process sensor decoder.
/// LibRaw gets only a pinned copy of the same input in an isolated namespace.
/// For VC-5, GoPro's SDK expands the mosaic to a private, temporary DNG first.
///
/// # Errors
/// Returns an error for a changed input, missing decoder or invalid image.
pub fn develop_file(
    path: &Path,
    source: &FileSource,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<DevelopedImage, String> {
    if bytes.len() > DEVELOP_MAX_BYTES || cancel.load(Ordering::Relaxed) {
        return Err("RAW development cancelled or input exceeds 128 MiB".into());
    }
    if let Ok(frame) = super::develop(bytes) {
        return Ok(frame);
    }
    let (file, _) = ReadCheck::default().open(path, Some(source), cancel)?;
    let result = develop_external(path, &file, false, cancel)?;
    source.check_file(&file)?;
    Ok(result)
}

/// A Files strip may develop an already pinned sensor only after embedded
/// preview extraction failed. Keep this separate from gallery thumbnail reads.
pub(crate) fn develop_strip(
    path: &Path,
    file: &mut std::fs::File,
    cancel: &AtomicBool,
) -> Option<DynamicImage> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let (bytes, source) = crate::file_source::read_held_snapshot(file, DEVELOP_MAX_BYTES).ok()?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let decoded = super::develop_rgba(&bytes, true);
    drop(bytes);
    let image = match decoded {
        Ok(image) => image,
        Err(_) if !cancel.load(Ordering::Relaxed) => {
            source.check_file(file).ok()?;
            develop_external(path, file, true, cancel).ok()?
        }
        Err(_) => return None,
    };
    Some(DynamicImage::ImageRgba8(image.pixels))
}

fn develop_external(
    path: &Path,
    file: &std::fs::File,
    reduced: bool,
    cancel: &AtomicBool,
) -> Result<DevelopedImage, String> {
    let (request, half_size) = development_request(path, file, reduced, cancel)?;
    let out = request
        .max_output_bytes(3 * (MAX_DEVELOP_SAMPLES as usize / 4) + 4096)
        .timeout(Duration::from_secs(30))
        .run_cancellable(cancel)
        .map_err(|e| format!("Isolated RAW development failed: {e}"))?;
    if !out.status.success() || out.stdout_truncated || !out.stdout.starts_with(b"P6") {
        return Err(format!(
            "Could not develop RAW with LibRaw (dcraw_emu). {}",
            out.stderr_lossy().trim()
        ));
    }
    let pixels = read_ppm(&out.stdout)?;
    Ok(DevelopedImage {
        pixels,
        metadata: Default::default(),
        half_size,
    })
}

fn development_request(
    path: &Path,
    file: &std::fs::File,
    reduced: bool,
    cancel: &AtomicBool,
) -> Result<(CommandRequest, bool), String> {
    let gpr = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gpr"));
    let request = sandbox(file)?;
    let half_size = reduced
        || (!gpr
            && dimensions(file, cancel)
                .is_some_and(|(w, h)| super::raw_limits().check_dims(w, h, 4).is_err()));
    let mut request = if gpr {
        request.arg("--ro-bind").arg(gpr_tools()?).arg("/gpr_tools")
            .args(["/usr/bin/sh", "-ec",
                "ln -s /tmp/image.raw /tmp/in.gpr; /gpr_tools -i /tmp/in.gpr -o /tmp/out.dng >&2; exec /usr/bin/dcraw_emu -w -Z - \"$@\" /tmp/out.dng", "gpr"])
    } else {
        request.args(["/usr/bin/dcraw_emu", "-w", "-Z", "-"])
    };
    if half_size {
        request = request.arg("-h");
    }
    if !gpr {
        request = request.arg("/tmp/image.raw");
    }
    Ok((request, half_size))
}

fn gpr_tools() -> Result<PathBuf, String> {
    let configured = std::env::var_os("LITTLE_CLIP_GPR_TOOLS").map(PathBuf::from);
    let local = build_resource("gpr-tools").map(|dir| dir.join("gpr_tools"));
    [configured, local, Some("/usr/bin/gpr_tools".into())]
        .into_iter().flatten().find(|p| p.is_absolute() && p.is_file())
        .ok_or_else(|| "GoPro VC-5 development needs gpr_tools. Run scripts/prepare_gpr.sh or set LITTLE_CLIP_GPR_TOOLS.".into())
}

fn sandbox(file: &std::fs::File) -> Result<CommandRequest, String> {
    let (request, fd) = CommandRequest::helper("/usr/bin/bwrap")
        .preview_worker()
        .resource_limit(Resource::Cpu, 30)
        .resource_limit(Resource::As, 3 << 30)
        .resource_limit(Resource::Fsize, 192 << 20)
        .resource_limit(Resource::Core, 0)
        .args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
            "--setenv",
            "OMP_NUM_THREADS",
            "2",
            "--setenv",
            "PATH",
            "/usr/bin",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--ro-bind-try",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--chdir",
            "/tmp",
        ])
        .timeout(Duration::from_secs(6))
        .max_stderr_bytes(2048)
        .inherit_handle(file)
        .map_err(|e| e.to_string())?;
    Ok(request
        .arg("--ro-bind-fd")
        .arg(fd.to_string())
        .arg("/tmp/image.raw"))
}

/// Read only the dimensions without unpacking the mosaic.
pub(super) fn dimensions(file: &std::fs::File, cancel: &AtomicBool) -> Option<(u32, u32)> {
    let out = sandbox(file)
        .ok()?
        .args(["/usr/bin/raw-identify", "-s", "/tmp/image.raw"])
        .max_output_bytes(4096)
        .run_cancellable(cancel)
        .ok()?;
    if !out.status.success() || out.stdout_truncated {
        return None;
    }
    let text = std::str::from_utf8(&out.stdout).ok()?;
    let mut fields = text.split_whitespace().rev();
    let height = fields.next()?.parse().ok()?;
    let width = fields.next()?.parse().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

/// LibRaw's -e mode extracts the embedded camera picture only. In particular
/// Kodak and Phase One may store uncompressed thumbnails instead of JPEG.
pub(crate) fn embedded(
    file: &std::fs::File,
    orientation: u8,
    cancel: &AtomicBool,
) -> Option<DynamicImage> {
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    let out = sandbox(file)
        .ok()?
        .args([
            "/usr/bin/sh",
            "-ec",
            "simple_dcraw -e /tmp/image.raw >&2; cat /tmp/image.raw.thumb.*",
        ])
        .max_output_bytes(super::EMBEDDED_MAX_BYTES)
        .run_cancellable(cancel)
        .ok()?;
    if !out.status.success() || out.stdout_truncated {
        return None;
    }
    match image::guess_format(&out.stdout).ok()? {
        ImageFormat::Jpeg | ImageFormat::Pnm => {
            super::decode_preview(&out.stdout, None, Some(orientation))
        }
        _ => None,
    }
}

fn read_ppm(data: &[u8]) -> Result<image::RgbaImage, String> {
    let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Pnm);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(MAX_DEVELOP_SAMPLES);
    reader.limits(limits);
    let decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    super::raw_limits()
        .check_dims(w, h, 4)
        .map_err(|e| e.to_string())?;
    DynamicImage::from_decoder(decoder)
        .map(|image| image.into_rgba8())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_suffixes_are_case_insensitive_and_cancel_before_decoding() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("camera.gPr");
        let bytes = b"invalid";
        std::fs::write(&path, bytes).unwrap();
        let source = FileSource::capture(&path).unwrap();
        for ext in ["BAY", "Cap", "Drf", "k25", "gpr", "RWL"] {
            assert!(super::super::is_raw_image_path(&path.with_extension(ext)));
        }
        assert!(develop_file(&path, &source, bytes, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn libraw_rgb_output_is_bounded_before_upload() {
        let pixels = read_ppm(b"P6\n1 1\n255\n\x12\x34\x56").unwrap();
        assert_eq!(pixels.as_raw(), &[18, 52, 86, 255]);
        assert!(read_ppm(b"P6\n16385 1\n255\n").is_err());
        assert!(read_ppm(b"P6\n8193 8193\n255\n").is_err());
        assert!(read_ppm(b"P6\n2 2\n255\n\x00").is_err());
    }
}
