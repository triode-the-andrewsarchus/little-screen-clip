//! Phase-only holograms at the Fourier plane of an ideal 4f relay.
//!
//! Alternate the measured pupil magnitude and requested detector magnitude
//! (Gerchberg–Saxton). An optional unconstrained region uses the mixing rule
//! of Pasienski & DeMarco, <https://arxiv.org/abs/0712.0794>, §2.1. Each
//! pupil projection chooses an actual phase code *relative to* the incident
//! phase. It cannot illuminate a dark cell or change the pupil amplitude.
use super::{AtomicBool, C, Field, Ordering};
use crate::{
    field::{Grid, phasor},
    mask::plate::Plate,
    sampling::mix,
};
use std::f64::consts::TAU;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    pub iterations: usize,
    /// Powers of two from 2 to 256, spanning a single phase turn.
    pub levels: u16,
    /// None starts from zero delay. A seed starts from a random phase plate.
    pub seed: Option<u32>,
    /// Constrained amplitude weight m. Cells outside the target retain
    /// (1-m) of the current complex amplitude.
    pub mixing: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            iterations: 32,
            levels: 256,
            seed: Some(1),
            mixing: 0.4,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Score {
    /// Fraction of transmitted power in constrained detector cells.
    pub efficiency: f64,
    /// Relative L2 errors after matching total power in the signal region.
    pub amplitude_error: f64,
    pub intensity_error: f64,
}

impl Options {
    fn validate(self) -> Result<(), String> {
        if !self.levels.is_power_of_two()
            || !(2..=256).contains(&self.levels)
            || !(1..=512).contains(&self.iterations)
            || !(0.01..=1.).contains(&self.mixing)
        {
            return Err("Choose valid phase levels, iteration count and mixing weight.".into());
        }
        Ok(())
    }
}

pub struct Solution {
    pub grid: Grid,
    /// One byte per pixel, with 256 codes per full turn, including on
    /// devices with fewer levels. Quantization is part of the optimization.
    pub codes: Vec<u8>,
    /// Detector power per cell divided by total transmitted power.
    pub power: Vec<f64>,
    /// Entry zero is the starting plate, before the first projection.
    pub history: Vec<Score>,
    pub best: usize,
}

impl Solution {
    /// The even FFT grid samples zero at N/2. Center the plate's texels
    /// on these nodes, including the negative Nyquist sample.
    pub fn plate(&self) -> Plate {
        Plate {
            center_mm: [-0.5 * self.grid.pitch_mm(); 2],
            span_mm: self.grid.span_mm(),
            clear_outside: false,
            ..Default::default()
        }
    }
}

struct Goal {
    amplitude: Vec<Option<f64>>,
    intensity_norm2: f64,
}

impl Goal {
    fn new(values: &[Option<f64>]) -> Result<Self, String> {
        let total: f64 = values.iter().flatten().sum();
        if !total.is_finite() || total <= 0. || values.iter().flatten().any(|&x| x < 0.) {
            return Err(
                "Choose a nonempty pattern of finite, nonnegative target intensities.".into(),
            );
        }
        Ok(Self {
            amplitude: values
                .iter()
                .map(|v| v.map(|i| (i / total).sqrt()))
                .collect(),
            intensity_norm2: values.iter().flatten().map(|v| (v / total).powi(2)).sum(),
        })
    }

    fn evaluate(&self, detector: &Field) -> Score {
        let signal = || {
            detector
                .samples()
                .iter()
                .zip(&self.amplitude)
                .filter_map(|(z, a)| a.map(|goal| (z.norm_sqr(), goal)))
        };
        let efficiency: f64 = signal().map(|(p, _)| p).sum();
        if efficiency <= 1e-24 {
            return Score {
                efficiency,
                amplitude_error: std::f64::consts::SQRT_2,
                intensity_error: 1.,
            };
        }
        let mut amplitude = 0.;
        let mut intensity = 0.;
        for (power, goal) in signal() {
            let p = power / efficiency;
            amplitude += (p.sqrt() - goal).powi(2);
            intensity += (p - goal * goal).powi(2);
        }
        Score {
            efficiency: efficiency.min(1.),
            amplitude_error: amplitude.sqrt(),
            intensity_error: (intensity / self.intensity_norm2).sqrt(),
        }
    }

