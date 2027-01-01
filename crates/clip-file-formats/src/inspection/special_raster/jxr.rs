//! JPEG XR and HD Photo. Read the first image directory without following
//! embedded paths. The only native codec here runs in a disposable sandbox.
use super::{AtomicBool, File, FileExt, ImageThumbnail, Inspection, Report, sandbox};
use std::{collections::BTreeMap, io::Cursor};
use tiff::{
    ColorType,
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
};

type Result<T> = std::result::Result<T, String>;

pub(super) fn read(file: &File, ext: &str, token: &AtomicBool) -> Result<Inspection> {
    let mut report = Report::new(if ext == "wdp" {
        "HD Photo (JPEG XR)"
    } else {
        "JPEG XR"
    });
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let info = Header::read(file, size, &mut report)?;
    let preview = if size > 64 << 20
        || info.dimensions.0.max(info.dimensions.1) > 32768
        || info.area > 32_000_000
    {
        Err("Image exceeds preview limits".into())
    } else {
        decode(file, &info, token)
    };
    super::finish(report, preview, token)
}

fn field<const N: usize>(file: &File, offset: u32) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    file.read_exact_at(&mut bytes, offset.into())
        .map_err(|_| "Truncated JPEG XR data")?;
    Ok(bytes)
}

struct Directory {
    fields: BTreeMap<u16, u32>,
    pixel: [u8; 16],
}
impl Directory {
    fn read(file: &File) -> Result<Self> {
        let [b'I', b'I', 0xbc, 0 | 1, a, b, c, d] = field(file, 0)? else {
            return Err("Missing JPEG XR signature".into());
        };
        let offset = u32::from_le_bytes([a, b, c, d]);
        let count = u16::from_le_bytes(field(file, offset)?);
        if count > 1024 {
            return Err("JPEG XR directory exceeds limit".into());
        }
        let mut bytes = vec![0; usize::from(count) * 12];
        file.read_exact_at(&mut bytes, u64::from(offset) + 2)
            .map_err(|_| "Truncated JPEG XR directory")?;
        let mut fields = BTreeMap::new();
        for entry in bytes.as_chunks::<12>().0 {
            let tag = u16::from_le_bytes([entry[0], entry[1]]);
            let kind = u16::from_le_bytes([entry[2], entry[3]]);
            let n = u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]);
            let value = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
            let scalar = match (tag, kind, n) {
                (0xbc01, 1, 16) => value,
                (0xbc01, _, _) => return Err("Invalid JPEG XR pixel format".into()),
                (0x8773, 7, _) => n,
                (_, 1, 1) => value & 255,
                (_, 3, 1) => value & 65535,
                (_, 4, 1) => value,
                _ => continue,
            };
            if fields.insert(tag, scalar).is_some() {
                return Err("Duplicate JPEG XR field".into());
            }
        }
        let pixel = field(
            file,
            *fields.get(&0xbc01).ok_or("Missing JPEG XR pixel format")?,
        )?;
        Ok(Self { fields, pixel })
    }

    fn required(&self, tag: u16) -> Result<u32> {
        self.fields
            .get(&tag)
            .copied()
            .filter(|v| *v != 0)
            .ok_or_else(|| "Incomplete JPEG XR directory".into())
    }
}

struct Header {
    dimensions: (u32, u32),
    area: u64,
    orientation: u32,
}

pub(super) fn dimensions(file: &File) -> Result<(u32, u32)> {
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    Ok(Header::read(file, size, &mut Report::new("JPEG XR"))?.dimensions)
}

impl Header {
    fn read(file: &File, size: u64, report: &mut Report) -> Result<Self> {
        let dir = Directory::read(file)?;
        let (w, h) = (dir.required(0xbc80)?, dir.required(0xbc81)?);
        let (at, n) = (dir.required(0xbcc0)?, dir.required(0xbcc1)?);
        if n < 8 || u64::from(at) + u64::from(n) > size || &field::<8>(file, at)? != b"WMPHOTO\0" {
            return Err("Invalid JPEG XR codestream extent".into());
        }
        let orientation = *dir.fields.get(&0xbc02).unwrap_or(&0);
        let description = [
            "None",
            "Flip vertical",
            "Flip horizontal",
            "180°",
            "90° clockwise",
            "90° clockwise and flip vertical",
            "90° clockwise and flip horizontal",
            "90° counterclockwise",
        ];
        let transform = description
            .get(orientation as usize)
            .ok_or("Invalid JPEG XR orientation")?;
        let (pixel, linear_light) = pixel_format(dir.pixel);
        report.summary = format!("{w} × {h} · {pixel}");
        report.row("Dimensions", format!("{w} × {h}"), "");
        report.row(
            "Pixel format",
            pixel,
            format!("GUID bytes {:02x?}", dir.pixel),
        );
        report.row("Codestream", format!("{n} bytes"), format!("Offset {at}"));
        report.row("Orientation", *transform, "");
        if let Some(a) = dir.fields.get(&0xbcc2) {
            report.row("Alpha plane", "Separate", format!("Offset {a}"));
        }
        if let Some(n) = dir.fields.get(&0x8773) {
            report.row("ICC profile", format!("{n} bytes"), "");
        }
        if linear_light {
            report.row(
                "Display",
                "SDR preview",
                "Linear samples clipped to 0–1 and converted to sRGB.",
            );
        }
        Ok(Self {
            dimensions: if orientation & 4 == 0 { (w, h) } else { (h, w) },
            area: u64::from(w) * u64::from(h),
            orientation,
        })
    }
}

