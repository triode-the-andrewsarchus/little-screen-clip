//! A real-valued gain shared by L/R preserves phase and the stereo image.
//! Instead of deleting bins, estimate stationary power, soft-mask and overlap-add.
use super::Frame;
use rustfft::{Fft, FftPlanner, num_complex::Complex32};
use std::{f32::consts::TAU, sync::Arc};

struct Spectrum {
    window: Vec<f32>,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    bins: Vec<Complex32>,
}
impl Spectrum {
    fn new(n: usize) -> Self {
        let mut planner = FftPlanner::new();
        let plans = [planner.plan_fft_forward(n), planner.plan_fft_inverse(n)];
        let capacity = plans
            .iter()
            .map(|plan| plan.get_inplace_scratch_len())
            .max()
            .unwrap_or(0);
        let scratch = vec![Complex32::ZERO; capacity];
        let [forward, inverse] = plans;
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos())
            .collect();
        Self {
            window,
            forward,
            inverse,
            scratch,
            bins: vec![Complex32::ZERO; n],
        }
    }
    fn load(&mut self, samples: &[Frame], offset: isize) {
        for (i, &w) in self.window.iter().enumerate() {
            let frame = samples
                .get((offset + i as isize) as usize)
                .copied()
                .unwrap_or_default();
            // Pack two real channels into a single complex FFT. The same
            // real, conjugate-symmetric mask applies to both components.
            self.bins[i] = Complex32::new(frame[0] * w, frame[1] * w);
        }
        self.forward
            .process_with_scratch(&mut self.bins, &mut self.scratch);
    }
    fn power(&self, i: usize) -> f32 {
        // X = L + iR. Opposite-bin cross terms cancel by Hermitian symmetry.
        let opposite = if i == 0 { 0 } else { self.bins.len() - i };
        (self.bins[i].norm_sqr() + self.bins[opposite].norm_sqr()) * 0.5
    }
    fn profile(&mut self, noise: &[Frame], hop: usize) -> Vec<f32> {
        let n = self.window.len();
        let mut average = vec![0.; n / 2 + 1];
        // Uniformly spaced frames bound profile cost even for long training takes.
        let count = (1 + (noise.len() - n) / hop).min(256);
        for i in 0..count {
            let start = i * (noise.len() - n) / (count - 1).max(1);
            self.load(noise, start as isize);
            for (bin, mean) in average.iter_mut().enumerate() {
                *mean += (self.power(bin) - *mean) / (i + 1) as f32;
            }
        }
        average
    }
    fn add(&mut self, out: &mut [Frame], offset: isize, gain: &[f32]) {
        let n = self.window.len();
        // A periodic Hann applied twice at 75% overlap sums to 3/2. RustFFT
        // also leaves the inverse unnormalized. The padded boundaries receive
        // precisely the same total window weight as the interior.
        let norm = 2. / (3. * n as f32);
        for (i, z) in self.bins.iter_mut().enumerate() {
            *z *= gain[i.min(n - i)];
        }
        self.inverse
            .process_with_scratch(&mut self.bins, &mut self.scratch);
        let first = offset.min(0).unsigned_abs();
        let last = n.min((out.len() as isize - offset) as usize);
        for i in first..last {
            let pair = self.bins[i] * (self.window[i] * norm);
            let dest = &mut out[(offset + i as isize) as usize];
            dest[0] += pair.re;
            dest[1] += pair.im;
        }
    }
}
struct Mask {
    profile: Vec<f32>,
    history: Vec<f32>,
    raw: Vec<f32>,
    gain: Vec<f32>,
    floor: f32,
}
impl Mask {
    fn new(profile: Vec<f32>, strength: f32) -> Self {
        let size = profile.len();
        let floor = 10f32.powf(-strength * 1.2);
        Self {
            history: profile.clone(),
            raw: vec![0.; size],
            gain: vec![floor; size],
            profile,
            floor,
        }
    }
    fn update(&mut self, fft: &Spectrum) {
        let last = self.profile.len() - 1;
        for (i, &noise) in self.profile.iter().enumerate() {
            let power = fft.power(i);
            let average = 0.62 * self.history[i] + 0.38 * power;
            self.history[i] = average;
            // A local excess of power is evidence for the note. Let strong
            // transients through immediately, but avoid chasing noise maxima.
            let observed = average.max(0.4 * power);
            self.raw[i] = if noise <= 1e-30 {
                1.
            } else {
                (1. - 1.65 * noise / observed.max(1e-30)).max(0.)
            };
        }
        for (i, gain) in self.gain.iter_mut().enumerate() {
            let adjacent = self.raw[i.saturating_sub(1)] + self.raw[(i + 1).min(last)];
            let keep = (0.7 * self.raw[i] + 0.15 * adjacent).max(self.raw[i] * 0.98);
            let target = self.floor + (1. - self.floor) * keep;
            // Fast opening, slower closing to reduce isolated musical-noise bursts.
            *gain = target.max(0.65 * *gain + 0.35 * target);
        }
    }
}
pub(super) fn reduce(
    samples: &[Frame],
    rate: u32,
    noise: &[Frame],
    strength: f32,
) -> Result<Vec<Frame>, String> {
    let n = (rate as usize / 32).next_power_of_two().max(128);
    if noise.len() < n {
        return Err("Record at least 100 ms of background noise before reducing noise.".into());
    }
    let hop = n / 4;
    let mut fft = Spectrum::new(n);
    let mut mask = Mask::new(fft.profile(noise, hop), strength);
    let mut out = vec![[0.; 2]; samples.len()];
    for start in (0..samples.len() + n - hop).step_by(hop) {
        let offset = start as isize - (n - hop) as isize;
        fft.load(samples, offset);
        mask.update(&fft);
        fft.add(&mut out, offset, &mask.gain);
    }
    Ok(out)
}
