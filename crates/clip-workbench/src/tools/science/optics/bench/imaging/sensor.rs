//! Sensor response is applied to the linear optical plate before display
//! encoding. A full frame may be decimated, while a crop uses native pitch.
use super::super::controls::{reset_field, reset_slider};
use super::super::{
    detector::{Footprint, Query},
    plate::Exposure,
};
use egui::Ui;
use image::Rgb32FImage;
use rand::{Rng, SeedableRng, rngs::StdRng};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Pattern {
    Rggb,
    Bggr,
    Grbg,
    Gbrg,
    Mono,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
enum Stage {
    Mosaic,
    Raw,
    Linear,
    Output,
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(in super::super) struct Camera {
    pub active: bool,
    size: [f64; 2],
    pub(super) pitch: f64,
    native: bool,
    position: [f64; 2],
    pattern: Pattern,
    stage: Stage,
    edge: bool,
    lowpass: f64,
    ev: f64,
    well: f64,
    shot: bool,
    read: f64,
    bits: usize,
    seed: u64,
    wb: [f64; 3],
    matrix: [[f64; 3]; 3],
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            active: false,
            size: [36., 24.],
            pitch: 6.,
            native: false,
            position: [0.5; 2],
            pattern: Pattern::Rggb,
            stage: Stage::Output,
            edge: true,
            lowpass: 0.5,
            ev: 0.,
            well: 24000.,
            shot: true,
            read: 3.,
            bits: 12,
            seed: 7,
            wb: [1.; 3],
            matrix: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        }
    }
}
fn stage_enables(stage: Stage, pattern: Pattern) -> (bool, bool) {
    if pattern == Pattern::Mono {
        return (false, false);
    }
    match stage {
        Stage::Raw | Stage::Mosaic => (false, false),
        Stage::Linear => (true, false),
        Stage::Output => (true, true),
    }
}

