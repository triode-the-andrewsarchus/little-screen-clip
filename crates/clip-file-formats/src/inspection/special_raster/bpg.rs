//! Better Portable Graphics 0.9.5, https://bellard.org/bpg/bpg_spec.txt.
//! Only the reconstructed HEVC streams leave the process. No document paths,
//! metadata, or external inputs are passed to the native decoder.
mod hevc;

use super::{
    AtomicBool, File, FileExt, ImageThumbnail, Inspection, Ordering, Report, finish, sandbox,
    thumbnail,
};
use little_clip_core::media_backend::{bpg_plane_size, preferred_preview};

const MAX_FILE: u64 = 64 << 20;
const MAX_EXTENSIONS: usize = 16 << 20;

fn ue7(src: &mut &[u8]) -> Result<u32, String> {
    let mut value = 0u64;
    for i in 0..5 {
        let Some((&byte, rest)) = src.split_first() else {
            break;
        };
        if i == 0 && byte == 128 {
            break;
        }
        *src = rest;
        value = (value << 7) | u64::from(byte & 127);
        if byte < 128 {
            return value.try_into().map_err(|_| "BPG integer overflow".into());
        }
    }
    Err("Invalid BPG integer".into())
}

fn chunk<'a>(src: &mut &'a [u8], limit: usize) -> Result<&'a [u8], String> {
    let size = ue7(src)? as usize;
    if size > limit {
        return Err("BPG metadata exceeds limit".into());
    }
    src.split_off(..size)
        .ok_or_else(|| "Truncated BPG metadata".into())
}

fn extensions(mut data: &[u8], report: &mut Report) -> Result<(), String> {
    for _ in 0..256 {
        if data.is_empty() {
            return Ok(());
        }
        let tag = ue7(&mut data)?;
        let mut payload = chunk(&mut data, MAX_EXTENSIONS)?;
        if tag == 5 {
            let loops = ue7(&mut payload)?;
            let numerator = ue7(&mut payload)?;
            let denominator = ue7(&mut payload)?;
            if numerator == 0 || denominator == 0 || numerator.max(denominator).max(loops) > 65535 {
                return Err("Invalid BPG animation control".into());
            }
            let count = if loops == 0 {
                "indefinitely".into()
            } else {
                loops.to_string()
            };
            report.row(
                "Animation",
                format!("{numerator}/{denominator} s per tick"),
                format!("Loops {count} · showing the first frame"),
            );
        } else {
            let name = match tag {
                1 => "EXIF".into(),
                2 => "ICC profile".into(),
                3 => "XMP".into(),
                4 => "BPG thumbnail".into(),
                _ => format!("Extension {tag}"),
            };
            report.row(name, format!("{} bytes", payload.len()), "");
        }
    }
    Err("Too many BPG extensions".into())
}

pub(super) fn dimensions(file: &File) -> Result<(u32, u32), String> {
    // Six fixed bytes and up to five bytes per integer.
    let mut head = [0; 21];
    let len = file.read_at(&mut head, 0).map_err(|e| e.to_string())?;
    if !head[..len].starts_with(b"BPG\xfb") {
        return Err("Missing BPG signature".into());
    }
    let image = Picture::header(&mut &head[..len], &mut Report::new("BPG"))?;
    Ok((image.width, image.height))
}

struct Picture {
    width: u32,
    height: u32,
    format: u8,
    depth_minus_8: u8,
    space: u8,
    limited: bool,
    extra: u8,
    has_extensions: bool,
    length: usize,
}