// WIC pixel format GUIDs from JXRGlue.h share the first 15 bytes.
fn pixel_format(guid: [u8; 16]) -> (&'static str, bool) {
    if guid[..15]
        != [
            0x24, 0xc3, 0xdd, 0x6f, 3, 0x4e, 0xfe, 0x4b, 0xb1, 0x85, 0x3d, 0x77, 0x76, 0x8d, 0xc9,
        ]
    {
        return ("Other pixel format", false);
    }
    const FORMATS: &[(u8, &str)] = &[
        (5, "1-bit monochrome"),
        (8, "8-bit grayscale"),
        (9, "RGB 5:5:5"),
        (10, "RGB 5:6:5"),
        (11, "16-bit grayscale"),
        (12, "24-bit BGR"),
        (13, "24-bit RGB"),
        (14, "32-bit BGR"),
        (15, "32-bit BGRA"),
        (16, "32-bit premultiplied BGRA"),
        (17, "32-bit float grayscale"),
        (18, "48-bit fixed RGB"),
        (19, "16-bit fixed grayscale"),
        (20, "RGB 10:10:10"),
        (21, "48-bit RGB"),
        (22, "64-bit RGBA"),
        (23, "64-bit premultiplied RGBA"),
        (25, "128-bit float RGBA"),
        (26, "128-bit premultiplied float RGBA"),
        (27, "128-bit float RGB"),
        (28, "32-bit CMYK"),
        (29, "64-bit fixed RGBA"),
        (30, "128-bit fixed RGBA"),
        (31, "64-bit CMYK"),
        (58, "64-bit half RGBA"),
        (59, "48-bit half RGB"),
        (61, "32-bit RGBE"),
        (62, "16-bit half grayscale"),
        (63, "32-bit fixed grayscale"),
        (64, "64-bit fixed RGB"),
        (65, "128-bit fixed RGB"),
        (66, "64-bit half RGB"),
    ];
    let linear_light = matches!(guid[15],17..=19|25..=27|29|30|58|59|62..=66);
    let name = FORMATS
        .iter()
        .find(|(id, _)| *id == guid[15])
        .map_or("Other pixel format", |(_, s)| s);
    (name, linear_light)
}

fn decode(file: &File, info: &Header, token: &AtomicBool) -> Result<ImageThumbnail> {
    // Keep the seekable TIFF inside the sandbox. Passing a writable host
    // file would force the opener to fork instead of using the read-only
    // preview launcher. Only the bounded TIFF stream comes back to Files.
    let (req, input) = sandbox::request(true)
        .inherit_handle(file)
        .map_err(|e| e.to_string())?;
    let shift = info
        .dimensions
        .0
        .max(info.dimensions.1)
        .div_ceil(1440)
        .next_power_of_two()
        .ilog2();
    let req = req.args([
        "--ro-bind-fd",
        &input.to_string(),
        "/input.jxr",
        "/usr/bin/sh",
        "-ec",
        r#"/usr/bin/JxrDecApp -i /input.jxr -o /tmp/preview.tif -T "$1" >&2
           exec /usr/bin/cat -- /tmp/preview.tif"#,
        "jxr-preview",
        &shift.to_string(),
    ]);
    let tiff = sandbox::output(req, token)
        .map_err(|e| format!("JxrDecApp unavailable or decode failed. {e}"))?;
    let (mut image, premultiplied) = pixels(tiff).map_err(|e| e.to_string())?;
    if info.orientation & 4 != 0 {
        image = image::imageops::rotate90(&image);
    }
    if info.orientation & 2 != 0 {
        image::imageops::flip_horizontal_in_place(&mut image);
    }
    if info.orientation & 1 != 0 {
        image::imageops::flip_vertical_in_place(&mut image);
    }
    Ok(super::thumbnail(image, premultiplied))
}

