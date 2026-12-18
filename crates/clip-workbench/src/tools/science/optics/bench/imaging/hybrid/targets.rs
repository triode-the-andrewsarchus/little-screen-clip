//! Local isoplanatic comparison on the same virtual image sensor. Generate
//! irradiance at four times sensor sampling, apply the OTF and pixel aperture
//! there, then take every fourth sample. Keep a wide guard band for the FFT.
use super::{
    Sensor,
    measure::{Bundle, Focus},
};
use clip_optics::{
    C,
    field::{Field, Grid},
    hybrid::image::Kernel,
};
use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
use image::{Rgba, RgbaImage};
use std::{
    f64::consts::TAU,
    sync::atomic::{AtomicBool, Ordering},
};

const FACTOR: usize = 4;
const PATCH: usize = 96;
const SIDE: usize = 512;

/// Linear frequency sweep from 0.04 to 0.85 cycles per sensor pixel.
fn target(x: f64, y: f64) -> f64 {
    let t = x + PATCH as f64 * 0.5;
    let argument = 0.04 * t + 0.5 * 0.81 * t * t / PATCH as f64;
    if y < -12. {
        return 0.5 + 0.46 * (TAU * argument).cos();
    }
    if y < 16. {
        return if x < 0.18 * y { 0.03 } else { 0.95 };
    }
    let r = (x * x + (y - 32.).powi(2)).sqrt();
    0.5 + 0.45 * (TAU * (0.022 * r * r)).cos()
}

fn scene(img: &RgbaImage, x: f64, y: f64) -> f64 {
    let coord =
        |offset: f64, n: u32| (n as f64 * 0.5 + 2. * offset).clamp(0., (n - 1) as f64) as u32;
    let [r, g, b, a] = img[(coord(x, img.width()), coord(y, img.height()))].0;
    let [r, g, b] = [r, g, b].map(linear_f32_from_gamma_u8);
    f64::from((0.2126 * r + 0.7152 * g + 0.0722 * b) * a as f32 / 255.)
}

fn capture(object: &Field, kernel: Kernel, cancel: &AtomicBool) -> Result<RgbaImage, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let mut detector = object.clone();
    kernel.apply(&mut detector)?;
    let at = |k: u32| SIDE / 2 + FACTOR * k as usize - FACTOR * PATCH / 2;
    Ok(RgbaImage::from_fn(PATCH as u32, PATCH as u32, |x, y| {
        let i = detector.samples()[at(y) * SIDE + at(x)].re;
        let v = gamma_u8_from_linear_f32(i.max(0.) as f32);
        Rgba([v, v, v, 255])
    }))
}

pub(super) fn compare(
    b: &Bundle,
    f: &Focus,
    s: Sensor,
    photo: Option<&RgbaImage>,
    cancel: &AtomicBool,
) -> Result<[RgbaImage; 3], String> {
    let grid = Grid::new(SIDE, s.pitch_mm / FACTOR as f64, b.key.nm)?;
    let object = Field::generate(grid, |x, y| {
        let (x, y) = (x / s.pitch_mm, y / s.pitch_mm);
        let value = photo.map_or_else(|| target(x, y), |p| scene(p, x, y));
        C::from(value)
    });
    let geo = b.pupil.geometric(f.z_mm, grid);
    if geo.contained < 0.99 {
        return Err("The geometric spot extends beyond the comparison image. Increase pixel pitch or refocus.".into());
    }
    let width = s.width_mm();
    let geometric = capture(&object, Kernel::geometric(&geo, width)?, cancel)?;
    let clear = capture(&object, Kernel::diffraction(grid, &b.ideal, width), cancel)?;
    let actual = capture(&object, Kernel::diffraction(grid, &f.wave, width), cancel)?;
    Ok([geometric, clear, actual])
}
