//! Monophonic pitch from the dry input. A short normalized autocorrelation
//! follows moving notes. A second, longer window checks ambiguous low notes.
//! Resolve the period first, then measure individual partials so a bright
//! string does not pull the estimate up to its strongest overtone.
use rustfft::{
    Fft, FftPlanner,
    num_complex::{Complex32, Complex64},
};
use std::{collections::VecDeque, f64::consts::TAU, sync::Arc};

const FLOOR: f32 = 23.0;
const CEILING: f32 = 8600.0;
const SHORT: f32 = 0.040;
const LONG: f32 = 0.160;

#[derive(Debug, Clone, Copy)]
pub(super) struct Pitch {
    pub hz: f32,
    pub confidence: f32,
    pub age: f32,
}
pub(super) struct Detector {
    rate: f32,
    samples: VecDeque<f32>,
    short: Periodogram,
    long: Periodogram,
}
impl Detector {
    pub fn new(rate: u32) -> Self {
        let rate = rate as f32;
        let mut planner = FftPlanner::new();
        let short = Periodogram::new(&mut planner, (SHORT * rate).round() as usize);
        let long = Periodogram::new(&mut planner, (LONG * rate).round() as usize);
        Self {
            rate,
            samples: VecDeque::with_capacity(long.window),
            short,
            long,
        }
    }
    pub fn reset(&mut self) {
        self.samples.clear();
    }
    pub fn push(&mut self, x: f32) {
        if self.samples.len() == self.long.window {
            self.samples.pop_front();
        }
        self.samples.push_back(x);
    }
    pub fn estimate(&mut self) -> Option<Pitch> {
        let samples = self.samples.make_contiguous();
        if samples.len() < self.short.window {
            return None;
        }
        let latest = &samples[samples.len() - self.short.window..];
        let (mean, energy) = moments(latest);
        if energy < 1e-8 || !mean.is_finite() {
            return None;
        }
        let short = self.short.find(latest, self.rate);
        if let Some((hz, q)) = short
            && hz >= 210.
            && q > 0.945
        {
            return refine(latest, self.rate, hz, q);
        }
        // At least three cycles of a low A are needed to separate its
        // fundamental from the next partial in the refinement step.
        let long = if samples.len() >= 2 * self.short.window {
            self.long.find(samples, self.rate)
        } else {
            None
        };
        match (short, long) {
            (Some((f, q)), Some((_lf, lq))) if f > 125. && q > lq + 0.04 => {
                refine(latest, self.rate, f, q)
            }
            (_, Some((hz, q))) => refine(samples, self.rate, hz, q),
            (Some((hz, q)), _) if hz > 100. && q > 0.85 => refine(latest, self.rate, hz, q),
            _ => None,
        }
    }
}
fn moments(x: &[f32]) -> (f32, f32) {
    let mean = x.iter().sum::<f32>() / x.len() as f32;
    (
        mean,
        x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / x.len() as f32,
    )
}
struct Periodogram {
    window: usize,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    power: Vec<f32>,
    buf: Vec<Complex32>,
    scratch: Vec<Complex32>,
    energy: Vec<f64>,
    similarity: Vec<f32>,
}
impl Periodogram {
    fn new(planner: &mut FftPlanner<f32>, window: usize) -> Self {
        let n = (window * 2).next_power_of_two();
        let forward = planner.plan_fft_forward(n);
        let inverse = planner.plan_fft_inverse(n);
        let scratch = vec![
            Complex32::ZERO;
            forward
                .get_inplace_scratch_len()
                .max(inverse.get_inplace_scratch_len())
        ];
        Self {
            window,
            forward,
            inverse,
            power: vec![0.; n],
            buf: vec![Complex32::ZERO; n],
            scratch,
            energy: vec![0.; window + 1],
            similarity: vec![0.; window],
        }
    }
    // Rectangular-spectrum leakage from a strong second harmonic can bury
    // the fundamental. A separate tapered transform verifies octave choices
    // and recovers the first partial of widely spaced, stiff strings.
    fn harmonic_anchor(&mut self, x: &[f32], rate: f32, mean: f32, rough: f32) -> Option<f32> {
        let step = rate / self.buf.len() as f32;
        let nyquist = self.buf.len() / 2;
        let peak = self.power[..nyquist].iter().copied().fold(0., f32::max);
        let dominant = self.power[..nyquist].iter().position(|&p| p == peak)? as f32 * step;
        if dominant < 1000. && (dominant / rough - 1.).abs() > 0.1 {
            return None;
        }
        self.buf.fill(Complex32::ZERO);
        for (i, &sample) in x.iter().enumerate() {
            let w = 1. - (std::f32::consts::TAU * i as f32 / x.len() as f32).cos();
            self.buf[i].re = (sample - mean) * w;
        }
        self.forward
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        self.first_partial(step, x.len() as f32 / rate, rough)
    }
    fn first_partial(&self, step: f32, duration: f32, rough: f32) -> Option<f32> {
        let nyquist = self.buf.len() / 2;
        let min = (FLOOR / step).ceil() as usize;
        let mag = |i: usize| self.buf[i].norm_sqr();
        let max = (min..nyquist).map(mag).fold(0., f32::max);
        let first = (min..nyquist - 1)
            .find(|&i| mag(i) > max * 0.0016 && mag(i) > mag(i - 1) && mag(i) >= mag(i + 1))?;
        let base = first as f32 * step;
        if base * duration < 4. || base > CEILING {
            return None;
        }
        let ratio = rough / base;
        if (ratio - 2.).abs() < 0.17 || (base > 1000. && (ratio - 1.).abs() < 0.09) {
            return Some(base);
        }
        if ratio > 0.90 {
            return None;
        }
        // A missing fundamental has a first overtone followed by e.g. 1.5x,
        // not the near-integral spacing of a high string.
        let mut peaks = (first + 1..nyquist - 1)
            .filter(|&i| mag(i) > max * 0.06 && mag(i) > mag(i - 1) && mag(i) >= mag(i + 1))
            .map(|i| i as f32 / first as f32);
        if peaks.clone().any(|r| (r - 1.5).abs() < 0.04) {
            return Some(base * 0.5);
        }
        let coherent = peaks.all(|harmonic| (harmonic - harmonic.round()).abs() < 0.095 * harmonic);
        (coherent && base > 1000.).then_some(base)
    }
    fn find(&mut self, x: &[f32], rate: f32) -> Option<(f32, f32)> {
        let n = x.len();
        let max_lag = (n / 3).min((rate / FLOOR).ceil() as usize);
        let min_lag = (rate / CEILING).floor() as usize;
        let (mean, _) = moments(x);
        self.buf.fill(Complex32::ZERO);
        for (i, &sample) in x.iter().enumerate() {
            let y = sample - mean;
            self.buf[i].re = y;
            self.energy[i + 1] = self.energy[i] + f64::from(y).powi(2);
        }
        self.forward
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        let scale = 1. / self.buf.len() as f32;
        for (bin, power) in self.buf.iter_mut().zip(&mut self.power) {
            *power = bin.norm_sqr() * scale;
            *bin = Complex32::new(*power, 0.);
        }
        self.inverse
            .process_with_scratch(&mut self.buf, &mut self.scratch);
        for lag in 0..=max_lag + 1 {
            let left = self.energy[n - lag];
            let right = self.energy[n] - self.energy[lag];
            self.similarity[lag] = self.buf[lag].re / ((left * right).sqrt() as f32).max(1e-15);
        }
        let (lag, quality) = choose(&self.similarity[..=max_lag + 1], min_lag)?;
        let mut hz = rate / lag;
        if let Some(f) = self.harmonic_anchor(x, rate, mean, hz) {
            hz = f;
        }
        // At high notes a fraction of a sample is several FFT bins. Center
        // refinement on the nearest actual peak, not the blended lag of
        // inharmonic piano partials.
        let step = rate / self.power.len() as f32;
        if hz > 30. * step {
            let i = (hz / step).round() as usize;
            let span = (0.045 * hz / step).ceil() as usize;
            if let Some(peak) =
                (i - span..=i + span).max_by(|a, b| self.power[*a].total_cmp(&self.power[*b]))
                && self.power[peak] as f64 > self.energy[n] * 0.002
            {
                hz = peak as f32 * step;
            }
        }
        (FLOOR..=CEILING).contains(&hz).then_some((hz, quality))
    }
}
fn choose(scores: &[f32], minimum: usize) -> Option<(f32, f32)> {
    // A harmonic produces plausible peaks before the actual period. Keep
    // the earliest peak unless another period explains appreciably more
    // energy. Avoid locking to integer multiples of a nearly clean tone.
    let mut best = None;
    for i in minimum..scores.len() - 1 {
        let [a, b, c] = [scores[i - 1], scores[i], scores[i + 1]];
        if b < 0.63 || b <= a || b < c {
            continue;
        }
        let offset = (0.5 * (c - a) / (2. * b - a - c).max(1e-10)).clamp(-0.5, 0.5);
        let quality = (b + 0.25 * (c - a) * offset).min(1.);
        let lag = i as f32 + offset;
        let Some((previous, q)) = best else {
            best = Some((lag, quality));
            continue;
        };
        let tolerance = 0.003 + 0.23 / previous;
        if quality > q + tolerance {
            best = Some((lag, quality));
        }
    }
    best.filter(|(_, q)| *q >= 0.73)
}