    fn constrain(&self, detector: &mut Field, m: f64) {
        for (z, target) in detector.samples_mut().iter_mut().zip(&self.amplitude) {
            if let Some(amplitude) = target {
                let r = z.norm();
                *z = if r > 0. { *z / r } else { C::from(1.) } * (m * amplitude);
            } else {
                *z *= 1. - m;
            }
        }
    }
}

struct Modulator<'a> {
    pupil: &'a [C],
    gain: f64,
    phase: [C; 256],
    codes: Vec<u8>,
    levels: u16,
}

impl<'a> Modulator<'a> {
    fn new(field: &'a Field, options: Options) -> Result<Self, String> {
        let pupil = field.samples();
        let norm = pupil.iter().map(C::norm_sqr).sum::<f64>().sqrt();
        if !norm.is_finite() || norm <= 0. {
            return Err(
                "No usable field reaches the phase plate. Check the source and aperture.".into(),
            );
        }
        let step = 256 / options.levels;
        let codes = (0..pupil.len())
            .map(|i| {
                options.seed.map_or(0, |seed| {
                    let hash = mix((u64::from(seed) << 32) | i as u64);
                    (((hash >> 56) as u16 / step) * step) as u8
                })
            })
            .collect();
        Ok(Self {
            pupil,
            gain: 1. / norm,
            phase: std::array::from_fn(|k| phasor(k as f64 / 256.)),
            codes,
            levels: options.levels,
        })
    }

    fn project(&mut self, back: &Field) {
        let levels = i32::from(self.levels);
        let stride = 256 / levels;
        for ((code, &z), &light) in self.codes.iter_mut().zip(back.samples()).zip(self.pupil) {
            let relative = z * light.conj();
            if relative.norm_sqr() > 0. {
                let index = (relative.arg() * f64::from(levels) / TAU).round() as i32;
                *code = (index.rem_euclid(levels) * stride) as u8;
            }
        }
    }

    fn forward(&self, work: &mut Field) {
        for ((z, &code), &light) in work
            .samples_mut()
            .iter_mut()
            .zip(&self.codes)
            .zip(self.pupil)
        {
            *z = (light * self.gain) * self.phase[usize::from(code)];
        }
        // Unit Euclidean norm on both sides. The common lens phasor and
        // area ratio cancel between forward and backward projections.
        work.fft(false);
    }
}

/// Design for one coherent scalar field incident on an ideal second lens.
/// Specify the target in detector orientation. Some(0) requires darkness,
/// None permits stray light. The number of samples matches the pupil.
/// Retain the best projected plate as a discrete iteration may stall.
pub fn design(
    pupil: &Field,
    target: &[Option<f64>],
    options: Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, Score),
) -> Result<Solution, String> {
    let grid = pupil.grid();
    if grid.size() != target.len() || grid.side() > crate::field::MAX_SIDE {
        return Err("Match the phase plate to the preview grid.".into());
    }
    options.validate()?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let goal = Goal::new(target)?;
    let mut mask = Modulator::new(pupil, options)?;
    let mut work = pupil.clone();
    let mut result = Solution {
        grid,
        codes: vec![],
        power: vec![],
        history: vec![],
        best: 0,
    };
    for step in 0..=options.iterations {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        mask.forward(&mut work);
        let score = goal.evaluate(&work);
        result.history.push(score);
        if step == 0 || score.amplitude_error < result.history[result.best].amplitude_error {
            result.best = step;
            result.codes.clone_from(&mask.codes);
            result.power.clear();
            result.power.extend(work.samples().iter().map(C::norm_sqr));
        }
        progress(step, score);
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if step == options.iterations || score.amplitude_error < 1e-12 {
            break;
        }
        goal.constrain(&mut work, options.mixing);
        work.fft(true);
        mask.project(&work);
    }
    Ok(result)
}