impl Camera {
    pub fn valid(&self) -> bool {
        self.size.iter().all(|v| (1.0..=100.).contains(v))
            && (0.5..=100.).contains(&self.pitch)
            && self.position.iter().all(|v| (0.0..=1.).contains(v))
            && (0.0..=2.).contains(&self.lowpass)
            && self.ev.abs() <= 12.
            && (100.0..=200000.).contains(&self.well)
            && (0.0..=1000.).contains(&self.read)
            && (4..=16).contains(&self.bits)
            && self.wb.iter().all(|v| (0.1..=8.).contains(v))
            && self.matrix.iter().flatten().all(|v| v.abs() <= 4.)
    }
    fn dimensions(&self) -> [u32; 2] {
        self.size.map(|s| (s * 1000. / self.pitch).round() as u32)
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.active, "Simulate sensor");
        if !self.active {
            ui.weak("Raw continuous radiance active. Enable to simulate pixel pitch, noise, Bayer mosaic, and ADC.");
            return;
        }
        egui::CollapsingHeader::new("Geometry & pitch")
            .id_salt("sensor_geometry")
            .default_open(true)
            .show(ui, |ui| self.geometry(ui));
        egui::CollapsingHeader::new("Electronics & ADC")
            .id_salt("sensor_electronics")
            .default_open(true)
            .show(ui, |ui| self.electronics(ui));
        egui::CollapsingHeader::new("Color & development")
            .id_salt("sensor_development")
            .default_open(true)
            .show(ui, |ui| self.development(ui));
    }
    fn geometry(&mut self, ui: &mut Ui) {
        let d = Self::default();
        ui.horizontal_wrapped(|ui| {
            for (label, size) in [
                ("35 mm", [36., 24.]),
                ("APS-C", [23.5, 15.6]),
                ("4/3", [17.3, 13.]),
                ("1″", [13.2, 8.8]),
            ] {
                ui.selectable_value(&mut self.size, size, label);
            }
        });
        reset_field(
            ui,
            "Width",
            &mut self.size[0],
            d.size[0],
            1.0..=100.,
            " mm",
            0.1,
        );
        reset_field(
            ui,
            "Height",
            &mut self.size[1],
            d.size[1],
            1.0..=100.,
            " mm",
            0.1,
        );
        reset_field(
            ui,
            "Pixel pitch",
            &mut self.pitch,
            d.pitch,
            0.5..=100.,
            " µm",
            0.1,
        );
        let [w, h] = self.dimensions();
        ui.weak(format!(
            "{w} × {h}   ·   Nyquist {:.1} lp/mm",
            500. / self.pitch
        ));
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.native, false, "Fit sensor");
            ui.selectable_value(&mut self.native, true, "Native crop");
        });
        if self.native {
            for ((axis, x), def) in ["Crop X", "Crop Y"]
                .into_iter()
                .zip(&mut self.position)
                .zip(d.position)
            {
                reset_slider(ui, x, def, 0.0..=1., axis);
            }
        } else {
            ui.weak("Fit groups sites. Use a native crop to inspect noise and mosaic detail.");
        }
    }
    fn electronics(&mut self, ui: &mut Ui) {
        let d = Self::default();
        ui.strong("Color filter array");
        ui.horizontal_wrapped(|ui| {
            for (label, pattern) in [
                ("RGGB", Pattern::Rggb),
                ("BGGR", Pattern::Bggr),
                ("GRBG", Pattern::Grbg),
                ("GBRG", Pattern::Gbrg),
                ("Mono", Pattern::Mono),
            ] {
                ui.selectable_value(&mut self.pattern, pattern, label);
            }
        });
        reset_field(
            ui,
            "Optical low-pass",
            &mut self.lowpass,
            d.lowpass,
            0.0..=2.,
            " px",
            0.01,
        );
        reset_field(ui, "Exposure", &mut self.ev, d.ev, -12.0..=12., " EV", 0.1);
        reset_field(
            ui,
            "Full well",
            &mut self.well,
            d.well,
            100.0..=200000.,
            " e⁻",
            100.,
        );
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.shot, "Shot noise");
            super::super::controls::reset_drag(ui, "Seed", &mut self.seed, d.seed, |v| v);
        });
        reset_field(
            ui,
            "Read noise",
            &mut self.read,
            d.read,
            0.0..=1000.,
            " e⁻",
            0.1,
        );
        reset_slider(ui, &mut self.bits, d.bits, 4..=16, "ADC bits");
        let ratio = (self.well / self.read.max(0.1)).max(1.0);
        ui.weak(format!(
            "Dynamic range  {:.1} stops · {:.1} dB",
            ratio.log2(),
            20. * ratio.log10()
        ));
    }
    fn development(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (label, stage) in [
                ("Raw", Stage::Raw),
                ("Mosaic", Stage::Mosaic),
                ("Linear", Stage::Linear),
                ("Output", Stage::Output),
            ] {
                ui.selectable_value(&mut self.stage, stage, label);
            }
        });
        let (demosaic_on, color_on) = stage_enables(self.stage, self.pattern);
        if self.pattern != Pattern::Mono {
            ui.add_enabled_ui(demosaic_on, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.edge, false, "Bilinear");
                    ui.selectable_value(&mut self.edge, true, "Edge-aware");
                });
            });
            ui.add_enabled_ui(color_on, |ui| {
                ui.horizontal(|ui| {
                    ui.label("White balance");
                    if (self.wb != [1.; 3] || self.matrix != Self::default().matrix)
                        && ui.button("Reset color").clicked()
                    {
                        self.wb = [1.; 3];
                        self.matrix = Self::default().matrix;
                    }
                });
                ui.horizontal(|ui| {
                    for (ch, v) in ["R", "G", "B"].into_iter().zip(&mut self.wb) {
                        super::super::controls::reset_drag(ui, ch, v, 1.0, |dv| {
                            dv.range(0.1..=8.).speed(0.01).fixed_decimals(2)
                        });
                    }
                });
                ui.collapsing("Color matrix", |ui| {
                    for row in &mut self.matrix {
                        ui.horizontal(|ui| {
                            for v in row {
                                ui.add(
                                    egui::DragValue::new(v)
                                        .range(-4.0..=4.)
                                        .speed(0.01)
                                        .fixed_decimals(3),
                                );
                            }
                        });
                    }
                });
            });
        }
    }
    fn channel(&self, x: usize, y: usize) -> usize {
        let pattern = match self.pattern {
            Pattern::Rggb => [0, 1, 1, 2],
            Pattern::Bggr => [2, 1, 1, 0],
            Pattern::Grbg => [1, 0, 2, 1],
            Pattern::Gbrg => [1, 2, 0, 1],
            Pattern::Mono => [1; 4],
        };
        pattern[(x & 1) + 2 * (y & 1)]
    }
}