fn refine(x: &[f32], rate: f32, hz: f32, confidence: f32) -> Option<Pitch> {
    let period = rate / hz;
    let available = (x.len() as f32 / period + 0.02).floor() as usize;
    let cycles = available.min((0.034 * hz).round().max(6.) as usize);
    let n = ((period * cycles as f32).round() as usize).min(x.len());
    let slice = &x[x.len() - n..];
    let (mean, power) = moments(slice);
    if power < 1e-8 {
        return None;
    }
    let mut partials = [(0., 0.); 6];
    for (i, p) in partials.iter_mut().enumerate() {
        let h = i + 1;
        let center = hz * h as f32;
        if center > rate * 0.46 {
            break;
        }
        *p = partial(slice, mean, center, rate);
        p.0 /= h as f32;
    }
    let fundamental = estimate_fundamental(&partials, hz);
    Some(Pitch {
        hz: fundamental,
        confidence,
        age: n as f32 / (2. * rate),
    })
}

/// Hann-weighted DFT at the proposed partial and the two adjacent bins.
/// For an isolated sinusoid the relative sideband imbalance yields the
/// sub-bin displacement. Aligning to whole periods rejects nearby harmonics.
fn partial(x: &[f32], mean: f32, center: f32, rate: f32) -> (f32, f32) {
    let step = Complex64::from_polar(1., TAU * center as f64 / rate as f64);
    let window = Complex64::from_polar(1., TAU / x.len() as f64);
    let mut phasor = Complex64::ONE;
    let mut taper = Complex64::ONE;
    let mut bins = [Complex64::ZERO; 3];
    for sample in x {
        let y = phasor * (f64::from(*sample - mean) * (1. - taper.re));
        bins[0] += y * taper.conj();
        bins[1] += y;
        bins[2] += y * taper;
        phasor *= step;
        taper *= window;
    }
    let [left, mid, right] = bins.map(|z| z.norm() as f32);
    let shift = 2. * (right - left) / (left + 2. * mid + right).max(1e-12);
    (center + shift * rate / x.len() as f32, mid)
}
fn estimate_fundamental(partials: &[(f32, f32); 6], rough: f32) -> f32 {
    let max = partials.iter().map(|v| v.1).fold(0., f32::max);
    let mut best = rough;
    let mut weight = 0.;
    for (i, &(freq, power)) in partials.iter().enumerate() {
        if power < max * if rough > 750. { 0.055 } else { 0.16 }
            || (freq / rough - 1.).abs() > 0.025
        {
            continue;
        }
        if i == 0 {
            return freq;
        }
        if power > weight {
            weight = power;
            best = freq;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cents(measured: f32, hz: f32) -> f32 {
        1200. * (measured / hz).log2()
    }
    fn tone(
        detector: &mut Detector,
        hz: f32,
        amp: &[f64],
        stiffness: f64,
        noise: f64,
    ) -> Option<Pitch> {
        detector.reset();
        let mut seed = 98145637u32;
        for i in 0..detector.long.window {
            let t = i as f64 / detector.rate as f64;
            let mut value = 0.;
            for (k, a) in amp.iter().enumerate() {
                let n = (k + 1) as f64;
                let f = hz as f64 * n * ((1. + stiffness * n * n) / (1. + stiffness)).sqrt();
                if f < detector.rate as f64 * 0.48 {
                    value += a * (TAU * f * t + n * 0.37).sin();
                }
            }
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            value = value * (-t * 2.).exp() + noise * (seed as f64 / u32::MAX as f64 - 0.5);
            detector.push(value as f32 + 0.02);
        }
        detector.estimate()
    }
    #[test]
    fn piano_range_at_device_rates() {
        for rate in [44100, 48000, 96000] {
            let mut d = Detector::new(rate);
            for hz in [
                27.5, 30.8677, 41.203, 55., 82.4069, 110., 146.83, 196., 220., 261.6256, 440.,
                523.251, 880., 1661.22, 2093., 3322.44, 4186.009, 6271.93, 8372.018,
            ] {
                let p = tone(&mut d, hz, &[0.7], 0., 0.001)
                    .unwrap_or_else(|| panic!("miss at {rate} {hz}"));
                assert!(cents(p.hz, hz).abs() < 0.6, "{rate} {hz} {p:?}");
                assert!(p.age > 0. && p.age <= 0.081 && p.confidence >= 0.75);
            }
        }
    }
    #[test]
    fn dominant_or_missing_fundamentals() {
        let mut d = Detector::new(48000);
        for hz in [
            27.5, 30.8677, 41.203, 55., 82.4069, 110., 196., 220., 440., 880.,
        ] {
            for pattern in [
                &[0.08, 0.8, 0.14][..],
                &[0., 0.75, 0.53, 0.29],
                &[0.2, 0.1, 0.78, 0.4, 0.5],
            ] {
                let p = tone(&mut d, hz, pattern, 0., 0.035)
                    .unwrap_or_else(|| panic!("miss {hz} {pattern:?}"));
                assert!(cents(p.hz, hz).abs() < 1., "{hz} {p:?} {pattern:?}");
            }
        }
    }
    #[test]
    fn octave_decisions_for_weak_bass_and_high_overtone_stacks() {
        for rate in [44100, 48000, 96000] {
            let mut d = Detector::new(rate);
            for (hz, shape, b) in [
                (73.416, &[0.05, 0.9, 0.03][..], 0.),
                (3520., &[0., 0.75, 0.35], 0.),
                (3951.066, &[0.33, 0.41, 0.54, 0.64, 0.76, 0.89], 0.004),
                (4186.009, &[0.33, 0.41, 0.54, 0.64, 0.76, 0.89], 0.0045),
            ] {
                let p = tone(&mut d, hz, shape, b, 0.001)
                    .unwrap_or_else(|| panic!("miss at {rate} {hz}"));
                assert!(cents(p.hz, hz).abs() < 2., "{rate} {hz} {p:?}");
            }
        }
    }
    #[test]
    fn stiff_piano_strings_report_first_partial() {
        let mut d = Detector::new(48000);
        for (hz, b) in [
            (27.5, 0.0006),
            (41.2, 0.0004),
            (110., 0.00018),
            (261.6256, 0.00035),
            (880., 0.001),
            (1760., 0.003),
            (3520., 0.005),
            (4186., 0.007),
        ] {
            let p = tone(&mut d, hz, &[0.51, 0.81, 0.36, 0.26, 0.13], b, 0.012)
                .unwrap_or_else(|| panic!("miss {hz}"));
            assert!(cents(p.hz, hz).abs() < 1.5, "{hz} {p:?}");
        }
    }
    #[test]
    fn vibrato_tracks_window_center_without_octave_jumps() {
        let mut d = Detector::new(48000);
        let mut phase = 0.;
        let hz = |t: f64| 220. * 2f64.powf(50. / 1200. * (TAU * 5.5 * t).sin());
        for i in 0..24000 {
            let t = i as f64 / 48000.;
            phase += TAU * hz(t) / 48000.;
            d.push((phase.sin() * 0.75 + (phase * 2.).sin() * 0.3) as f32);
            if i >= 8000 && i % 1000 == 0 {
                let p = d.estimate().unwrap();
                let target = hz(t - p.age as f64) as f32;
                assert!(
                    cents(p.hz, target).abs() < 4. && p.age < 0.025,
                    "{target} {p:?}"
                );
            }
        }
    }
    #[test]
    fn ignores_dc_noise_and_silence() {
        let mut d = Detector::new(48000);
        assert!(tone(&mut d, 440., &[], 0., 0.).is_none());
        assert!(tone(&mut d, 440., &[], 0., 0.3).is_none());
        assert!(tone(&mut d, 440., &[0.00001], 0., 0.).is_none());
    }
}
