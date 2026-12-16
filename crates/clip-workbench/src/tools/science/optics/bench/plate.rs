//! Trace one vertical section and reuse its energy transfer for every column.
//! The bench models cylindrical optics, invariant along the horizontal axis.
use super::trace::{End, Kind, Part, propagate};
use egui::ecolor::{gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
use image::RgbaImage;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Quality {
    Live,
    Full,
}

impl Quality {
    // Keep the sample counts divisible by eight for subpixel stratification.
    // Glass traces three separate paths and needs a smaller preview budget.
    fn budget(self, glass: bool) -> (f64, f64, usize) {
        match self {
            Self::Full => (960., 640., 896),
            Self::Live if glass => (320., 216., 56),
            Self::Live => (384., 256., 112),
        }
    }
}

pub(super) const RGB: [f64; 3] = [656.3, 546.1, 486.1];

pub(super) struct Exposure {
    pub pixels: RgbaImage,
    pub height_ratio: f32,
    pub fraction: f32,
}

struct Impulse {
    weights: Vec<[u16; 3]>,
    touched: Vec<usize>,
}

impl Impulse {
    // Stratification in slope gives uniform illumination on an untilted
    // parallel pupil. At 2f every accepted slope reaches the same plate row.
    fn sample(&mut self, scene: &[Part], row: f64, single: Option<f64>, samples: usize) {
        let source = scene[0];
        let slope = source.photo_slope();
        for i in 0..samples {
            let t = (i as f64 + 0.5) * 2. / samples as f64 - 1.;
            // Distribute samples across the height of the emitting pixel so a
            // magnified sharp image does not resolve into isolated scan lines.
            let subrow = ((i % 8) as f64 - 3.5) / (4. * self.weights.len() as f64);
            let ray = source.photo_ray(row + subrow, t * slope);
            if let Some(nm) = single {
                self.record(propagate(scene, ray, nm, |_, _| {}), None);
            } else {
                for (c, nm) in RGB.into_iter().enumerate() {
                    self.record(propagate(scene, ray, nm, |_, _| {}), Some(c));
                }
            }
        }
    }

    fn record(&mut self, end: Option<End>, channel: Option<usize>) {
        let Some(End::Plate(y)) = end else { return };
        let n = self.weights.len();
        let bin = (((y + 1.) * 0.5 * n as f64) as usize).min(n - 1);
        let weights = &mut self.weights[bin];
        if *weights == [0; 3] {
            self.touched.push(bin);
        }
        match channel {
            Some(c) => weights[c] += 1,
            None => weights.iter_mut().for_each(|w| *w += 1),
        }
    }
}

pub(super) fn expose(
    scene: &[Part],
    single: Option<f64>,
    photo: &RgbaImage,
    quality: Quality,
    cancel: &AtomicBool,
) -> Option<Exposure> {
    let plate = scene.iter().find(|p| p.kind == Kind::Plate)?;
    let glass = scene
        .iter()
        .any(|p| matches!(p.kind, Kind::Thick | Kind::Prism));
    let single = if glass { single } else { Some(RGB[1]) };
    let (width, height, samples) = quality.budget(glass);
    let scale = (width / photo.width() as f64)
        .min(height / photo.height() as f64)
        .min(1.);
    let w = (photo.width() as f64 * scale).round().max(1.) as u32;
    let h = (photo.height() as f64 * scale).round().max(1.) as u32;
    let small;
    let photo = if scale < 1. {
        small = image::imageops::thumbnail(photo, w, h);
        &small
    } else {
        photo
    };
    let mut impulse = Impulse {
        weights: vec![[0; 3]; h as usize],
        touched: Vec::new(),
    };
    let mut light = vec![[0_f32; 3]; w as usize * h as usize];
    let mut total = 0_u64;
    // Reference exposure for the default 58 mm pupil at 140 mm.
    let gain = (scene[0].half / plate.half * 2. * scene[0].photo_slope() * 140. / 58.) as f32
        / samples as f32;
    let mut line = Vec::with_capacity(w as usize);
    for (y, pixels) in photo.rows().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let row = (y as f64 + 0.5) * 2. / h as f64 - 1.;
        impulse.sample(scene, row, single, samples);
        line.clear();
        line.extend(pixels.map(|p| {
            let [r, g, b, a] = p.0;
            [r, g, b].map(|c| linear_f32_from_gamma_u8(c) * (a as f32 / 255.))
        }));
        for dest in impulse.touched.drain(..) {
            let hits = std::mem::take(&mut impulse.weights[dest]);
            total += hits.iter().copied().map(u64::from).sum::<u64>();
            let weight = hits.map(|n| n as f32 * gain);
            let start = dest * w as usize;
            for (out, src) in light[start..].iter_mut().zip(&line) {
                for c in 0..3 {
                    out[c] += src[c] * weight[c];
                }
            }
        }
    }
    let mut pixels = RgbaImage::new(w, h);
    for (p, rgb) in pixels.pixels_mut().zip(light) {
        let [r, g, b] = rgb.map(gamma_u8_from_linear_f32);
        p.0 = [r, g, b, 255];
    }
    Some(Exposure {
        pixels,
        height_ratio: (plate.half / scene[0].half) as f32,
        fraction: total as f32 / (h as usize * samples * 3) as f32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::science::optics::bench::Bench;
    use image::Rgba;

    fn capture(scene: &[Part], source: &RgbaImage) -> Exposure {
        expose(scene, None, source, Quality::Full, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn two_focal_lengths_flip_every_column_at_unity_magnification() {
        let source = RgbaImage::from_fn(7, 64, |x, y| {
            Rgba([(x * 32) as u8, (y * 4) as u8, 179, 255])
        });
        let image = capture(&Bench::default().scene, &source);
        assert_eq!(image.pixels, image::imageops::flip_vertical(&source));
        assert!((image.fraction - 464. / 896.).abs() < 0.001);
    }

    #[test]
    fn live_frame_preserves_focus_orientation_and_exposure() {
        let source = RgbaImage::from_fn(512, 384, |_, y| {
            Rgba([if y < 192 { 200 } else { 50 }, 0, 0, 255])
        });
        let live = expose(
            &Bench::default().scene,
            None,
            &source,
            Quality::Live,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(live.pixels.dimensions(), (341, 256));
        assert!((live.fraction - 464. / 896.).abs() < 0.001);
        for y in 0..256 {
            let expected = if y < 128 { 50 } else { 200 };
            assert!(live.pixels[(100, y)][0].abs_diff(expected) <= 2);
        }
    }

    #[test]
    fn moving_plate_blurs_a_line_and_stopping_down_reduces_its_width() {
        let source = RgbaImage::from_fn(1, 101, |_, y| {
            Rgba([if y == 50 { 255 } else { 0 }, 0, 0, 255])
        });
        let mut scene = Bench::default().scene;
        let width = |frame: &Exposure| frame.pixels.pixels().filter(|p| p[0] != 0).count();
        assert_eq!(width(&capture(&scene, &source)), 1);
        scene[2].pos.x -= 35.;
        let blurred = capture(&scene, &source);
        assert!(width(&blurred) > 20);
        scene.push(Part::new(Kind::Stop, 159.));
        let stopped = capture(&scene, &source);
        assert!(width(&stopped) < width(&blurred));
        assert!(stopped.fraction < blurred.fraction);
    }

    #[test]
    fn dispersive_glass_separates_colors_only_in_rgb_mode() {
        let mut scene = Bench::default().scene;
        scene[1] = Part::new(Kind::Thick, 150.);
        scene[1].glass = 1;
        let stripe = RgbaImage::from_fn(1, 101, |_, y| {
            Rgba(if (40..60).contains(&y) {
                [255; 4]
            } else {
                [0, 0, 0, 255]
            })
        });
        let rgb = capture(&scene, &stripe);
        assert!(rgb.pixels.pixels().any(|p| p[0] != p[2]));
        let mono = expose(
            &scene,
            Some(546.1),
            &stripe,
            Quality::Full,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(mono.fraction > 0.);
        assert!(mono.pixels.pixels().all(|p| p[0] == p[1] && p[1] == p[2]));
    }

    #[test]
    fn missed_detector_and_cancelled_jobs_do_not_produce_false_images() {
        let source = RgbaImage::from_pixel(3, 13, Rgba([255; 4]));
        let mut scene = Bench::default().scene;
        scene[2].pos.x = 10.;
        let dark = capture(&scene, &source);
        assert_eq!(dark.fraction, 0.);
        assert!(dark.pixels.pixels().all(|p| p.0 == [0, 0, 0, 255]));
        assert!(expose(&scene, None, &source, Quality::Full, &AtomicBool::new(true)).is_none());
        scene.pop();
        assert!(
            expose(
                &scene,
                None,
                &source,
                Quality::Full,
                &AtomicBool::new(false)
            )
            .is_none()
        );
    }
}