pub(super) struct Plate<'a> {
    pub progress: &'a super::super::plate::Progress,
    pub channels: &'a [(Vec<f32>, f32)],
    pub w: usize,
    pub h: usize,
    pub mm: [f64; 2],
}
#[derive(Clone, Copy)]
pub(in super::super) struct SensorGrid {
    pub size: [usize; 2],
    bin: f64,
    offset: [f64; 2],
    pitch_mm: f64,
    radius: f64,
}

impl SensorGrid {
    fn position(self, x: usize, y: usize) -> [f64; 2] {
        std::array::from_fn(|i| {
            (([x, y][i] as f64 + 0.5) * self.bin + self.offset[i]) * self.pitch_mm
        })
    }

    pub fn visit_taps(
        self,
        [x, y]: [usize; 2],
        mm: [f64; 2],
        [w, h]: [usize; 2],
        mut visit: impl FnMut(usize, usize, f32),
    ) {
        let [u, v] = self.position(x, y);
        photosite(u, v, self.radius, |a, b, weight| {
            if let Some([(l, r, fx), (t, d, fy)]) = interpolation(a, b, mm, w, h) {
                for (i, wi) in [(l, 1. - fx), (r, fx)] {
                    for (j, wj) in [(t, 1. - fy), (d, fy)] {
                        visit(i, j, weight * wi * wj);
                    }
                }
            }
        });
    }
}

// Use identical quadrature points for exposure and detector replay.
fn photosite(x: f64, y: f64, r: f64, mut visit: impl FnMut(f64, f64, f32)) {
    if r < 1e-10 {
        visit(x, y, 1.);
    } else {
        for a in [x - r, x + r] {
            for b in [y - r, y + r] {
                visit(a, b, 0.25);
            }
        }
    }
}

fn interpolation(
    x: f64,
    y: f64,
    mm: [f64; 2],
    w: usize,
    h: usize,
) -> Option<[(usize, usize, f32); 2]> {
    let coord = |p: f64, d: f64, n: usize| {
        let t = (p / d + 0.5) * n as f64 - 0.5;
        if t < -0.5 || t >= n as f64 - 0.5 {
            return None;
        }
        let t = t.max(0.);
        let i = t as usize;
        Some((i, (i + 1).min(n - 1), t.fract() as f32))
    };
    Some([coord(x, mm[0], w)?, coord(y, mm[1], h)?])
}

impl Plate<'_> {
    fn sample(&self, x: f64, y: f64, c: usize) -> f32 {
        let Some([(l, r, fx), (t, b, fy)]) = interpolation(x, y, self.mm, self.w, self.h) else {
            return 0.;
        };
        let p = &self.channels[c].0;
        let line = |j: usize| p[j * self.w + l] * (1. - fx) + p[j * self.w + r] * fx;
        line(t) * (1. - fy) + line(b) * fy
    }
    fn filtered(&self, x: f64, y: f64, c: usize, r: f64) -> f32 {
        let mut value = 0.;
        photosite(x, y, r, |u, v, w| value += w * self.sample(u, v, c));
        value
    }
}

