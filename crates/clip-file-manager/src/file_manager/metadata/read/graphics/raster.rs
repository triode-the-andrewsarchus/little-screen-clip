//! Inspect source headers and animation controls, never decode a pixel plane.
use super::*;
use image::{ImageDecoder, ImageFormat};
use std::io::{Cursor, Read};

pub(super) fn read(input: &Input<'_>, bytes: &[u8], out: &mut Summary) {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => {
            let _ = chunks(input, bytes, true, out);
        }
        Ok(ImageFormat::WebP) => {
            let _ = chunks(input, bytes, false, out);
        }
        Ok(ImageFormat::Tiff) if matches!(input.ext, "tiff" | "tif") => {
            if let Some(n) = super::layers::pages(input.file, input.cancel) {
                out.number(Field::Pages, n)
            }
        }
        Ok(ImageFormat::Gif) => {
            out.text(Field::Compression, "Lossless · LZW");
            out.text(Field::ColorSpace, "Indexed");
            if bytes.len() as u64 == input.entry.size_bytes {
                animation::gif(bytes, out)
            } else if input.entry.size_bytes <= 8 << 20
                && let Ok(full) = prefix(input.file, 8 << 20)
            {
                animation::gif(&full, out);
            }
        }
        Ok(
            fmt @ (ImageFormat::Jpeg
            | ImageFormat::Bmp
            | ImageFormat::Qoi
            | ImageFormat::Pnm
            | ImageFormat::Hdr),
        ) => {
            header(bytes, fmt, out);
        }
        _ if input.ext == "tga" => header(bytes, ImageFormat::Tga, out),
        _ => {}
    }
}

fn header(data: &[u8], fmt: ImageFormat, out: &mut Summary) {
    let mut reader = image::ImageReader::with_format(Cursor::new(data), fmt);
    reader.limits(little_clip_core::item::raster_preview_limits());
    let Ok(mut decoder) = reader.into_decoder() else {
        return;
    };
    let ty = decoder.original_color_type();
    let channels = ty.channel_count();
    if let Some(bits) = ty.bits_per_pixel().checked_div(u16::from(channels)) {
        out.number(Field::Channels, channels);
        out.number(Field::ColorDepth, bits);
    }
    out.flag(Field::Alpha, decoder.color_type().has_alpha());
    if channels < 3 {
        out.text(Field::ColorSpace, "Grayscale")
    }
    if matches!(
        ty,
        image::ExtendedColorType::Cmyk8 | image::ExtendedColorType::Cmyk16
    ) {
        out.text(Field::ColorSpace, "CMYK")
    }
    match fmt {
        ImageFormat::Jpeg => out.text(Field::Compression, "Lossy · JPEG"),
        ImageFormat::Qoi => out.text(Field::Compression, "Lossless · QOI"),
        ImageFormat::Pnm => out.text(Field::Compression, "Uncompressed"),
        ImageFormat::Bmp if data.get(30..34) == Some(&[0; 4]) => {
            out.text(Field::Compression, "Uncompressed")
        }
        _ => {}
    }
    if let Ok(icc) = decoder.icc_profile() {
        out.flag(Field::HasProfile, icc.is_some());
        if let Some(data) = icc {
            profile(&data, out)
        }
    }
}

pub(super) fn profile(bytes: &[u8], out: &mut Summary) {
    out.flag(Field::HasProfile, true);
    if let Some(name) = visual::ProfileHeader::description(bytes) {
        out.text(Field::Icc, name);
    }
}

fn png_profile(data: &[u8], out: &mut Summary) {
    out.flag(Field::HasProfile, true);
    if let Some(at) = data.iter().position(|&x| x == 0)
        && let Some(payload) = data.get(at + 2..)
    {
        if let Ok(name) = std::str::from_utf8(&data[..at]) {
            out.text(Field::Icc, name)
        }
        let mut bytes = Vec::new();
        if flate2::read::ZlibDecoder::new(payload)
            .take((2 << 20) + 1)
            .read_to_end(&mut bytes)
            .is_ok()
        {
            profile(&bytes, out)
        }
    }
}

