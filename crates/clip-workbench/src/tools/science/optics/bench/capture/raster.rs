//! Retain the native precision of each oriented exposure. Interactive
//! previews average linear light. Native solves fetch only the current tile.
use super::solve::Color;
use egui::ecolor::{linear_f32_from_gamma_u8, linear_from_gamma};
use image::{DynamicImage, ImageBuffer, ImageDecoder, Rgb, Rgb32FImage, RgbImage};
use little_clip_core::{
    item::{image_reader, raster_preview_limits},
    raw_image,
};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

pub(in super::super) enum Native {
    Byte(RgbImage),
    Word(ImageBuffer<Rgb<u16>, Vec<u16>>),
    Float(Arc<Rgb32FImage>),
}

impl Native {
    pub fn dimensions(&self) -> (u32, u32) {
        match self {
            Self::Byte(a) => a.dimensions(),
            Self::Word(a) => a.dimensions(),
            Self::Float(a) => a.dimensions(),
        }
    }
    pub fn encoding(&self) -> &'static str {
        match self {
            Self::Byte(_) => "8-bit",
            Self::Word(_) => "16-bit",
            Self::Float(_) => "32-bit linear",
        }
    }
    pub fn decode(name: &str, bytes: &[u8]) -> Result<Self, String> {
        if raw_image::is_raw_image_path(Path::new(name)) || raw_image::is_raw_image_bytes(bytes) {
            return raw_image::develop_linear(bytes)
                .map(Arc::new)
                .map(Self::Float);
        }
        let mut reader = image_reader(bytes, None).map_err(|e| e.to_string())?;
        let mut limits = raster_preview_limits();
        // An explicit 48 MP RGBA floating-point import is at most 768 MB.
        limits.max_alloc = Some(768 * 1024 * 1024);
        reader.limits(limits);
        let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
        check_dimensions(decoder.dimensions())?;
        let orientation = decoder.orientation().map_err(|e| e.to_string())?;
        let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        image.apply_orientation(orientation);
        match image {
            DynamicImage::ImageRgb32F(_) | DynamicImage::ImageRgba32F(_) => {
                Ok(Self::Float(Arc::new(image.into_rgb32f())))
            }
            DynamicImage::ImageRgb16(_)
            | DynamicImage::ImageRgba16(_)
            | DynamicImage::ImageLuma16(_)
            | DynamicImage::ImageLumaA16(_) => Ok(Self::Word(image.into_rgb16())),
            _ => Ok(Self::Byte(image.into_rgb8())),
        }
    }

    pub fn pixel(&self, x: u32, y: u32, linear: bool) -> Color {
        match self {
            Self::Float(a) => a[(x, y)].0,
            Self::Byte(a) if !linear => a[(x, y)].0.map(linear_f32_from_gamma_u8),
            Self::Byte(a) => a[(x, y)].0.map(|v| f32::from(v) / 255.),
            Self::Word(a) => a[(x, y)].0.map(|v| {
                let t = f32::from(v) / 65535.;
                if linear { t } else { linear_from_gamma(t) }
            }),
        }
    }

    pub(super) fn preview(
        &self,
        linear: bool,
        cancel: &AtomicBool,
    ) -> Result<Arc<Preview>, String> {
        let (w, h) = self.dimensions();
        let size = [w, h];
        let dest = preview_size(size);
        let mut peak = (dest != size).then(|| Rgb32FImage::new(dest[0], dest[1]));
        let mean = super::super::sampling::integrate(
            size,
            dest,
            cancel,
            |u, v| self.pixel(u, v, linear),
            peak.as_mut(),
        )?;
        Ok(Arc::new(Preview { mean, peak }))
    }
}

pub(in super::super) fn check_dimensions((w, h): (u32, u32)) -> Result<(), String> {
    if w < 2 || h < 2 || u64::from(w) * u64::from(h) > 48_000_000 || w.max(h) > 16384 {
        return Err("Choose a photo up to 48 megapixels, with sides of 2–16384 pixels.".into());
    }
    Ok(())
}

pub(super) fn preview_size([w, h]: [u32; 2]) -> [u32; 2] {
    let scale = (960. / f64::from(w)).min(640. / f64::from(h)).min(1.);
    [w, h].map(|n| (f64::from(n) * scale).round().clamp(2., f64::from(n)) as u32)
}

pub(super) struct Preview {
    pub mean: Rgb32FImage,
    pub peak: Option<Rgb32FImage>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub value: Color,
    pub peak: Color,
}

impl Reading {
    fn blend(self, other: Self, t: f32) -> Self {
        if t <= 0. {
            return self;
        }
        if t >= 1. {
            return other;
        }
        Self {
            value: std::array::from_fn(|k| self.value[k] * (1. - t) + other.value[k] * t),
            peak: std::array::from_fn(|k| self.peak[k].max(other.peak[k])),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Frame<'a> {
    Preview(&'a Preview),
    Original(&'a Native, bool),
}

impl Frame<'_> {
    pub fn size(&self) -> [u32; 2] {
        let (w, h) = match self {
            Self::Preview(v) => v.mean.dimensions(),
            Self::Original(v, _) => v.dimensions(),
        };
        [w, h]
    }

    fn at(&self, x: u32, y: u32) -> Reading {
        match self {
            Self::Preview(v) => {
                let value = v.mean[(x, y)].0;
                let peak = v.peak.as_ref().map_or(value, |p| p[(x, y)].0);
                Reading { value, peak }
            }
            Self::Original(v, linear) => {
                let value = v.pixel(x, y, *linear);
                Reading { value, peak: value }
            }
        }
    }

    pub fn sample(&self, [x, y]: [f64; 2]) -> Reading {
        let [w, h] = self.size();
        let (x, y) = (x.clamp(0., (w - 1) as f64), y.clamp(0., (h - 1) as f64));
        let (u, v) = (x.fract() as f32, y.fract() as f32);
        let (a, b) = (x as u32, y as u32);
        if u == 0. && v == 0. {
            return self.at(a, b);
        }
        let row = |j| {
            let left = self.at(a, j);
            if u == 0. {
                left
            } else {
                left.blend(self.at((a + 1).min(w - 1), j), u)
            }
        };
        let top = row(b);
        if v == 0. {
            top
        } else {
            top.blend(row((b + 1).min(h - 1)), v)
        }
    }
}
