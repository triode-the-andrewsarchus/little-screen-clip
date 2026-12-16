//! Trace one vertical section and reuse its energy transfer for every column.
//! The bench models cylindrical optics, invariant along the horizontal axis.
use super::capture::solve::{Map, Pixel};
use super::trace::{Emission, End, Kind, Part, Path, propagate};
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

type Energy = [f32; 3];
type Masks = Vec<(usize, bool)>;

struct Impulse {
    weights: Vec<Energy>,
    touched: Vec<usize>,
    masked: std::collections::HashMap<(usize, Masks), Energy>,
    received: f64,
}
fn bin(y: f64, n: usize) -> usize {
    (((y + 1.) * 0.5 * n as f64) as usize).min(n - 1)
}
impl Impulse {
    fn record(&mut self, end: End, path: &Path, c: Option<usize>) {
        let End::Plate(y) = end else { return };
        let n = self.weights.len();
        let dest = bin(y, n);
        let w = if path.slides.is_empty() {
            let w = &mut self.weights[dest];
            if *w == [0.; 3] {
                self.touched.push(dest);
            }
            w
        } else {
            let masks = path
                .slides
                .iter()
                .map(|&(h, neg)| (bin(h, n), neg))
                .collect();
            self.masked.entry((dest, masks)).or_default()
        };
        let i = path.light.i as f32;
        match c {
            Some(c) => w[c] += i,
            None => w.iter_mut().for_each(|v| *v += i),
        }
        self.received += if c.is_some() { 1. } else { 3. };
    }
    fn sample(&mut self, setup: &Setup<'_>, row: f64) {
        let source = setup.source;
        for i in 0..setup.samples {
            let t = (i as f64 + 0.5) * 2. / setup.samples as f64 - 1.;
            let subrow = ((i % 8) as f64 - 3.5) / (4. * self.weights.len() as f64);
            let ray = match source.emission {
                Emission::Photo => source.photo_ray(row + subrow, t * source.photo_slope()),
                Emission::Point => {
                    source.launch((row + t / self.weights.len() as f64).clamp(-1., 1.))
                }
                _ => source.launch(row),
            };
            let mut send = |nm, c| {
                propagate(
                    setup.scene,
                    Path::launch(source, ray, row, nm),
                    nm,
                    |_, _, _| {},
                    |end, path| self.record(end, path, c),
                );
            };
            if let Some(nm) = setup.single {
                send(nm, None);
            } else {
                for (c, nm) in RGB.into_iter().enumerate() {
                    send(nm, Some(c));
                }
            }
        }
    }
}
#[derive(Clone, Copy)]
struct Setup<'a> {
    source: &'a Part,
    scene: &'a [Part],
    samples: usize,
    single: Option<f64>,
    gain: f32,
}
#[derive(Clone, Copy)]
enum Component {
    Ordinary,
    Highlights(bool),
    Measured(usize),
}
struct Film {
    measured: Option<Vec<Pixel>>,
    width: usize,
    image: Vec<Energy>,
    negative: Vec<Energy>,
    out: Vec<Energy>,
}
impl Film {
    fn new(photo: &RgbaImage, map: Option<&Map>) -> Self {
        let mut image = Vec::new();
        let mut negative = Vec::new();
        for p in photo.pixels() {
            let [r, g, b, a] = p.0;
            let linear = |c| linear_f32_from_gamma_u8(c) * (a as f32 / 255.);
            image.push([r, g, b].map(linear));
            negative.push([r, g, b].map(|v| linear(255 - v)));
        }
        Self {
            measured: map.map(|m| m.reduced(photo.width(), photo.height())),
            width: photo.width() as usize,
            out: vec![[0.; 3]; image.len()],
            image,
            negative,
        }
    }
    fn new_white(h: usize) -> Self {
        Self {
            measured: None,
            width: 1,
            image: vec![[1.; 3]; h],
            negative: vec![[1.; 3]; h],
            out: vec![[0.; 3]; h],
        }
    }
    fn row(&self, y: usize, neg: bool) -> &[Energy] {
        let data = if neg { &self.negative } else { &self.image };
        &data[y * self.width..][..self.width]
    }
    fn accumulate(&mut self, dest: usize, line: &[Energy], weights: Energy) {
        for (pixel, src) in self.out[dest * self.width..].iter_mut().zip(line) {
            for c in 0..3 {
                pixel[c] += src[c] * weights[c];
            }
        }
    }
    fn project(&mut self, setup: Setup<'_>, cancel: &AtomicBool) -> Option<f64> {
        if self.measured.is_some() && setup.source.emission == Emission::Photo {
            return self.measured_pass(setup, cancel);
        }
        if !setup.source.light.highlights
            || setup.source.emission != Emission::Photo
            || setup.source.light.degree == 0.
        {
            return self.pass(setup, Component::Ordinary, cancel);
        }
        // A Stokes transfer is linear, so two endpoint exposures suffice for
        // every pixel's mixture of diffuse and polarized emission.
        let mut diffuse = setup.source.clone();
        diffuse.light.degree = 0.;
        let a = self.pass(
            Setup {
                source: &diffuse,
                ..setup
            },
            Component::Highlights(false),
            cancel,
        )?;
        let b = self.pass(setup, Component::Highlights(true), cancel)?;
        Some((a + b) / 2.)
    }
    // Incoherent Stokes transport is linear. Trace three physical basis states
    // per row, then combine their responses per pixel using signed coefficients.
    // (I,Q,U,0) = (I-Q-U) unpolarized + Q horizontal + U diagonal.
    fn measured_pass(&mut self, setup: Setup<'_>, cancel: &AtomicBool) -> Option<f64> {
        let mut source = setup.source.clone();
        source.light.gradient = 0.;
        source.light.ellipticity = 0.;
        let mut received = 0.;
        for (k, (degree, axis)) in [(0., 0.), (1., 0.), (1., 45.)].into_iter().enumerate() {
            source.light.degree = degree;
            source.light.axis = axis;
            let ratio = self.pass(
                Setup {
                    source: &source,
                    ..setup
                },
                Component::Measured(k),
                cancel,
            )?;
            if k == 0 {
                received = ratio;
            }
        }
        Some(received)
    }
    // Reuse the white line for a point or parallel backlight.
    fn illuminate(&self, line: &mut [Energy], source: &Part, y: usize, component: Component) {
        if source.emission != Emission::Photo {
            return;
        }
        line.copy_from_slice(self.row(y, source.negative));
        if let (Component::Measured(k), Some(map)) = (component, &self.measured) {
            for (color, p) in line.iter_mut().zip(&map[y * self.width..]) {
                *color = std::array::from_fn(|c| {
                    if source.negative && p.i[c] < 1e-7 {
                        // An originally black pixel inverts to unpolarized white.
                        return if k == 0 { color[c] } else { 0. };
                    }
                    let gain = if source.negative {
                        color[c] / p.i[c]
                    } else {
                        1.
                    };
                    gain * match k {
                        0 => p.i[c] - p.q[c] - p.u[c],
                        1 => p.q[c],
                        _ => p.u[c],
                    }
                });
            }
        } else if let Component::Highlights(pol) = component {
            for rgb in line {
                let [r, g, b] = *rgb;
                let luminance = (0.2126 * r + 0.7152 * g + 0.0722 * b).sqrt();
                *rgb = rgb.map(|c| c * if pol { luminance } else { 1. - luminance });
            }
        }
    }
    fn pass(&mut self, setup: Setup<'_>, component: Component, cancel: &AtomicBool) -> Option<f64> {
        let h = self.out.len() / self.width;
        let mut impulse = Impulse {
            weights: vec![[0.; 3]; h],
            touched: Vec::new(),
            masked: Default::default(),
            received: 0.,
        };
        let mut line = vec![[1.; 3]; self.width];
        let mut filtered = line.clone();
        let single_ray = setup.source.emission == Emission::SingleRay;
        let rows = if single_ray { 1 } else { h };
        for y in 0..rows {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let row = if single_ray {
                0.
            } else {
                (y as f64 + 0.5) * 2. / h as f64 - 1.
            };
            impulse.sample(&setup, row);
            self.illuminate(&mut line, setup.source, y, component);
            for dest in impulse.touched.drain(..) {
                let weights = std::mem::take(&mut impulse.weights[dest]);
                if single_ray {
                    for (k, w) in [
                        (dest.saturating_sub(1), 0.25),
                        (dest, 0.5),
                        ((dest + 1).min(h - 1), 0.25),
                    ] {
                        self.accumulate(k, &line, weights.map(|v| v * setup.gain * w));
                    }
                } else {
                    self.accumulate(dest, &line, weights.map(|w| w * setup.gain));
                }
            }
            for ((dest, masks), weights) in impulse.masked.drain() {
                filtered.copy_from_slice(&line);
                for (mask, neg) in masks {
                    for (pixel, m) in filtered.iter_mut().zip(self.row(mask, neg)) {
                        for c in 0..3 {
                            pixel[c] *= m[c];
                        }
                    }
                }
                if single_ray {
                    for (k, w) in [
                        (dest.saturating_sub(1), 0.25),
                        (dest, 0.5),
                        ((dest + 1).min(h - 1), 0.25),
                    ] {
                        self.accumulate(k, &filtered, weights.map(|v| v * setup.gain * w));
                    }
                } else {
                    self.accumulate(dest, &filtered, weights.map(|w| w * setup.gain));
                }
            }
        }
        Some(impulse.received / (rows * setup.samples * 3) as f64)
    }
}
pub(super) fn expose(
    scene: &[Part],
    single: Option<f64>,
    photo: &RgbaImage,
    map: Option<&Map>,
    quality: Quality,
    cancel: &AtomicBool,
) -> Option<Exposure> {
    let plate = scene.iter().find(|p| p.kind == Kind::Plate)?;
    let spectral = scene.iter().any(Part::dispersive);
    let single = single.or((!spectral).then_some(RGB[1]));
    let (width, height, samples) = quality.budget(single.is_none());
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
    let mut film = Film::new(photo, map);
    let mut total = 0.;
    let sources = scene.iter().filter(|p| p.kind == Kind::Source && !p.muted);
    let count = sources.clone().count();
    if count == 0 {
        return None;
    }
    for source in sources {
        let (samples, gain) = aux_or_photo_params(
            source,
            plate,
            scene.len(),
            count,
            samples,
            map.is_some(),
            quality,
        );
        total += film.project(
            Setup {
                source,
                scene,
                samples,
                single,
                gain,
            },
            cancel,
        )?;
    }
    let ref_source = scene
        .iter()
        .find(|p| p.kind == Kind::Source && p.emission == Emission::Photo)
        .or_else(|| scene.iter().find(|p| p.kind == Kind::Source))
        .unwrap_or(&scene[0]);
    let mut pixels = RgbaImage::new(w, h);
    for (p, rgb) in pixels.pixels_mut().zip(film.out) {
        let [r, g, b] = rgb.map(gamma_u8_from_linear_f32);
        p.0 = [r, g, b, 255];
    }
    Some(Exposure {
        pixels,
        height_ratio: (plate.half / ref_source.half) as f32,
        fraction: (total / count as f64) as f32,
    })
}