#[derive(Default)]
struct Timeline {
    frames: u32,
    seconds: f64,
    expected: Option<u32>,
}

fn png_channels(data: &[u8], out: &mut Summary) -> Option<()> {
    let (n, alpha) = match data.get(9)? {
        0 | 3 => (1, false),
        2 => (3, false),
        4 => (2, true),
        6 => (4, true),
        _ => return None,
    };
    out.flag(Field::Alpha, alpha);
    out.number(Field::ColorDepth, data[8]);
    out.number(Field::Channels, n);
    out.text(Field::Compression, "Lossless · DEFLATE");
    if n < 3 {
        out.text(
            Field::ColorSpace,
            if data[9] == 3 { "Indexed" } else { "Grayscale" },
        )
    }
    Some(())
}

fn png_pitch(data: &[u8], out: &mut Summary) -> Option<()> {
    let w = out.count(Field::Width)? as u32;
    let h = out.count(Field::Height)? as u32;
    let dpi =
        |at: usize| Some(f64::from(u32::from_be_bytes(*data.get(at..)?.first_chunk()?)) * 0.0254);
    photo::print_size(out, w, h, dpi(0)?, dpi(4)?);
    Some(())
}

fn png(kind: &[u8; 4], data: &[u8], time: &mut Timeline, out: &mut Summary) -> Option<()> {
    let word = |i: usize| Some(u16::from_be_bytes(*data.get(i..)?.first_chunk()?));
    let dword = |i: usize| Some(u32::from_be_bytes(*data.get(i..)?.first_chunk()?));
    match kind {
        b"IHDR" => png_channels(data, out)?,
        b"tRNS" => out.flag(Field::Alpha, true),
        b"iCCP" => png_profile(data, out),
        b"sRGB" => out.text(Field::ColorSpace, "sRGB"),
        b"pHYs" if data.get(8) == Some(&1) => png_pitch(data, out)?,
        b"acTL" => {
            let frames = dword(0)?;
            time.expected = Some(frames);
            out.number(Field::Frames, frames);
            animation::plays(out, dword(4)?);
        }
        b"fcTL" => {
            let den = match word(22)? {
                0 => 100,
                n => n,
            };
            time.frames += 1;
            time.seconds += f64::from(word(20)?) / f64::from(den);
        }
        _ => {}
    }
    Some(())
}

fn webp(kind: &[u8; 4], data: &[u8], time: &mut Timeline, out: &mut Summary) -> Option<()> {
    out.number(Field::ColorDepth, 8u8);
    let alpha = match kind {
        b"VP8X" => Some(data.first()? & 16 != 0),
        b"VP8 " | b"VP8L" => {
            let lossless = kind == b"VP8L";
            out.text(
                Field::Compression,
                if lossless {
                    "Lossless · WebP"
                } else {
                    "Lossy · WebP"
                },
            );
            out.value(Field::Alpha)
                .is_none()
                .then(|| lossless && data.get(4).is_some_and(|v| v & 16 != 0))
        }
        b"ICCP" => {
            profile(data, out);
            None
        }
        b"ANIM" => {
            animation::plays(
                out,
                u16::from_le_bytes([*data.get(4)?, *data.get(5)?]).into(),
            );
            None
        }
        b"ANMF" => {
            let delay = u32::from_le_bytes([*data.get(12)?, *data.get(13)?, *data.get(14)?, 0]);
            time.frames += 1;
            time.seconds += f64::from(delay) / 1000.;
            None
        }
        _ => None,
    };
    if let Some(yes) = alpha {
        out.flag(Field::Alpha, yes);
        out.number(Field::Channels, if yes { 4 } else { 3 })
    }
    Some(())
}

// The length fields let us skip large IDAT and frame bodies in-place.
// Cap both random reads and control data, even on adversarial chunk lists.
struct Chunks<'a> {
    file: &'a File,
    bytes: &'a [u8],
    at: usize,
    limit: usize,
    is_png: bool,
    profile_read: bool,
}

