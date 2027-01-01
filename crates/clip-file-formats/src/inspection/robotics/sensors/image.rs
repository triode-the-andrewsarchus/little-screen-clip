use super::{Frame, ImageThumbnail, Packet, Wire};
use image::{ImageFormat, ImageReader};
use std::io::Cursor;

pub(super) fn compressed(p: &mut Packet, data: &[u8], format: &str, edge: u32) -> Option<()> {
    let ty = image::guess_format(data).ok()?;
    if !matches!(ty, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(80 << 20);
    let mut r = ImageReader::with_format(Cursor::new(data), ty);
    r.limits(limits);
    let image = r.decode().ok()?;
    p.note(&format!(
        "{} × {} · {format}",
        image.width(),
        image.height()
    ));
    let image = if image.width().max(image.height()) > edge {
        image.thumbnail(edge, edge)
    } else {
        image
    };
    p.frame = Some(Frame::Image(ImageThumbnail::from_rgba(image.into_rgba8())));
    Some(())
}

pub(super) fn raw(r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    let h = r.u32()?;
    let w = r.u32()?;
    let encoding = r.text()?;
    let little = r.byte()? == 0;
    let step = r.u32()?;
    Pixels {
        size: [w, h],
        encoding,
        little,
        step,
        data: r.sequence()?,
    }
    .read(p, edge)
}

pub(super) fn grid(r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    r.timestamp()?;
    p.field("Resolution (m)", r.f32()?);
    let (w, h) = (r.u32()?, r.u32()?);
    r.aligned(8, 7)?;
    Pixels {
        size: [w, h],
        encoding: "occupancy",
        little: true,
        step: w,
        data: r.sequence()?,
    }
    .read(p, edge)
}

pub(super) struct Pixels<'a> {
    pub size: [u32; 2],
    pub encoding: &'a str,
    pub little: bool,
    pub step: u32,
    pub data: &'a [u8],
}

#[derive(Clone, Copy)]
enum Format {
    Rgb(bool),
    Bgr(bool),
    Mono,
    Mono16,
    Depth,
    Grid,
    Yuv,
    Bayer(usize),
}
impl Format {
    fn new(name: &str) -> Option<(Self, u32)> {
        Some(match name.to_ascii_lowercase().as_str() {
            "rgb8" | "8uc3" => (Self::Rgb(false), 3),
            "rgba8" | "8uc4" => (Self::Rgb(true), 4),
            "bgr8" => (Self::Bgr(false), 3),
            "bgra8" => (Self::Bgr(true), 4),
            "mono8" | "8uc1" => (Self::Mono, 1),
            "mono16" | "16uc1" => (Self::Mono16, 2),
            "32fc1" => (Self::Depth, 4),
            "occupancy" => (Self::Grid, 1),
            "yuv422" | "uyvy" => (Self::Yuv, 2),
            "bayer_rggb8" => (Self::Bayer(0), 1),
            "bayer_grbg8" => (Self::Bayer(1), 1),
            "bayer_gbrg8" => (Self::Bayer(2), 1),
            "bayer_bggr8" => (Self::Bayer(3), 1),
            _ => return None,
        })
    }

    fn rgba(self, data: &[u8], little: bool) -> [u8; 4] {
        let gray = |v| [v, v, v, 255];
        match self {
            Self::Rgb(a) => [data[0], data[1], data[2], if a { data[3] } else { 255 }],
            Self::Bgr(a) => [data[2], data[1], data[0], if a { data[3] } else { 255 }],
            Self::Mono => gray(data[0]),
            Self::Mono16 => gray(data[usize::from(little)]),
            Self::Depth => {
                let v = [data[0], data[1], data[2], data[3]];
                let meters = if little {
                    f32::from_le_bytes(v)
                } else {
                    f32::from_be_bytes(v)
                };
                if !meters.is_finite() || meters <= 0. {
                    return [0; 4];
                }
                super::super::super::arrays::color(meters / (meters + 2.))
            }
            Self::Grid => {
                if data[0] > 100 {
                    [70, 86, 99, 255]
                } else {
                    gray(250 - (data[0] as f32 * 2.4) as u8)
                }
            }
            Self::Yuv => gray(data[1]),
            Self::Bayer(_) => gray(data[0]),
        }
    }
}

impl Pixels<'_> {
    // Preview one color per complete photosite quad, averaging the green pair.
    fn bayer(&self, x: u32, y: u32, red: usize) -> [u8; 4] {
        let [w, h] = self.size;
        let start = (y.min(h - 2) & !1) * self.step + (x.min(w - 2) & !1);
        let site =
            |index: usize| self.data[start as usize + index / 2 * self.step as usize + index % 2];
        let green = (u16::from(site(red ^ 1)) + u16::from(site(red ^ 2))) / 2;
        [site(red), green as u8, site(red ^ 3), 255]
    }
    pub(super) fn read(&self, p: &mut Packet, edge: u32) -> Option<()> {
        let [w, h] = self.size;
        let (format, stride) = Format::new(self.encoding)?;
        if w == 0
            || h == 0
            || w.checked_mul(stride)? > self.step
            || self.step.checked_mul(h)? as usize > self.data.len()
        {
            return None;
        }
        let ratio = f64::from(edge.min(w.max(h))) / f64::from(w.max(h));
        let [width, height] = self
            .size
            .map(|n| ((f64::from(n) * ratio).round() as u32).max(1));
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            let col = u64::from(x) * u64::from(w) / u64::from(width);
            let row = u64::from(y) * u64::from(h) / u64::from(height);
            if let Format::Bayer(red) = format
                && w >= 2
                && h >= 2
            {
                return image::Rgba(self.bayer(col as u32, row as u32, red));
            }
            let start = (row * u64::from(self.step) + col * u64::from(stride)) as usize;
            image::Rgba(format.rgba(&self.data[start..], self.little))
        });
        p.note(&format!("{w} × {h} · {}", self.encoding));
        p.frame = Some(Frame::Image(ImageThumbnail::from_rgba(image)));
        Some(())
    }
}