fn aux_or_photo_params(
    source: &Part,
    plate: &Part,
    scene_len: usize,
    source_count: usize,
    base_samples: usize,
    measured: bool,
    quality: Quality,
) -> (usize, f32) {
    match source.emission {
        Emission::Photo => {
            let samples = if quality == Quality::Live {
                (base_samples
                    / (source_count * scene_len.div_ceil(6) * if measured { 3 } else { 1 })
                    / 8)
                .max(1)
                    * 8
            } else {
                base_samples
            };
            // Reference exposure for the default 58 mm pupil at 140 mm.
            let aperture = 2. * source.photo_slope() * 140. / 58.;
            let gain =
                (source.half / plate.half * aperture / samples as f64 * plate.light.power) as f32;
            (samples, gain)
        }
        Emission::SingleRay => (1, (2.0 * plate.light.power) as f32),
        Emission::Point => {
            let samples = if quality == Quality::Live { 8 } else { 16 };
            let aperture = (source.half_angle / 45.0).clamp(0.25, 4.0);
            let gain =
                (source.half / plate.half * aperture / samples as f64 * plate.light.power) as f32;
            (samples, gain)
        }
        Emission::Collimated => {
            let gain = (source.half / plate.half * plate.light.power) as f32;
            (1, gain)
        }
    }
}