impl Picture {
    fn header(src: &mut &[u8], report: &mut Report) -> Result<Self, String> {
        let head = src.split_off(..6).ok_or("Short BPG header")?;
        let format = head[4] >> 5;
        let depth_minus_8 = head[4] & 15;
        let space = head[5] >> 4;
        let extra = ((head[4] >> 4) & 1) | ((head[5] & 4) >> 1);
        let limited = head[5] & 2 != 0;
        if format > 5 || depth_minus_8 > 6 || space > 4 || (format == 0 && space != 0) {
            return Err("Invalid BPG image format".into());
        }
        let width = ue7(src)?;
        let height = ue7(src)?;
        let length = ue7(src)? as usize;
        if width.min(height) == 0 {
            return Err("Empty BPG image".into());
        }
        let samples = [
            "Gray",
            "4:2:0",
            "4:2:2",
            "4:4:4",
            "4:2:0 MPEG",
            "4:2:2 MPEG",
        ][format as usize];
        let color = ["BT.601", "RGB", "YCgCo", "BT.709", "BT.2020"][space as usize];
        let plane = ["None", "Alpha", "White (CMYK)", "Premultiplied alpha"][extra as usize];
        let bits = depth_minus_8 + 8;
        report.summary = format!("{width} × {height} · {bits}-bit · {samples}");
        if head[5] & 1 != 0 {
            report.summary.push_str(" · First frame");
        }
        report.row(
            "Dimensions",
            format!("{width} × {height}"),
            "Better Portable Graphics · HEVC",
        );
        report.row(
            "Samples",
            format!("{bits} bits · {samples}"),
            if format == 0 { "Monochrome" } else { color },
        );
        report.row("Range", if limited { "Limited" } else { "Full" }, "");
        report.row("Extra plane", plane, "");
        Ok(Self {
            width,
            height,
            format,
            depth_minus_8,
            space,
            limited,
            extra,
            has_extensions: head[5] & 8 != 0,
            length,
        })
    }

    fn streams(&self, mut src: &[u8], token: &AtomicBool) -> Result<Vec<Vec<u8>>, String> {
        if self.length != 0 {
            src = src.get(..self.length).ok_or("Truncated BPG picture")?;
        }
        let aux = if self.extra == 0 {
            None
        } else {
            Some(chunk(&mut src, 64)?)
        };
        let mut streams = vec![hevc::parameters(chunk(&mut src, 64)?, self, false)?];
        if let Some(raw) = aux {
            streams.push(hevc::parameters(raw, self, true)?);
        }
        hevc::first_frame(src, &mut streams, token)?;
        Ok(streams)
    }

    fn decode(
        &self,
        src: &[u8],
        (width, height): (u32, u32),
        token: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let mut streams = self.streams(src, token)?.into_iter();
        let mut filter = format!("crop={}:{}:0:0:exact=1", self.width, self.height);
        if (width, height) != (self.width, self.height) {
            filter.push_str(&format!(",scale={width}:{height}:flags=area"));
        }
        let raw = self.decode_plane(streams.next().unwrap(), "rgba", &filter, token)?;
        let mut image =
            image::RgbaImage::from_raw(width, height, raw).ok_or("Incomplete BPG frame")?;
        if let Some(stream) = streams.next() {
            let plane = self.decode_plane(stream, "gray", &filter, token)?;
            apply_plane(&mut image, &plane, self.extra)?;
        }
        Ok(thumbnail(image, self.extra == 3))
    }

    fn decode_plane(
        &self,
        stream: Vec<u8>,
        format: &str,
        filter: &str,
        token: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        let len = stream.len();
        let request = sandbox::request(true).stdin_bytes(stream);
        if let Some(worker) = preferred_preview() {
            let output = request
                .clone()
                .arg("--ro-bind")
                .arg(worker)
                .args(["/reader", "--", "/reader", "bpg-plane"])
                .arg(self.width.to_string())
                .arg(self.height.to_string())
                .arg(format)
                .arg(len.to_string())
                .run_cancellable(token)
                .map_err(|e| e.to_string())?;
            // Older helpers can reject this command. Never retry a signal,
            // timeout, cancellation or partial reply.
            if output.status.code() != Some(1)
                || !output.stdout.is_empty()
                || output.stdout_truncated
            {
                return sandbox::checked_output(output);
            }
        }
        let request = request.args([
            "/usr/bin/ffmpeg",
            "-nostdin",
            "-loglevel",
            "error",
            "-xerror",
            "-protocol_whitelist",
            "pipe",
            "-f",
            "hevc",
            "-threads",
            "1",
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            "-filter_threads",
            "1",
            "-vf",
            filter,
            "-pix_fmt",
            format,
            "-threads",
            "1",
            "-f",
            "rawvideo",
            "pipe:1",
        ]);
        sandbox::output(request, token)
            .map_err(|_| "FFmpeg HEVC unavailable or damaged BPG frame".into())
    }
}

