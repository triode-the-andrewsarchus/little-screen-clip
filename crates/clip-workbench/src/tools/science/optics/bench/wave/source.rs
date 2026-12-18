//! Input is an explicit optical interpretation. Image values are linearized
//! before low-pass resampling and are never taken as mutually coherent by default.
use super::*;
use clip_optics::{field::phasor, formula::parse_field};
use egui::ecolor::linear_f32_from_gamma_u8;
use image::{
    Rgb, Rgb32FImage,
    imageops::{self, FilterType},
};
use std::{f64::consts::TAU, sync::atomic::AtomicBool};

pub(super) fn linear([r, g, b, a]: [u8; 4]) -> [f32; 3] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let lut = LUT.get_or_init(|| std::array::from_fn(|i| linear_f32_from_gamma_u8(i as u8)));
    [r, g, b].map(|v| lut[v as usize] * (a as f32 / 255.))
}

fn linear_image(image: &RgbaImage, side: usize, fit: bool) -> Rgb32FImage {
    let linear = Rgb32FImage::from_fn(image.width(), image.height(), |x, y| {
        Rgb(linear(image[(x, y)].0))
    });
    let (w, h) = if fit {
        fitted([image.width(), image.height()], side)
    } else {
        (side as u32, side as u32)
    };
    imageops::resize(&linear, w, h, FilterType::Triangle)
}

pub(super) fn fitted([w, h]: [u32; 2], side: usize) -> (u32, u32) {
    let scale = side as f64 / w.max(h) as f64;
    let scaled = |v: u32| (v as f64 * scale).round().clamp(1., side as f64) as u32;
    (scaled(w), scaled(h))
}

pub(super) fn channel([r, g, b]: [f32; 3], band: Option<usize>) -> f64 {
    f64::from(band.map_or(0.2126 * r + 0.7152 * g + 0.0722 * b, |k| [r, g, b][k]))
}

pub(super) fn image_mask(s: &Settings, assets: &Assets, g: Grid) -> Result<Option<Vec<C>>, String> {
    if s.image_mask == ImageMask::Off {
        return Ok(None);
    }
    let image = &assets
        .mask
        .as_ref()
        .ok_or("Choose a mask image or turn off Image mask.")?
        .1;
    let image = linear_image(image, g.side(), false);
    Ok(Some(
        image
            .pixels()
            .map(|v| {
                let t = channel(v.0, None);
                if s.image_mask == ImageMask::Amplitude {
                    C::from(t)
                } else {
                    phasor(t)
                }
            })
            .collect(),
    ))
}

pub(super) fn interpret(input: Input, t: f64) -> C {
    match input {
        Input::Amplitude => C::from(t),
        Input::Phase => phasor(t),
        _ => C::from(t.sqrt()),
    }
}

fn slide(
    s: &Settings,
    assets: &Assets,
    g: Grid,
    band: Option<usize>,
    cancel: &AtomicBool,
) -> Result<Field, String> {
    let img = if s.precision.active() {
        let shot = assets
            .exposure
            .as_ref()
            .ok_or("Open the original photo for this session.")?;
        let (w, h) = fitted(shot.size, s.samples);
        let frame = shot.light(s.precision.linear());
        // The generic image resizer clamps floating-point samples to white.
        // Integrate linear footprints to preserve calibrated HDR irradiance.
        super::super::sampling::average([frame.width(), frame.height()], [w, h], cancel, |x, y| {
            frame[(x, y)].0
        })?
    } else {
        let img = &assets
            .photo
            .as_ref()
            .ok_or("Load an image for this source.")?
            .1;
        linear_image(img, s.samples, true)
    };
    let w = img.width() as usize;
    let h = img.height() as usize;
    let mut data = vec![C::default(); g.size()];
    let left = g.side() / 2 - w / 2;
    let top = g.side() / 2 - h / 2;
    for (x, y, pixel) in img.enumerate_pixels() {
        let t = channel(pixel.0, band).max(0.);
        data[(top + y as usize) * g.side() + left + x as usize] = interpret(s.input, t);
    }
    Field::from_samples(g, data)
}

fn chart(x: f64, y: f64) -> C {
    let r = x.hypot(y);
    let bars = if x < 0. {
        (TAU * 12. * x).cos()
    } else {
        (TAU * 24. * y).cos()
    };
    let transmission = if r < 0.24 {
        0.54 + 0.46 * (18. * y.atan2(x)).cos()
    } else if (r - 0.265).abs() < 0.012 {
        1.
    } else if x.abs().max(y.abs()) < 0.46 {
        0.55 + 0.4 * bars
    } else {
        0.
    };
    let phase = if (x - 0.3).hypot(y + 0.3) < 0.08 {
        0.22
    } else {
        0.
    };
    phasor(phase) * transmission
}

fn formula(s: &Settings, grid: Grid) -> Result<Field, String> {
    let nm = grid.nm();
    let a = parse_field(&s.amplitude)?;
    let p = parse_field(&s.phase)?;
    let mut v = Vec::with_capacity(grid.size());
    for i in 0..grid.size() {
        let [x, y] = grid.xy(i);
        let amplitude = a.at(x, y, nm);
        let phase = p.at(x, y, nm);
        if !amplitude.is_finite() || !(0.0..=1e6).contains(&amplitude) || !phase.is_finite() {
            return Err(format!(
                "Check the source formula at ({x:.4},{y:.4}) mm. Amplitude must be finite and nonnegative."
            ));
        }
        v.push(C::from_polar(amplitude, phase));
    }
    Field::from_samples(grid, v)
}

pub(super) fn object(
    s: &Settings,
    assets: &Assets,
    nm: f64,
    band: Option<usize>,
    cancel: &AtomicBool,
) -> Result<Field, String> {
    let g = s.grid(nm)?;
    if s.input == Input::AnalyzerSlide {
        return emitter::slide(s, assets, g, band);
    }
    if s.input == Input::StokesEmitter {
        return Err("A Stokes emitter has no single complex amplitude.".into());
    }
    if s.input.photo() {
        return slide(s, assets, g, band, cancel);
    }
    if s.input == Input::Complex {
        let field = assets
            .complex
            .as_deref()
            .ok_or("Open a complex field first.")?;
        if field.grid() != g {
            return Err(
                "Imported sampling has changed. Restore the field grid to continue.".into(),
            );
        }
        let (sin, cos) = s.analyzer.to_radians().sin_cos();
        return Field::from_samples(g, field.samples().map(|[a, b]| a * cos + b * sin).collect());
    }
    let grid = Grid::new(s.samples, g.pitch_mm(), nm)?;
    let obj = if s.input == Input::Formula {
        formula(s, grid)?
    } else {
        Field::generate(grid, |x, y| chart(x / s.width_mm, y / s.width_mm))
    };
    if grid == g {
        Ok(obj)
    } else {
        obj.resize_window(g.side())
    }
}