pub(super) fn bleed_aux_sources(
    scene: &[Part],
    single: Option<f64>,
    w: usize,
    h: usize,
    channels: &mut [(Vec<f32>, f32); 3],
    cancel: &AtomicBool,
) -> Option<()> {
    let Some(plate) = scene.iter().find(|p| p.kind == Kind::Plate) else {
        return Some(());
    };
    let aux: Vec<&Part> = scene
        .iter()
        .filter(|p| p.kind == Kind::Source && p.emission != Emission::Photo && !p.muted)
        .collect();
    if aux.is_empty() || w == 0 || h == 0 {
        return Some(());
    }
    let mut film = Film::new_white(h);
    for source in aux {
        let (samples, gain) =
            aux_or_photo_params(source, plate, scene.len(), 1, 1, false, Quality::Live);
        film.project(
            Setup {
                source,
                scene,
                samples,
                single,
                gain,
            },
            cancel,
        )?;
    }
    for y in 0..h {
        let bleed = film.out[y];
        if bleed == [0.; 3] {
            continue;
        }
        for c in 0..3 {
            let add = bleed[c];
            if add > 0. {
                let row = &mut channels[c].0[y * w..(y + 1) * w];
                for px in row {
                    *px += add;
                }
            }
        }
    }
    Some(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::science::optics::bench::Bench;
    use image::Rgba;

    fn capture(scene: &[Part], source: &RgbaImage) -> Exposure {
        expose(
            scene,
            None,
            source,
            None,
            Quality::Full,
            &AtomicBool::new(false),
        )
        .unwrap()
    }

    #[test]
    fn two_focal_lengths_flip_every_column_at_unity_magnification() {
        let source = RgbaImage::from_fn(7, 64, |x, y| {
            Rgba([(x * 32) as u8, (y * 4) as u8, 179, 255])
        });
        let image = capture(&Bench::default().project.scene, &source);
        assert_eq!(image.pixels, image::imageops::flip_vertical(&source));
        assert!((image.fraction - 464. / 896.).abs() < 0.001);
    }

    #[test]
    fn live_frame_preserves_focus_orientation_and_exposure() {
        let source = RgbaImage::from_fn(512, 384, |_, y| {
            Rgba([if y < 192 { 200 } else { 50 }, 0, 0, 255])
        });
        let live = expose(
            &Bench::default().project.scene,
            None,
            &source,
            None,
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
        let mut scene = Bench::default().project.scene;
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
        let mut scene = Bench::default().project.scene;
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
            None,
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
        let mut scene = Bench::default().project.scene;
        scene[2].pos.x = 10.;
        let dark = capture(&scene, &source);
        assert_eq!(dark.fraction, 0.);
        assert!(dark.pixels.pixels().all(|p| p.0 == [0, 0, 0, 255]));
        assert!(
            expose(
                &scene,
                None,
                &source,
                None,
                Quality::Full,
                &AtomicBool::new(true)
            )
            .is_none()
        );
        scene.pop();
        assert!(
            expose(
                &scene,
                None,
                &source,
                None,
                Quality::Full,
                &AtomicBool::new(false)
            )
            .is_none()
        );
    }
    #[test]
    fn reflected_copy_reaches_perpendicular_plate_at_full_power() {
        let mut scene = Bench::default().project.scene;
        scene.push(Part::new(Kind::CopyBeam, 230.));
        scene[3].half = 65.;
        let mut stop = Part::new(Kind::Stop, 159.999);
        stop.half = 29.;
        scene.push(stop);
        scene[2].pos = super::super::V::new(230., -70.);
        scene[2].angle = -90.;
        let white = RgbaImage::from_pixel(2, 16, Rgba([255; 4]));
        let copy = capture(&scene, &white);
        assert!(copy.pixels[(0, 8)][0] > 245);
        scene[3].kind = Kind::Splitter;
        let half = capture(&scene, &white);
        assert!((180..=193).contains(&half.pixels[(0, 8)][0]));
    }

    #[test]
    fn transmitted_negative_and_additive_sources() {
        let mut scene = vec![
            Part::new(Kind::Source, 0.),
            Part::new(Kind::Slide, 20.),
            Part::new(Kind::Plate, 40.),
        ];
        scene[1].half = 21.;
        let image = RgbaImage::from_pixel(1, 2, Rgba([200, 55, 0, 255]));
        assert_eq!(capture(&scene, &image).pixels, image);
        scene[1].negative = true;
        assert_eq!(
            capture(&scene, &image).pixels[(0, 0)].0,
            [55, 200, 255, 255]
        );
        scene.push(scene[0].clone());
        assert!(capture(&scene, &image).pixels[(0, 0)][0] > 70);
    }

    #[test]
    fn mixed_single_ray_and_point_lamp_bleed_onto_photo_plate() {
        let mut scene = Bench::default().project.scene;
        let dark_photo = RgbaImage::from_pixel(4, 24, Rgba([20, 20, 20, 255]));
        let baseline = capture(&scene, &dark_photo);

        let mut laser = Part::new(Kind::Source, 280.);
        laser.emission = Emission::SingleRay;
        laser.light.tint = [255, 30, 30];
        laser.light.power = 1.5;
        scene.push(laser);

        let mut lamp = Part::new(Kind::Source, 280.);
        lamp.emission = Emission::Point;
        lamp.pos.y = -20.;
        lamp.half_angle = 180.;
        lamp.light.tint = [30, 60, 255];
        lamp.light.power = 0.8;
        scene.push(lamp);

        let mixed = capture(&scene, &dark_photo);
        let center_y = mixed.pixels.height() / 2;
        assert!(mixed.pixels[(0, center_y)][0] > baseline.pixels[(0, center_y)][0] + 40);
        assert!(mixed.pixels[(0, 2)][2] > baseline.pixels[(0, 2)][2]);
    }

    #[test]
    fn single_ray_through_diffuser_illuminates_multiple_plate_rows() {
        let mut laser = Part::new(Kind::Source, 0.);
        laser.emission = Emission::SingleRay;
        laser.light.power = 2.;
        let mut diffuser = Part::new(Kind::Diffuser, 40.);
        diffuser.diffuser_spread = 28.;
        diffuser.diffuser_rays = 7;
        let plate = Part::new(Kind::Plate, 80.);
        let scene = [laser, diffuser, plate];
        let white = RgbaImage::from_pixel(2, 24, Rgba([255; 4]));
        let out = capture(&scene, &white);
        let lit_rows = (0..out.pixels.height())
            .filter(|&y| out.pixels[(0, y)][0] > 15)
            .count();
        assert!(lit_rows >= 5, "expected diffused rows >= 5, got {lit_rows}");
    }
}