impl Chunks<'_> {
    fn read(&self, dst: &mut [u8]) -> Option<()> {
        let end = self.at.checked_add(dst.len())?;
        if end > self.limit {
            return None;
        }
        if let Some(src) = self.bytes.get(self.at..end) {
            dst.copy_from_slice(src);
            Some(())
        } else {
            self.file.read_exact_at(dst, self.at as u64).ok()
        }
    }

    fn next(&mut self, time: &mut Timeline, out: &mut Summary) -> Option<bool> {
        let mut header = [0; 8];
        self.read(&mut header)?;
        let (a, b) = header.split_first_chunk::<4>()?;
        let b = b.first_chunk::<4>()?;
        let (kind, size, extra) = if self.is_png {
            (b, u32::from_be_bytes(*a) as usize, 4)
        } else {
            let n = u32::from_le_bytes(*b) as usize;
            (a, n, n % 2)
        };
        self.at += 8;
        let next = self.at.checked_add(size)?.checked_add(extra)?;
        if next > self.limit {
            return None;
        }
        if !matches!(kind, b"IDAT" | b"fdAT") {
            self.control(kind, size, time, out)?;
        }
        self.at = next;
        Some(if self.is_png {
            kind == b"IEND" || (kind == b"IDAT" && time.expected.is_none())
        } else {
            self.at == self.limit
        })
    }

    fn control(
        &mut self,
        kind: &[u8; 4],
        size: usize,
        time: &mut Timeline,
        out: &mut Summary,
    ) -> Option<()> {
        let mut buf = [0; 26];
        let mut profile;
        let data = if matches!(kind, b"iCCP" | b"ICCP") {
            if self.profile_read {
                return None;
            }
            self.profile_read = true;
            out.flag(Field::HasProfile, true);
            if size > 2 << 20 {
                return Some(());
            }
            profile = vec![0; size];
            &mut profile[..]
        } else {
            &mut buf[..size.min(26)]
        };
        self.read(data)?;
        if self.is_png {
            png(kind, data, time, out)
        } else {
            webp(kind, data, time, out)
        }
    }
}

fn chunks(input: &Input<'_>, bytes: &[u8], is_png: bool, out: &mut Summary) -> Option<()> {
    let len = usize::try_from(input.entry.size_bytes).ok()?;
    let limit = if is_png {
        len
    } else {
        let n = u32::from_le_bytes(*bytes.get(4..)?.first_chunk()?) as usize + 8;
        if n > len {
            return None;
        }
        n
    };
    let mut source = Chunks {
        file: input.file,
        bytes,
        limit,
        at: if is_png { 8 } else { 12 },
        is_png,
        profile_read: false,
    };
    let mut t = Timeline::default();
    for _ in 0..4096 {
        if input.cancel.load(Ordering::Relaxed) {
            return None;
        }
        if source.next(&mut t, out)? {
            if t.expected.is_none_or(|n| n == t.frames) {
                animation::timing(out, t.frames.into(), t.seconds)
            }
            out.flag(Field::HasProfile, source.profile_read);
            return Some(());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apng_frame_control_handles_default_denominator_and_infinite_repeat() {
        let mut out = Summary::default();
        let mut time = Timeline::default();
        png(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0], &mut time, &mut out).unwrap();
        let mut frame = [0; 26];
        frame[21] = 25;
        png(b"fcTL", &frame, &mut time, &mut out).unwrap();
        frame[23] = 50;
        png(b"fcTL", &frame, &mut time, &mut out).unwrap();
        assert_eq!(time.seconds, 0.75);
        assert_eq!(out.cell(Field::LoopCount), "Infinite");
        assert!(png(b"fcTL", &frame[..15], &mut time, &mut out).is_none());
    }
    #[test]
    fn webp_uses_little_endian_24_bit_frame_durations() {
        let mut t = Timeline::default();
        let mut out = Summary::default();
        webp(b"VP8X", &[18], &mut t, &mut out).unwrap();
        let mut data = [0; 16];
        data[12..15].copy_from_slice(&[232, 3, 0]);
        webp(b"ANMF", &data, &mut t, &mut out).unwrap();
        assert_eq!(t.seconds, 1.);
        assert_eq!(out.cell(Field::Channels), "4");
    }
}