fn apply_plane(image: &mut image::RgbaImage, plane: &[u8], extra: u8) -> Result<(), String> {
    if plane.len() != image.len() / 4 {
        return Err("Incomplete BPG auxiliary plane".into());
    }
    for (rgba, &value) in image.pixels_mut().zip(plane) {
        if extra == 2 {
            // CMYK is stored as inverted CMY (RGB) and a white multiplier.
            for c in &mut rgba.0[..3] {
                *c = ((u16::from(*c) * u16::from(value) + 127) / 255) as u8;
            }
        } else {
            rgba[3] = value;
            if extra == 3 {
                for c in &mut rgba.0[..3] {
                    *c = (*c).min(value);
                }
            }
        }
    }
    Ok(())
}

pub(super) fn read(file: &File, token: &AtomicBool) -> Result<Inspection, String> {
    let size = file.metadata().map_err(|err| err.to_string())?.len();
    // Six fixed bytes and at most three five-byte ue7 integers.
    let mut bytes = vec![0; if size > MAX_FILE { 21 } else { size as usize }];
    for (i, part) in bytes.chunks_mut(1 << 20).enumerate() {
        if token.load(Ordering::Relaxed) {
            return Err("BPG read cancelled".into());
        }
        file.read_exact_at(part, (i as u64) << 20)
            .map_err(|err| err.to_string())?;
    }
    let mut src = bytes.as_slice();
    let mut report = Report::new("BPG");
    let image = Picture::header(&mut src, &mut report)?;
    let preview = if let Some(dimensions) =
        bpg_plane_size(image.width, image.height).filter(|_| size <= MAX_FILE)
    {
        if image.has_extensions {
            extensions(chunk(&mut src, MAX_EXTENSIONS)?, &mut report)?;
        }
        image.decode(src, dimensions, token)
    } else {
        Err("Image exceeds preview limits".into())
    };
    finish(report, preview, token)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::fixture;

    #[test]
    fn bounded_variable_integers_and_extensions() {
        let mut data = &[0x8f, 255, 255, 255, 127, 9][..];
        assert_eq!(ue7(&mut data).unwrap(), u32::MAX);
        assert_eq!(data, &[9]);
        assert!(ue7(&mut &[0x80, 0][..]).is_err());
        assert!(ue7(&mut &[0x90, 255, 255, 255, 127][..]).is_err());
        let mut report = Report::new("BPG");
        extensions(&[5, 3, 0, 1, 20, 1, 1, 0], &mut report).unwrap();
        assert_eq!(report.rows[0].value, "1/20 s per tick");
        assert_eq!(report.rows[1].name, "EXIF");
        assert!(extensions(&[5, 3, 0, 1, 0], &mut report).is_err());
        assert!(extensions(&[1, 2, 0], &mut report).is_err());
    }

    #[test]
    fn damaged_or_oversize_stream_keeps_dimensions_and_respects_cancellation() {
        let file = tempfile::tempfile().unwrap();
        file.write_all_at(b"BPG\xfb\x20\x00\x81\x20\x60\x00", 0)
            .unwrap();
        for size in [10, MAX_FILE + 1] {
            file.set_len(size).unwrap();
            let info = read(&file, &AtomicBool::new(false)).unwrap();
            assert!(info.report.limited && info.image.is_none());
            assert!(info.report.summary.contains("160 × 96"));
        }
        assert!(read(&fixture("coast.bpg"), &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn auxiliary_planes_preserve_alpha_or_convert_cmyk() {
        for (kind, expected) in [
            (1, [100, 50, 0, 128]),
            (2, [100, 50, 0, 255]),
            (3, [128, 100, 0, 128]),
        ] {
            let mut image = image::RgbaImage::from_pixel(1, 1, image::Rgba([200, 100, 0, 255]));
            apply_plane(&mut image, &[128], kind).unwrap();
            assert_eq!(thumbnail(image, kind == 3).premultiplied_rgba, expected);
        }
    }

    #[test]
    fn split_only_first_picture_and_reject_invalid_layers() {
        let token = AtomicBool::new(false);
        let mut layers = [Vec::new(), Vec::new()];
        hevc::first_frame(
            &[38, 9, 128, 0, 0, 1, 38, 1, 128, 0, 0, 1, 2, 9, 128],
            &mut layers,
            &token,
        )
        .unwrap();
        assert_eq!(layers[0], vec![0, 0, 1, 38, 1, 128]);
        assert_eq!(layers[0], layers[1]);
        for bad in [&[64, 1, 128][..], &[38, 17, 128], &[38, 9]] {
            assert!(hevc::first_frame(bad, &mut layers, &token).is_err());
        }
    }
}