fn pixels(
    bytes: Vec<u8>,
) -> std::result::Result<(image::RgbaImage, bool), Box<dyn std::error::Error>> {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = 32 << 20;
    limits.intermediate_buffer_size = 32 << 20;
    let mut tiff = Decoder::new(Cursor::new(bytes))?.with_limits(limits);
    let (w, h) = tiff.dimensions()?;
    if w.min(h) == 0 || w.max(h) > 1440 || tiff.get_tag_unsigned::<u16>(Tag::Compression)? != 1 {
        return Err("Unexpected JPEG XR output geometry or compression".into());
    }
    let color = tiff.colortype()?;
    let alpha = tiff.find_tag_unsigned::<u16>(Tag::ExtraSamples)? == Some(1);
    let n = usize::from(color.num_samples());
    if !matches!(n, 1 | 3 | 4) {
        return Err("Unsupported channel count".into());
    }
    let mut rgba = image::RgbaImage::new(w, h);
    let data = tiff.read_image()?;
    let (raw, premultiplied) = samples(data, n, alpha)?;
    if raw.len() != w as usize * h as usize * n {
        return Err("Invalid JPEG XR output length".into());
    }
    for (pixel, s) in rgba.pixels_mut().zip(raw.chunks_exact(n)) {
        pixel.0 = match (color, s) {
            (ColorType::Gray(_), &[v]) => [v, v, v, 255],
            (ColorType::RGB(_), &[r, g, b]) => [r, g, b, 255],
            (ColorType::RGBA(_), &[r, g, b, a]) => [r, g, b, a],
            (ColorType::CMYK(_), &[c, m, y, k]) => {
                let channel = |v: u8| ((255 - u16::from(v)) * (255 - u16::from(k)) / 255) as u8;
                [channel(c), channel(m), channel(y), 255]
            }
            _ => return Err("Unsupported JPEG XR output".into()),
        };
    }
    Ok((rgba, premultiplied))
}

fn samples(data: DecodingResult, n: usize, alpha: bool) -> Result<(Vec<u8>, bool)> {
    // Integer samples retain their alpha association. Float colors must be
    // unassociated before the linear-to-sRGB transform.
    match data {
        DecodingResult::U8(v) => Ok((v, alpha)),
        DecodingResult::U16(v) => Ok((v.into_iter().map(|x| (x >> 8) as u8).collect(), alpha)),
        // WIC native pixel formats use signed s2.13 and s7.24 fixed point.
        // https://learn.microsoft.com/windows/win32/wic/-wic-codec-native-pixel-formats
        DecodingResult::I16(v) => Ok((
            linear(
                v.into_iter().map(|x| f32::from(x) / 8192.).collect(),
                n,
                alpha,
            ),
            false,
        )),
        DecodingResult::I32(v) => Ok((
            linear(
                v.into_iter().map(|x| x as f32 / 16_777_216.).collect(),
                n,
                alpha,
            ),
            false,
        )),
        DecodingResult::F32(v) => Ok((linear(v, n, alpha), false)),
        DecodingResult::F16(v) => Ok((
            linear(v.into_iter().map(|x| x.to_f32()).collect(), n, alpha),
            false,
        )),
        _ => Err("Unsupported JPEG XR samples".into()),
    }
}

fn linear(mut values: Vec<f32>, channels: usize, premultiplied: bool) -> Vec<u8> {
    for pixel in values.chunks_exact_mut(channels) {
        let divisor = if premultiplied && channels == 4 {
            pixel[3].max(1e-6)
        } else {
            1.
        };
        for v in pixel.iter_mut().take(3) {
            let x = (*v / divisor).clamp(0., 1.);
            *v = if x <= 0.0031308 {
                x * 12.92
            } else {
                1.055 * x.powf(1. / 2.4) - 0.055
            };
        }
    }
    values
        .into_iter()
        .map(|x| (255. * x).round() as u8)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_and_floating_samples_use_linear_light_before_display() {
        for data in [
            DecodingResult::I16(vec![-8192, 4096, 8192, 9000]),
            DecodingResult::I32(vec![-1, 8388608, 16777216, 16777217]),
            DecodingResult::F32(vec![-0.1, 0.5, 1., 1.1]),
        ] {
            assert_eq!(
                samples(data, 1, false).unwrap(),
                (vec![0, 188, 255, 255], false)
            );
        }
        assert_eq!(
            linear(vec![0.25, 0., 0.5, 0.5], 4, true),
            [188, 0, 255, 128]
        );
    }

    #[test]
    fn header_validates_image_extent_before_launch() {
        use crate::inspection::fixture;
        let input = fixture("peaks.jxr");
        let mut report = Report::default();
        assert!(Header::read(&input, 12, &mut report).is_err());
        let parsed = Header::read(&input, input.metadata().unwrap().len(), &mut report).unwrap();
        assert_eq!(parsed.area, 160 * 96);
        assert!(report.summary.contains("160 × 96"));
    }
}