pub(in super::super) fn gaussian(rng: &mut impl Rng) -> f64 {
    (-2. * (1. - rng.random::<f64>()).ln()).sqrt()
        * (std::f64::consts::TAU * rng.random::<f64>()).cos()
}
pub(in super::super) fn shot_noise(mean: f64, rng: &mut StdRng) -> f64 {
    if mean > 40. {
        return (mean + gaussian(rng) * mean.sqrt()).max(0.);
    }
    let threshold = (-mean).exp();
    let mut n = 0;
    let mut p = rng.random::<f64>();
    while p > threshold {
        p *= rng.random::<f64>();
        n += 1;
    }
    f64::from(n)
}
struct Raw<'a> {
    camera: &'a Camera,
    w: usize,
    h: usize,
    data: Vec<f32>,
}
impl Raw<'_> {
    fn color(&self, x: usize, y: usize) -> [f32; 3] {
        let camera = self.camera;
        let value = self.data[y * self.w + x];
        let c = camera.channel(x, y);
        if camera.stage == Stage::Raw || camera.pattern == Pattern::Mono {
            return [value; 3];
        }
        if camera.stage == Stage::Mosaic {
            let mut pixel = [0.; 3];
            pixel[c] = value;
            return pixel;
        }
        let mut rgb = [0.; 3];
        let mut weights = [0_f32; 3];
        for j in y.saturating_sub(1)..=(y + 1).min(self.h - 1) {
            for i in x.saturating_sub(1)..=(x + 1).min(self.w - 1) {
                let k = camera.channel(i, j);
                rgb[k] += self.data[j * self.w + i];
                weights[k] += 1.;
            }
        }
        for k in 0..3 {
            rgb[k] /= weights[k].max(1_f32);
        }
        rgb[c] = value;
        if camera.edge && c != 1 && x > 0 && y > 0 && x + 1 < self.w && y + 1 < self.h {
            let i = y * self.w + x;
            let (l, r, t, b) = (
                self.data[i - 1],
                self.data[i + 1],
                self.data[i - self.w],
                self.data[i + self.w],
            );
            let a = (l - r).abs() + 0.00001;
            let d = (t - b).abs() + 0.00001;
            rgb[1] = 0.5 * ((l + r) * d + (t + b) * a) / (a + d);
        }
        if camera.stage == Stage::Linear {
            return rgb;
        }
        camera.matrix.map(|row| {
            (0..3)
                .map(|i| rgb[i] * (camera.wb[i] * row[i]) as f32)
                .sum()
        })
    }
}
impl Camera {
    fn digital(&self, radiance: f32, bin: f64, rng: &mut StdRng) -> f32 {
        let expected = (radiance.max(0.) as f64 * self.ev.exp2() * self.well * bin * bin)
            .min(self.well * bin * bin * 10.);
        let electrons = if self.shot {
            shot_noise(expected, rng)
        } else {
            expected
        };
        let noisy = electrons.min(self.well * bin * bin) + gaussian(rng) * self.read * bin;
        let levels = ((1_u32 << self.bits) - 1) as f64;
        ((noisy / (self.well * bin * bin)).clamp(0., 1.) * levels).round() as f32 / levels as f32
    }
    pub(in super::super) fn grid(&self, limit: usize) -> SensorGrid {
        let [nx, ny] = self.dimensions().map(|n| n as usize);
        let bin = if self.native {
            1.
        } else {
            (nx.max(ny) as f64 / limit as f64).max(1.)
        };
        let size = |n: usize| ((n as f64 / bin).round() as usize).clamp(2, limit);
        let (w, h) = (size(nx), size(ny));
        let offset = std::array::from_fn(|i| {
            let n = [nx, ny][i];
            let start = if self.native {
                ((n - [w, h][i]) as f64 * self.position[i]).round()
            } else {
                0.
            };
            start - 0.5 * n as f64
        });
        SensorGrid {
            size: [w, h],
            bin,
            offset,
            pitch_mm: self.pitch * 0.001,
            radius: self.pitch * 0.0005 * (self.lowpass.powi(2) + (bin * bin - 1.) / 3.).sqrt(),
        }
    }

