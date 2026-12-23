//! Trace one vertical section and reuse its energy transfer for every column.
//! The bench models cylindrical optics, invariant along the horizontal axis.
use super::trace::{Emission, End, Kind, Part, Path, propagate};
use super::{
    detector::{Parameter, Request},
    sampling::{Input, Samples},
};
use egui::ecolor::gamma_u8_from_linear_f32;
#[cfg(test)]
use egui::ecolor::linear_f32_from_gamma_u8;
use image::{Rgb32FImage, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BatchSpec {
    Full,
    Coarse,
    Slice { offset: usize, count: usize },
}

impl BatchSpec {
    pub(super) fn range(self, base_target: usize, aligned_half: usize) -> (usize, usize) {
        match self {
            Self::Full => (0, base_target),
            Self::Coarse => (0, aligned_half.min(base_target).max(1)),
            Self::Slice { offset, count } => (offset, count.max(1)),
        }
    }
}

pub(super) struct BatchExposure {
    pub mean_even: Rgb32FImage,
    pub mean_odd: Rgb32FImage,
    pub count_even: usize,
    pub count_odd: usize,
    pub nominal: usize,
    pub next_offset: usize,
    pub base_target: usize,
    pub height_ratio: f32,
    pub fraction: f32,
}

impl BatchExposure {
    pub fn combined_linear(&self) -> Rgb32FImage {
        let (w, h) = self.mean_even.dimensions();
        let mut out = Rgb32FImage::new(w, h);
        let ce = self.count_even as f32;
        let co = self.count_odd as f32;
        let denom = (ce + co).max(1.);
        for (y, row) in out.rows_mut().enumerate() {
            for (x, px) in row.enumerate() {
                let a = self.mean_even[(x as u32, y as u32)].0;
                let b = self.mean_odd[(x as u32, y as u32)].0;
                px.0 = [0, 1, 2].map(|c| (a[c] * ce + b[c] * co) / denom);
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Quality {
    Render(u32, Budget),
    Draft(u32),
    Live,
    Limit(u32),
    Full,
}

impl Quality {
    pub fn dimensions(self, [w, h]: [u32; 2]) -> (u32, u32) {
        let edge = match self {
            Self::Full => return (w, h),
            Self::Limit(px) | Self::Render(px, _) | Self::Draft(px) => px,
            Self::Live => 288,
        };
        let scale = (f64::from(edge) / f64::from(w.max(h))).min(1.);
        let dim = |n| (f64::from(n) * scale).round().max(1.) as u32;
        (dim(w), dim(h))
    }

    // Keep the sample counts divisible by eight for subpixel stratification.
    // Glass traces three separate paths and needs a smaller preview budget.
    fn budget(self, glass: bool, photo: [u32; 2]) -> (u32, u32, usize) {
        if self != Self::Live {
            let (w, h) = self.dimensions(photo);
            let samples = match self {
                Self::Draft(_) => 64,
                Self::Render(_, Budget::FAST) => 192,
                _ => 896,
            };
            return (w, h, samples);
        }
        let (width, height, rays) = if glass {
            (320., 216., 56)
        } else {
            (384., 256., 112)
        };
        let [pw, ph] = photo.map(f64::from);
        let scale = (width / pw).min(height / ph).min(1.);
        let fit = |n: f64| (n * scale).round().max(1.) as u32;
        (fit(pw), fit(ph), rays)
    }
}

pub(super) const RGB: [f64; 3] = [656.3, 546.1, 486.1];

/// Each render owns its counter, including when cancelled jobs are still winding down.
#[derive(Default)]
pub(super) struct Progress {
    stage: std::sync::Mutex<(&'static str, usize, usize)>,
    gpu_raster: AtomicBool,
    cpu_raster: AtomicBool,
}

impl Progress {
    pub fn begin(&self, stage: &'static str, count: usize) {
        *self.stage.lock().unwrap() = (stage, 0, count);
    }

    pub fn advance(&self) {
        self.stage.lock().unwrap().1 += 1;
    }

    pub fn retry_samples(&self, count: usize) {
        let mut stage = self.stage.lock().unwrap();
        stage.1 = stage.1.saturating_sub(count);
    }

    pub fn record_gpu_raster(&self) {
        self.gpu_raster.store(true, Ordering::Relaxed);
    }

    pub fn used_gpu_raster(&self) -> bool {
        self.gpu_raster.load(Ordering::Relaxed)
    }

    pub fn record_cpu_raster(&self) {
        self.cpu_raster.store(true, Ordering::Relaxed);
    }

    pub fn used_cpu_raster(&self) -> bool {
        self.cpu_raster.load(Ordering::Relaxed)
    }

    pub fn read(&self) -> (&'static str, usize, usize) {
        *self.stage.lock().unwrap()
    }
}

pub(super) struct Exposure {
    pub gamma: bool,
    pub pixels: RgbaImage,
    pub linear: Rgb32FImage,
    pub height_ratio: f32,
    pub fraction: f32,
}

impl Exposure {
    pub fn develop(
        linear: Rgb32FImage,
        height_ratio: f32,
        fraction: f32,
        gamma: bool,
        cancel: &AtomicBool,
    ) -> Option<Self> {
        let encode = if gamma {
            gamma_u8_from_linear_f32 as fn(f32) -> u8
        } else {
            |v: f32| (v * 255.).round() as u8
        };
        let pixels = super::data::display_rgb(&linear, encode, cancel)?;
        Some(Self {
            gamma,
            pixels,
            linear,
            height_ratio,
            fraction,
        })
    }
}

type Energy = [f32; 3];
type Masks = Vec<(usize, bool)>;

#[derive(Default)]
struct SlopeTracker {
    prev_vals: Vec<f64>,
    prev_bounds: Vec<(usize, usize)>,
    curr_vals: Vec<f64>,
    curr_bounds: Vec<(usize, usize)>,
}

impl SlopeTracker {
    fn seed(&mut self, setup: &Setup<'_>, rows: usize, height: usize) {
        self.clear();
        if rows <= 1 || height <= 1 || setup.source.emission == Emission::SingleRay {
            return;
        }
        let row1 = 1.5 * 2. / height as f64 - 1.;
        setup.launches(row1, height, |path, nm, _, _| {
            let start = self.curr_vals.len();
            propagate(
                setup.scene,
                path,
                nm,
                |_, _, _| {},
                |end, _| {
                    if let End::Plate(at) = end {
                        self.curr_vals.push((at + 1.) * 0.5 * height as f64);
                    }
                },
            );
            self.curr_bounds.push((start, self.curr_vals.len()));
        });
        self.finish_row();
    }

    fn clear(&mut self) {
        self.prev_vals.clear();
        self.prev_bounds.clear();
        self.curr_vals.clear();
        self.curr_bounds.clear();
    }

    fn finish_row(&mut self) {
        std::mem::swap(&mut self.prev_vals, &mut self.curr_vals);
        std::mem::swap(&mut self.prev_bounds, &mut self.curr_bounds);
        self.curr_vals.clear();
        self.curr_bounds.clear();
    }

    fn begin_launch(&self) -> usize {
        self.curr_vals.len()
    }

    fn end_launch(&mut self, start: usize) {
        self.curr_bounds.push((start, self.curr_vals.len()));
    }

    fn width(
        &mut self,
        launch_idx: usize,
        branch_idx: usize,
        at: f64,
        height: usize,
        ds: f64,
    ) -> f64 {
        let center_px = (at + 1.) * 0.5 * height as f64;
        self.curr_vals.push(center_px);
        let mag = self
            .prev_bounds
            .get(launch_idx)
            .and_then(|&(s, e)| self.prev_vals[s..e].get(branch_idx).copied())
            .map(|prev| (center_px - prev).abs())
            .filter(|&m| m > 1e-4 && m < 24.0)
            .unwrap_or(1.);
        (mag * ds).max(1e-4)
    }
}

pub(super) fn taps_box(y: f64, w_px: f64, height: usize, mut visit: impl FnMut(usize, f32)) {
    if height == 0 || !y.is_finite() {
        return;
    }
    let center_px = (y + 1.) * 0.5 * height as f64;
    let half = 0.5 * w_px.max(1e-4);
    let lo = center_px - half;
    let hi = center_px + half;
    let start = (lo.floor() as isize).clamp(0, height as isize) as usize;
    let end = (hi.ceil() as isize).clamp(0, height as isize) as usize;
    let inv_w = 1. / (2. * half);
    for d in start..end {
        let overlap = (hi.min((d + 1) as f64) - lo.max(d as f64)).max(0.);
        if overlap > 0. {
            visit(d, (overlap * inv_w) as f32);
        }
    }
}

struct Impulse {
    meter: Parameter,
    weights_even: Vec<Energy>,
    weights_odd: Vec<Energy>,
    touched_flag: Vec<bool>,
    touched: Vec<usize>,
    masked_even: std::collections::HashMap<(usize, Masks), Energy>,
    masked_odd: std::collections::HashMap<(usize, Masks), Energy>,
    received: f64,
    slopes: SlopeTracker,
}
/// Both replay and forward projection fold the triangular footprint
/// onto the nearest detector row at either edge of the plate.
fn ray_footprint(row: usize, height: usize) -> [(usize, f32); 3] {
    [
        (row.saturating_sub(1), 0.25),
        (row, 0.5),
        ((row + 1).min(height - 1), 0.25),
    ]
}

fn bin(y: f64, n: usize) -> usize {
    (((y + 1.) * 0.5 * n as f64) as usize).min(n - 1)
}
impl Impulse {
    fn deposit(&mut self, dest: usize, energy: Energy, even: bool) {
        if !self.touched_flag[dest] {
            self.touched_flag[dest] = true;
            self.touched.push(dest);
        }
        let target = if even {
            &mut self.weights_even[dest]
        } else {
            &mut self.weights_odd[dest]
        };
        for (w, v) in target.iter_mut().zip(energy) {
            *w += v;
        }
    }
    fn record(&mut self, end: End, path: &Path, weight: Energy, w_px: f64, even: bool) {
        let End::Plate(y) = end else { return };
        let n = self.weights_even.len();
        let power = self.meter.read(path.light) as f32;
        taps_box(y, w_px, n, |dest, share| {
            let energy = weight.map(|v| v * power * share);
            if path.slides.is_empty() {
                self.deposit(dest, energy, even);
            } else {
                let masks = path
                    .slides
                    .iter()
                    .map(|&(h, neg)| (bin(h, n), neg))
                    .collect();
                let masked = if even {
                    &mut self.masked_even
                } else {
                    &mut self.masked_odd
                };
                let weights = masked.entry((dest, masks)).or_default();
                for (w, v) in weights.iter_mut().zip(energy) {
                    *w += v;
                }
            }
        });
    }
    fn sample(&mut self, setup: &Setup<'_>, row: f64) {
        let height = self.weights_even.len();
        let ds = setup.stratum_width();
        let mut launch_idx = 0usize;
        setup.launches_with_sample_index(row, height, |sample_idx, path, nm, weight, lum| {
            let even = (sample_idx & 1) == 0;
            let mut arrived = false;
            let start = self.slopes.begin_launch();
            let mut branch = 0usize;
            propagate(
                setup.scene,
                path,
                nm,
                |_, _, _| {},
                |end, path| {
                    arrived |= matches!(end, End::Plate(_));
                    if let End::Plate(y) = end {
                        let w_px = self.slopes.width(launch_idx, branch, y, height, ds);
                        branch += 1;
                        self.record(end, path, weight, w_px, even);
                    }
                },
            );
            self.slopes.end_launch(start);
            launch_idx += 1;
            if arrived {
                self.received += lum;
            }
        });
        self.slopes.finish_row();
    }
}
impl Setup<'_> {
    fn stratum_width(&self) -> f64 {
        if self.source.is_photo_source() {
            1. / self.strata.max(1) as f64
        } else if self.source.emission == Emission::SingleRay {
            1.
        } else {
            1. / self.qmc_base.unwrap_or(self.samples).max(1) as f64
        }
    }
    fn launches(&self, row: f64, height: usize, mut launch: impl FnMut(Path, f64, Energy, f64)) {
        self.launches_with_sample_index(row, height, |_, path, nm, weight, lum| {
            launch(path, nm, weight, lum);
        });
    }
    fn launches_with_sample_index(
        &self,
        row: f64,
        height: usize,
        mut launch: impl FnMut(usize, Path, f64, Energy, f64),
    ) {
        let setup = self;
        let source = setup.source;
        if setup.qmc_base.is_some() {
            let resolved = if setup.spectral && setup.single.is_none() {
                Some(super::spectrum::resolved_bands(setup.divisions))
            } else {
                None
            };
            for i in 0..setup.samples {
                let sample_idx = setup.offset + i;
                let qmc = super::qmc::sample(sample_idx, 0x3f84_2195);
                let t = 2. * qmc.u0 - 1.;
                let subrow = (2. * qmc.subrow_u - 1.) / height as f64;
                let ray = match source.emission {
                    Emission::Photo => source.photo_ray(row + subrow, t * source.photo_slope()),
                    Emission::Point | Emission::Collimated => {
                        source.launch((row + t / height as f64).clamp(-1., 1.))
                    }
                    _ => source.launch(row),
                };
                let mut send = |nm, weight, lum| {
                    let mut path = Path::launch(source, ray, row, nm);
                    path.mode = source.limits.image;
                    path.sample = qmc.u0;
                    path.scatter_phase = Some(qmc.scatter_u);
                    launch(sample_idx, path, nm, weight, lum);
                };
                if let Some(nm) = setup.single {
                    send(nm, [1.; 3], 3.0);
                } else if let Some(bands) = resolved {
                    let idx = ((qmc.lambda_u * bands.len() as f64) as usize).min(bands.len() - 1);
                    let band = &bands[idx];
                    if source.transmission(band.nm) * source.light.power > 1e-5 {
                        send(
                            band.nm,
                            band.rgb.map(|v| v * bands.len() as f32),
                            band.lum * bands.len() as f64,
                        );
                    }
                } else {
                    for (c, nm) in RGB.into_iter().enumerate() {
                        let mut weight = [0.; 3];
                        weight[c] = 1.;
                        send(nm, weight, 1.0);
                    }
                }
            }
            return;
        }
        // Interleave sub-bands over the angular samples of extended sources.
        // Every complete cycle visits all wavelengths once.
        let stride = if source.is_photo_source() && setup.divisions > 1 {
            setup.divisions
        } else {
            1
        };
        for i in 0..setup.samples {
            let t = (i as f64 + 0.5) * 2. / setup.samples as f64 - 1.;
            let subrow = (2.
                * ((i * if setup.strata == 8 { 1 } else { 13 } % setup.strata) as f64 + 0.5)
                / setup.strata as f64
                - 1.)
                / height as f64;
            let ray = match source.emission {
                Emission::Photo => source.photo_ray(row + subrow, t * source.photo_slope()),
                Emission::Point | Emission::Collimated => {
                    source.launch((row + t / height as f64).clamp(-1., 1.))
                }
                _ => source.launch(row),
            };
            let mut send = |nm, weight, lum| {
                let mut path = Path::launch(source, ray, row, nm);
                path.mode = source.limits.image;
                path.sample = (i as f64 + 0.5) / setup.samples as f64;
                if setup.samples > 1 {
                    // Permute strata rather than correlating source position and angle.
                    path.scatter_phase =
                        Some(((i * 17 % setup.samples) as f64 + 0.5) / setup.samples as f64);
                }
                launch(setup.offset + i, path, nm, weight, lum);
            };
            if let Some(nm) = setup.single {
                send(nm, [1.; 3], 3.0);
            } else if !setup.spectral {
                for (c, nm) in RGB.into_iter().enumerate() {
                    let mut weight = [0.; 3];
                    weight[c] = 1.;
                    send(nm, weight, 1.0);
                }
            } else {
                let offset = (i * 13 + i / stride * 7) % stride;
                for band in super::spectrum::resolved_bands(setup.divisions)
                    .iter()
                    .skip(offset)
                    .step_by(stride)
                {
                    if source.transmission(band.nm) * source.light.power <= 1e-5 {
                        continue;
                    }
                    send(
                        band.nm,
                        band.rgb.map(|v| v * stride as f32),
                        band.lum * stride as f64,
                    );
                }
            }
        }
    }
}
#[derive(Clone, Copy)]
struct Setup<'a> {
    divisions: usize,
    strata: usize,
    progress: &'a Progress,
    source: &'a Part,
    scene: &'a [Part],
    offset: usize,
    qmc_base: Option<usize>,
    samples: usize,
    single: Option<f64>,
    spectral: bool,
    gain: f32,
}
#[derive(Clone, Copy)]
enum Component {
    Ordinary,
    Highlights(bool),
    Measured(usize),
}
struct Film<'a> {
    meter: Parameter,
    samples: Samples<'a>,
    width: usize,
    out: Vec<Energy>,
    out_even: Vec<Energy>,
    out_odd: Vec<Energy>,
}
impl<'a> Film<'a> {
    fn new(input: Input<'a>, scene: &[Part], size: [u32; 2], cancel: &AtomicBool) -> Option<Self> {
        let [w, h] = size;
        let len = (w * h) as usize;
        Some(Self {
            meter: Parameter::I,
            samples: input.prepare(scene, size, cancel)?,
            width: w as usize,
            out: vec![[0.; 3]; len],
            out_even: vec![[0.; 3]; len],
            out_odd: vec![[0.; 3]; len],
        })
    }
    fn new_white(h: usize) -> Self {
        Self {
            meter: Parameter::I,
            samples: Samples::default(),
            width: 1,
            out: vec![[0.; 3]; h],
            out_even: Vec::new(),
            out_odd: Vec::new(),
        }
    }
    fn row(&self, y: usize, neg: bool) -> Option<&[Energy]> {
        let data = &self.samples.image(neg)?.rgb;
        data.get(y * self.width..(y + 1) * self.width)
    }
    fn accumulate(&mut self, dest: usize, line: &[Energy], weights: Energy) {
        for (pixel, src) in self.out[dest * self.width..].iter_mut().zip(line) {
            for c in 0..3 {
                pixel[c] += src[c] * weights[c];
            }
        }
    }
    fn accumulate_half(
        &mut self,
        even: bool,
        dest: usize,
        line: &[Energy],
        weights: Energy,
        scale: f32,
    ) {
        let buf = if even {
            &mut self.out_even
        } else {
            &mut self.out_odd
        };
        for (pixel, src) in buf[dest * self.width..].iter_mut().zip(line) {
            for c in 0..3 {
                pixel[c] += src[c] * weights[c] * scale;
            }
        }
    }
    fn passes(&self, source: &Part) -> usize {
        match source.emission {
            Emission::Photo if self.samples.map(source.negative).is_some() => 4,
            Emission::Photo if source.light.highlights && source.light.degree != 0. => 2,
            _ => 1,
        }
    }
    fn rows(&self, source: &Part) -> usize {
        if source.emission == Emission::SingleRay {
            1
        } else {
            self.out.len() / self.width
        }
    }
    fn project(&mut self, setup: Setup<'_>, cancel: &AtomicBool) -> Option<f64> {
        match self.passes(setup.source) {
            4 => return self.measured_pass(setup, cancel),
            1 => return self.pass(setup, Component::Ordinary, cancel),
            _ => {}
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
    // Incoherent Stokes transport is linear. Trace four physical basis states
    // per row, then combine their responses per pixel using signed coefficients.
    // (I,Q,U,V) = (I-Q-U-V) unpolarized + Q horizontal + U diagonal + V circular.
    fn measured_pass(&mut self, setup: Setup<'_>, cancel: &AtomicBool) -> Option<f64> {
        let mut source = setup.source.clone();
        source.light.gradient = 0.;
        source.light.ellipticity = 0.;
        let mut received = 0.;
        for (k, (axis, ellipticity)) in std::iter::once((0., 0.))
            .chain(super::light::BASIS)
            .enumerate()
        {
            source.light.degree = if k == 0 { 0. } else { 1. };
            source.light.ellipticity = ellipticity;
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
    fn illuminate(
        &self,
        line: &mut [Energy],
        source: &Part,
        y: usize,
        component: Component,
    ) -> Option<()> {
        if source.emission != Emission::Photo {
            return Some(());
        }
        if let Component::Measured(k) = component {
            let map = self.samples.map(source.negative)?;
            for (color, p) in line.iter_mut().zip(&map[y * self.width..]) {
                *color = match k {
                    0 => std::array::from_fn(|c| p.i[c] - p.q[c] - p.u[c] - p.v[c]),
                    1 => p.q,
                    2 => p.u,
                    _ => p.v,
                };
            }
        } else {
            line.copy_from_slice(self.row(y, source.negative)?);
            if let Component::Highlights(pol) = component {
                let light = self.samples.image(source.negative)?;
                for (x, rgb) in line.iter_mut().enumerate() {
                    let weighted = light.polarized(y * self.width + x);
                    *rgb = if pol {
                        weighted
                    } else {
                        std::array::from_fn(|c| rgb[c] - weighted[c])
                    };
                }
            }
        }
        Some(())
    }
    fn write_row(
        &mut self,
        setup: &Setup<'_>,
        dest: usize,
        line: &[Energy],
        weights: Energy,
        target_buf: Option<bool>,
    ) {
        // CIE color matching can yield out-of-gamut intensity. Signed
        // Stokes coordinates retain both signs down to the detector.
        let energy = weights.map(|v| {
            let value = if self.meter == Parameter::I {
                v.max(0.)
            } else {
                v
            };
            value * setup.gain
        });
        let write = |film: &mut Self, k: usize, w: Energy| match target_buf {
            None => film.accumulate(k, line, w),
            Some(even) => {
                if setup.qmc_base.is_none() {
                    film.accumulate_half(true, k, line, w, 1.);
                    film.accumulate_half(false, k, line, w, 1.);
                } else {
                    let count_half = if even {
                        (setup.offset..setup.offset + setup.samples)
                            .filter(|idx| idx & 1 == 0)
                            .count()
                    } else {
                        (setup.offset..setup.offset + setup.samples)
                            .filter(|idx| idx & 1 == 1)
                            .count()
                    };
                    let scale = setup.samples as f32 / count_half.max(1) as f32;
                    film.accumulate_half(even, k, line, w, scale);
                }
            }
        };
        if setup.source.emission == Emission::SingleRay {
            for (k, weight) in ray_footprint(dest, self.out.len() / self.width) {
                write(self, k, energy.map(|v| v * weight));
            }
        } else {
            write(self, dest, energy);
        }
    }

    fn pass(&mut self, setup: Setup<'_>, component: Component, cancel: &AtomicBool) -> Option<f64> {
        let h = self.out.len() / self.width;
        let split_halves = !self.out_even.is_empty();
        let mut impulse = Impulse {
            meter: self.meter,
            weights_even: vec![[0.; 3]; h],
            weights_odd: vec![[0.; 3]; h],
            touched_flag: vec![false; h],
            touched: Vec::new(),
            masked_even: Default::default(),
            masked_odd: Default::default(),
            received: 0.,
            slopes: SlopeTracker::default(),
        };
        let mut line = vec![[1.; 3]; self.width];
        let mut filtered = line.clone();
        let single_ray = setup.source.emission == Emission::SingleRay;
        let rows = self.rows(setup.source);
        impulse.slopes.seed(&setup, rows, h);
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
            setup.progress.advance();
            self.illuminate(&mut line, setup.source, y, component)?;
            for dest in impulse.touched.drain(..) {
                impulse.touched_flag[dest] = false;
                let we = std::mem::take(&mut impulse.weights_even[dest]);
                let wo = std::mem::take(&mut impulse.weights_odd[dest]);
                if split_halves {
                    self.write_row(&setup, dest, &line, we, Some(true));
                    self.write_row(&setup, dest, &line, wo, Some(false));
                } else {
                    let combined = [0, 1, 2].map(|c| we[c] + wo[c]);
                    self.write_row(&setup, dest, &line, combined, None);
                }
            }
            for ((dest, masks), we) in impulse.masked_even.drain() {
                filtered.copy_from_slice(&line);
                for (mask, neg) in &masks {
                    for (pixel, m) in filtered.iter_mut().zip(self.row(*mask, *neg)?) {
                        for c in 0..3 {
                            pixel[c] *= m[c];
                        }
                    }
                }
                let wo = impulse.masked_odd.remove(&(dest, masks)).unwrap_or([0.; 3]);
                if split_halves {
                    self.write_row(&setup, dest, &filtered, we, Some(true));
                    self.write_row(&setup, dest, &filtered, wo, Some(false));
                } else {
                    let combined = [0, 1, 2].map(|c| we[c] + wo[c]);
                    self.write_row(&setup, dest, &filtered, combined, None);
                }
            }
            for ((dest, masks), wo) in impulse.masked_odd.drain() {
                filtered.copy_from_slice(&line);
                for (mask, neg) in masks {
                    for (pixel, m) in filtered.iter_mut().zip(self.row(mask, neg)?) {
                        for c in 0..3 {
                            pixel[c] *= m[c];
                        }
                    }
                }
                if split_halves {
                    self.write_row(&setup, dest, &filtered, wo, Some(false));
                } else {
                    self.write_row(&setup, dest, &filtered, wo, None);
                }
            }
        }
        Some(impulse.received / (rows * setup.samples * 3) as f64)
    }
}
mod refine;
pub(super) use refine::Budget;
mod detector;
pub(super) mod polarimeter;
pub(super) use detector::{lamps, readout};

struct Plan<'a> {
    height: usize,
    plate: &'a Part,
    scene: &'a [Part],
    single: Option<f64>,
    quality: Quality,
    spectral: bool,
    samples: usize,
    measured: bool,
    count: usize,
}

// Photo sources share the progressive sample interval. Auxiliary lamps keep
// their own quadrature, with the same contribution in both replicas.
struct SectionBatch {
    base: usize,
    offset: usize,
    count: usize,
    has_photo: bool,
}

impl SectionBatch {
    fn new(setups: &[(usize, Setup<'_>)], batch: BatchSpec) -> Self {
        let has_photo = setups.iter().any(|(_, s)| s.source.is_photo_source());
        let base = setups
            .iter()
            .filter(|(_, s)| !has_photo || s.source.is_photo_source())
            .map(|(_, s)| s.samples)
            .max()
            .unwrap_or(1);
        let (offset, count) = batch.range(base, (base / 2).max(2));
        Self {
            base,
            offset,
            count,
            has_photo,
        }
    }

    fn apply<'a>(&self, setup: Setup<'a>, quality: Quality) -> Setup<'a> {
        if setup.samples == 1
            || self.has_photo && !setup.source.is_photo_source()
            || quality.sampling().is_none()
        {
            return setup;
        }
        Setup {
            offset: self.offset,
            samples: self.count,
            qmc_base: Some(self.base),
            gain: setup.gain * setup.samples as f32 / self.count as f32,
            ..setup
        }
    }
}

impl<'a> Plan<'a> {
    fn prepare<'b>(
        scene: &'a [Part],
        single: Option<f64>,
        input: Input<'b>,
        quality: Quality,
        cancel: &AtomicBool,
    ) -> Option<(Self, Film<'b>)> {
        let [pw, ph] = input.radiance().size();
        let plate = scene.iter().find(|p| p.kind == Kind::Plate)?;
        let use_spd = super::spectrum::uses_spectral(scene);
        let spectral = use_spd || scene.iter().any(Part::dispersive);
        let single = single.or((!spectral).then_some(RGB[1]));
        let (w, h, base_samples) = quality.budget(single.is_none(), [pw, ph]);
        let samples = if single.is_none() && use_spd {
            match quality {
                Quality::Live => ((base_samples / 2) / 8).max(1) * 8,
                _ => base_samples.min(256),
            }
        } else {
            base_samples
        };
        let film = Film::new(input, scene, [w, h], cancel)?;
        let count = scene
            .iter()
            .filter(|p| p.kind == Kind::Source && !p.muted)
            .count();
        (count != 0).then_some((
            Self {
                height: h as usize,
                plate,
                scene,
                single,
                quality,
                spectral: use_spd,
                samples,
                measured: input.map.is_some(),
                count,
            },
            film,
        ))
    }

    fn setups(&self, progress: &'a Progress) -> Vec<(usize, Setup<'a>)> {
        self.scene
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind == Kind::Source && !p.muted)
            .map(|(id, source)| (id, self.setup(source, progress)))
            .collect()
    }

    fn setup(&self, source: &'a Part, progress: &'a Progress) -> Setup<'a> {
        let (samples, gain) = aux_or_photo_params(
            source,
            self.plate,
            self.scene,
            self.count,
            self.samples,
            self.measured,
            self.quality,
        );
        Setup {
            divisions: 1,
            strata: 8,
            progress,
            scene: self.scene,
            source,
            offset: 0,
            qmc_base: None,
            single: self.single,
            spectral: self.spectral,
            samples,
            gain,
        }
        .refine(self.quality, self.height)
    }
}
pub(super) fn expose(
    scene: &[Part],
    single: Option<f64>,
    input: Input<'_>,
    quality: Quality,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Option<Exposure> {
    record(Request {
        scene,
        input,
        single,
        quality,
        cancel,
        progress,
        query: Parameter::I,
    })
}

pub(super) fn expose_batch(
    request: Request<'_, Parameter>,
    batch: BatchSpec,
) -> Option<BatchExposure> {
    let Request {
        scene,
        input,
        single,
        quality,
        cancel,
        progress,
        query,
    } = request;
    let (plan, mut film) = Plan::prepare(scene, single, input, quality, cancel)?;
    film.meter = query;
    let (w, h) = (film.width as u32, (film.out_even.len() / film.width) as u32);
    let plate = plan.plate;
    let count = plan.count;
    let mut total = 0.;
    let setups = plan.setups(progress);
    let interval = SectionBatch::new(&setups, batch);
    let steps = setups
        .iter()
        .map(|(_, setup)| film.rows(setup.source) * film.passes(setup.source))
        .sum();
    progress.begin("Rows", steps);
    for (_, setup) in setups {
        total += film.project(interval.apply(setup, quality), cancel)?;
    }
    let ref_source = Part::active_photo(scene)
        .or_else(|| scene.iter().find(|p| p.kind == Kind::Source && !p.muted))?;
    let count_even = (interval.offset..interval.offset + interval.count)
        .filter(|idx| idx & 1 == 0)
        .count();
    let count_odd = interval.count - count_even;
    let mean_even = Rgb32FImage::from_raw(w, h, film.out_even.into_flattened())?;
    let mean_odd = Rgb32FImage::from_raw(w, h, film.out_odd.into_flattened())?;
    Some(BatchExposure {
        mean_even,
        mean_odd,
        count_even,
        count_odd,
        nominal: interval.count,
        next_offset: interval.offset + interval.count,
        base_target: interval.base,
        height_ratio: (plate.half / ref_source.half) as f32,
        fraction: (total / count as f64) as f32,
    })
}

pub(super) fn record(request: Request<'_, Parameter>) -> Option<Exposure> {
    let cancel = request.cancel;
    let batch = expose_batch(request, BatchSpec::Full)?;
    let linear = batch.combined_linear();
    Exposure::develop(linear, batch.height_ratio, batch.fraction, true, cancel)
}

fn aux_or_photo_params(
    source: &Part,
    plate: &Part,
    scene: &[Part],
    source_count: usize,
    base_samples: usize,
    measured: bool,
    quality: Quality,
) -> (usize, f32) {
    match source.emission {
        Emission::Photo => {
            let samples = if quality == Quality::Live {
                (base_samples
                    / (source_count * scene.len().div_ceil(6) * if measured { 4 } else { 1 })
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
            let active = |kind| scene.iter().any(|p| !p.muted && p.kind == kind);
            let samples = if active(Kind::Diffuser) {
                if quality == Quality::Live { 8 } else { 32 }
            } else if active(Kind::Grating) {
                4
            } else {
                1
            };
            let gain = (source.half / plate.half * plate.light.power / samples as f64) as f32;
            (samples, gain)
        }
    }
}

pub(super) fn bleed_aux_sources(
    request: Request<'_, Parameter>,
    (w, h): (usize, usize),
    channels: &mut [(Vec<f32>, Vec<f32>, f32); 3],
) -> Option<()> {
    let Request {
        scene,
        single,
        quality,
        cancel,
        progress,
        query,
        ..
    } = request;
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
    let spectral = super::spectrum::uses_spectral(scene);
    let mut film = Film::new_white(h);
    film.meter = query;
    let steps = aux.iter().map(|s| film.rows(s)).sum();
    progress.begin("Lamp rows", steps);
    for source in aux {
        let (samples, gain) = aux_or_photo_params(source, plate, scene, 1, 1, false, quality);
        film.project(
            Setup {
                divisions: 1,
                strata: 8,
                progress,
                source,
                offset: 0,
                qmc_base: None,
                scene,
                samples,
                single,
                spectral,
                gain,
            }
            .refine(quality, h),
            cancel,
        )?;
    }
    for y in 0..h {
        let bleed = film.out[y];
        if bleed == [0.; 3] {
            continue;
        }
        for ((even, odd, _), add) in channels.iter_mut().zip(bleed) {
            if add != 0. {
                let span = y * w..(y + 1) * w;
                for (a, b) in even[span.clone()].iter_mut().zip(&mut odd[span]) {
                    *a += add;
                    *b += add;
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
            source.into(),
            Quality::Full,
            &AtomicBool::new(false),
            &Default::default(),
        )
        .unwrap()
    }

    #[test]
    fn section_batches_and_detector_share_the_same_samples() {
        let mut scene = Bench::default().project.scene;
        scene[2].pos.x -= 28.;
        let mut lamp = Part::new(Kind::Source, 44.);
        lamp.emission = Emission::Point;
        lamp.pos.y = 10.;
        scene.push(lamp);
        let gradient = RgbaImage::from_fn(13, 48, |x, y| {
            Rgba([(x * 17) as u8, (y * 5) as u8, 120, 255])
        });
        let progress = Progress::default();
        let cancel = AtomicBool::new(false);
        let request = Request {
            scene: &scene,
            input: (&gradient).into(),
            single: Some(550.),
            quality: Quality::Render(48, Budget::HIGH),
            progress: &progress,
            cancel: &cancel,
            query: Parameter::I,
        };
        let base = expose_batch(request, BatchSpec::Full).unwrap();
        let coarse = expose_batch(request, BatchSpec::Coarse).unwrap();
        assert!(coarse.nominal < base.nominal);
        let total = base.nominal + 3;
        let reference = expose_batch(
            request,
            BatchSpec::Slice {
                offset: 0,
                count: total,
            },
        )
        .unwrap();
        let extended = expose_batch(
            request,
            BatchSpec::Slice {
                offset: coarse.next_offset,
                count: total - coarse.nominal,
            },
        )
        .unwrap();
        let reference_linear = reference.combined_linear();
        let coarse_linear = coarse.combined_linear();
        let extended_linear = extended.combined_linear();
        let t = coarse.nominal as f32 / total as f32;
        for ((want, a), b) in reference_linear
            .as_raw()
            .iter()
            .zip(coarse_linear.as_raw())
            .zip(extended_linear.as_raw())
        {
            assert!((want - (t * a + (1. - t) * b)).abs() < 2e-5);
        }
        let query = super::super::detector::Query {
            x: 6,
            y: 20,
            channel: 1,
        };
        let report = readout(
            Request {
                scene: request.scene,
                input: request.input,
                single: request.single,
                quality: request.quality,
                progress: request.progress,
                cancel: request.cancel,
                query,
            },
            total,
        )
        .unwrap();
        assert!((report.signal as f32 - reference_linear[(6, 20)][1]).abs() < 2e-5);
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
    fn a_rounded_short_axis_does_not_crop_the_requested_long_axis_twice() {
        let q = Quality::Limit(960);
        for (size, expected) in [([4000, 510], (960, 122)), ([510, 4000], (122, 960))] {
            assert_eq!(q.dimensions(size), expected);
            let (w, h, _) = q.budget(true, size);
            assert_eq!((w, h), expected);
        }
    }

    #[test]
    fn live_frame_preserves_focus_orientation_and_exposure() {
        let source = RgbaImage::from_fn(512, 384, |_, y| {
            Rgba([if y < 192 { 200 } else { 50 }, 0, 0, 255])
        });
        let live = expose(
            &Bench::default().project.scene,
            None,
            (&source).into(),
            Quality::Live,
            &AtomicBool::new(false),
            &Default::default(),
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
            (&stripe).into(),
            Quality::Full,
            &AtomicBool::new(false),
            &Default::default(),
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
                Input {
                    photo: &source,
                    map: None,
                    depth: None,
                    cache: None
                },
                Quality::Full,
                &AtomicBool::new(true),
                &Default::default()
            )
            .is_none()
        );
        scene.pop();
        assert!(
            expose(
                &scene,
                None,
                Input {
                    photo: &source,
                    map: None,
                    depth: None,
                    cache: None
                },
                Quality::Full,
                &AtomicBool::new(false),
                &Default::default()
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

    #[test]
    fn metameric_rgb_led_and_flat_white_diverge_through_589nm_filter() {
        use super::super::spectrum::SpectralCurve;
        let white = RgbaImage::from_pixel(4, 16, Rgba([255; 4]));
        let run = |src_spd: SpectralCurve, filter_spd: Option<SpectralCurve>| {
            let mut src = Part::new(Kind::Source, 0.);
            src.emission = Emission::Collimated;
            src.light.spectral = true;
            src.light.spd = src_spd;
            // Match clear-path perceived brightness across metamers before adding filters.
            let lin = src_spd.linear_rgb();
            src.light.power = (1.0 / f64::from(lin[0].min(lin[1]).min(lin[2])).max(1e-4)).min(16.0);
            let mut scene = vec![src];
            if let Some(f_spd) = filter_spd {
                let mut f = Part::new(Kind::Filter, 40.);
                f.light.spectral = true;
                f.light.spd = f_spd;
                scene.push(f);
            }
            scene.push(Part::new(Kind::Plate, 80.));
            capture(&scene, &white).pixels[(2, 8)].0
        };

        let clear_flat = run(SpectralCurve::flat(), None);
        let clear_led = run(SpectralCurve::rgb_led(), None);
        for c in 0..3 {
            assert!(clear_flat[c] > 240, "clear_flat = {clear_flat:?}");
            assert!(clear_led[c] > 230, "clear_led = {clear_led:?}");
        }

        let filtered_flat = run(
            SpectralCurve::flat(),
            Some(SpectralCurve::sodium_pass_589()),
        );
        let filtered_led = run(
            SpectralCurve::rgb_led(),
            Some(SpectralCurve::sodium_pass_589()),
        );
        assert!(
            filtered_flat[0] > 80 && filtered_flat[1] > 60,
            "flat yellow expected through 589nm passband, got {filtered_flat:?}"
        );
        let lin_lum = |px: [u8; 4]| {
            0.2126 * linear_f32_from_gamma_u8(px[0])
                + 0.7152 * linear_f32_from_gamma_u8(px[1])
                + 0.0722 * linear_f32_from_gamma_u8(px[2])
        };
        let lum_flat = lin_lum(filtered_flat);
        let lum_led = lin_lum(filtered_led);
        assert!(
            lum_led < 0.30 * lum_flat && filtered_led[1] < 25,
            "RGB LED should drop sharply in linear luminance & 589nm yellow/green: flat={filtered_flat:?} ({lum_flat:.3}), led={filtered_led:?} ({lum_led:.3})"
        );
    }

    #[test]
    fn tilted_flint_lens_section_eliminates_horizontal_corduroy_striping() {
        let mut scene = Bench::default().project.scene;
        scene[1] = Part::new(Kind::Thick, 160.);
        scene[1].glass = 1;
        scene[1].angle = 32.;
        let gradient = RgbaImage::from_fn(16, 128, |_, y| {
            let v = (40 + y * 170 / 127) as u8;
            Rgba([v, v, v, 255])
        });
        let out = expose(
            &scene,
            Some(550.),
            (&gradient).into(),
            Quality::Render(128, Budget::HIGH),
            &AtomicBool::new(false),
            &Default::default(),
        )
        .unwrap();
        let mut comb_v = 0usize;
        for y in 1..127 {
            let c = out.linear[(8, y)][1];
            let u = out.linear[(8, y - 1)][1];
            let d = out.linear[(8, y + 1)][1];
            if (u - c) * (d - c) > 0. && (0.5 * (u + d) - c).abs() > 0.02 {
                comb_v += 1;
            }
        }
        assert!(
            comb_v <= 2,
            "expected smooth tilted-flint gradient, got comb_v={comb_v}"
        );
    }
}