    pub(super) fn footprint(
        &self,
        q: Query,
        mm: [f64; 2],
        w: usize,
        h: usize,
    ) -> Option<Footprint> {
        let grid = self.grid(w.max(h).clamp(2, 4096));
        let (x, y) = (q.x as usize, q.y as usize);
        if x >= grid.size[0] || y >= grid.size[1] {
            return None;
        }
        let mut footprint = Footprint::default();
        grid.visit_taps([x, y], mm, [w, h], |i, j, weight| {
            footprint.add([i, j], f64::from(weight));
        });
        Some(footprint)
    }
    pub(super) fn capture(
        &self,
        plate: Plate,
        limit: usize,
        cancel: &AtomicBool,
    ) -> Option<Exposure> {
        let grid = self.grid(limit);
        let [w, h] = grid.size;
        let bin = grid.bin;
        let mut raw = Raw {
            camera: self,
            w,
            h,
            data: Vec::with_capacity(w * h),
        };
        plate.progress.begin("Sensor rows", 2 * h);
        let mut rng = StdRng::seed_from_u64(self.seed);
        for y in 0..h {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for x in 0..w {
                let [u, v] = grid.position(x, y);
                let sample = |c| plate.filtered(u, v, c, grid.radius);
                let energy = if self.pattern == Pattern::Mono {
                    0.2126 * sample(0) + 0.7152 * sample(1) + 0.0722 * sample(2)
                } else {
                    sample(self.channel(x, y))
                };
                raw.data.push(self.digital(energy, bin, &mut rng));
            }
            plate.progress.advance();
        }
        let mut linear = Rgb32FImage::new(w as u32, h as u32);
        for (y, row) in linear.rows_mut().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            for (x, pixel) in row.enumerate() {
                pixel.0 = raw.color(x, y);
            }
            plate.progress.advance();
        }
        Exposure::develop(
            linear,
            (h * plate.w) as f32 / (w * plate.h) as f32,
            plate.channels.iter().map(|c| c.1).sum::<f32>() / 3.,
            self.stage != Stage::Linear,
            cancel,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_weights_match_filtered_sensor_integrals_across_crops_and_edges() {
        let (w, h) = (19, 26);
        let mm = [3.5, 2.9];
        let data = [(
            (0..w * h).map(|i| (i as f32 * 0.3).sin().powi(2)).collect(),
            1.,
        )];
        let plate = Plate {
            progress: &Default::default(),
            channels: &data,
            w,
            h,
            mm,
        };
        for native in [false, true] {
            for lowpass in [0., 0.9] {
                let camera = Camera {
                    size: [4., 3.],
                    pitch: 10.,
                    native,
                    lowpass,
                    position: [0.83, 0.04],
                    ..Camera::default()
                };
                let grid = camera.grid(w.max(h));
                for y in 0..grid.size[1] {
                    for x in 0..grid.size[0] {
                        let q = Query {
                            x: x as u32,
                            y: y as u32,
                            channel: 0,
                        };
                        let taps = camera.footprint(q, mm, w, h).unwrap().taps;
                        let actual: f64 = taps
                            .iter()
                            .map(|&([i, j], k)| k * f64::from(data[0].0[j * w + i]))
                            .sum();
                        let [u, v] = grid.position(x, y);
                        let expected = plate.filtered(u, v, 0, grid.radius);
                        assert!((actual - f64::from(expected)).abs() < 2e-7);
                    }
                }
            }
        }
    }

    #[test]
    fn all_bayer_phases_reconstruct_constant_color_at_borders() {
        for pattern in [Pattern::Rggb, Pattern::Bggr, Pattern::Grbg, Pattern::Gbrg] {
            let c = Camera {
                pattern,
                ..Default::default()
            };
            let expected = [0.25, 0.5, 0.75];
            let raw = Raw {
                w: 9,
                h: 9,
                camera: &c,
                data: (0..81).map(|i| expected[c.channel(i % 9, i / 9)]).collect(),
            };
            for i in 0..81 {
                assert_eq!(raw.color(i % 9, i / 9), expected);
            }
        }
    }
    #[test]
    fn adc_clips_and_quantizes_in_linear_light() {
        let c = Camera {
            bits: 4,
            shot: false,
            read: 0.,
            ..Default::default()
        };
        let mut rng = StdRng::seed_from_u64(7);
        assert_eq!(c.digital(0.5, 1., &mut rng), 8. / 15.);
        assert_eq!(c.digital(2., 1., &mut rng), 1.);
        assert_eq!(c.digital(-1., 1., &mut rng), 0.);
    }
    #[test]
    fn float_detector_retains_adc_levels_and_post_matrix_negative_samples() {
        let mut camera = Camera {
            size: [1., 1.],
            pitch: 10.,
            shot: false,
            read: 0.,
            bits: 12,
            ev: 0.,
            wb: [1.; 3],
            matrix: [[-1., 0., 0.], [0., 1., 0.], [0., 0., 2.]],
            stage: Stage::Linear,
            ..Camera::default()
        };
        let data = [0.5, 0.25, 2.].map(|v| (vec![v; 64], 1.));
        let measure = |camera: &Camera| {
            camera
                .capture(
                    Plate {
                        progress: &Default::default(),
                        channels: &data,
                        w: 8,
                        h: 8,
                        mm: [2., 2.],
                    },
                    8,
                    &false.into(),
                )
                .unwrap()
        };
        let linear = measure(&camera);
        let color = linear.linear[(3, 3)].0;
        assert_eq!(color, [2048. / 4095., 1024. / 4095., 1.]);
        assert_eq!(linear.pixels[(3, 3)].0, [128, 64, 255, 255]);
        camera.stage = Stage::Output;
        let output = measure(&camera);
        assert_eq!(output.linear[(3, 3)].0, [-color[0], color[1], 2.]);
        assert_eq!(output.pixels[(3, 3)].0, [0, 137, 255, 255]);
    }

    #[test]
    fn pixel_pitch_crop_and_seed_repeat() {
        let c = Camera {
            size: [2., 3.],
            pitch: 10.,
            ..Default::default()
        };
        let data = [0.1, 0.4, 0.6].map(|v| (vec![v; 64], 1.));
        let capture = |c: &Camera| {
            c.capture(
                Plate {
                    progress: &Default::default(),
                    channels: &data,
                    w: 8,
                    h: 8,
                    mm: [4., 4.],
                },
                150,
                &AtomicBool::new(false),
            )
            .unwrap()
            .pixels
        };
        let a = capture(&c);
        assert_eq!(a.dimensions(), (100, 150));
        assert_eq!(a, capture(&c));
        assert_ne!(a, capture(&Camera { seed: 18, ..c }));
        assert_eq!(
            capture(&Camera { native: true, ..c }).dimensions(),
            (150, 150)
        );
    }

    #[test]
    fn stage_enables_matches_raw_mosaic_linear_output_and_mono() {
        assert_eq!(stage_enables(Stage::Raw, Pattern::Rggb), (false, false));
        assert_eq!(stage_enables(Stage::Mosaic, Pattern::Rggb), (false, false));
        assert_eq!(stage_enables(Stage::Linear, Pattern::Rggb), (true, false));
        assert_eq!(stage_enables(Stage::Output, Pattern::Rggb), (true, true));
        assert_eq!(stage_enables(Stage::Output, Pattern::Mono), (false, false));
    }
}
