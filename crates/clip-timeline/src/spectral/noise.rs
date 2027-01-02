//! Learned room-tone reduction with a bounded short-time power estimate.
//! The power subtraction follows the approach of
//! [Boll (1979)](https://course.ece.cmu.edu/~ece491/homework/Boll79.pdf).

use super::analysis::WINDOW_POWER;
use serde::{Deserialize, Deserializer, Serialize, de};
use std::fmt;

use super::{Complex32, Stft};

/// Limit inference cost on long room-tone selections.
pub const MAX_PROFILE_WINDOWS: usize = 2048;
const MAX_WINDOW: usize = 32_768;

/// Mean two-sided power spectral density, sampled from DC through Nyquist.
/// The two values in each bin are the left and right powers in sample²/Hz.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub rate: u32,
    pub window: usize,
    #[serde(deserialize_with = "deserialize_power")]
    pub power: Vec<[f32; 2]>,
}

fn deserialize_power<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<[f32; 2]>, D::Error> {
    struct Power;

    impl<'de> de::Visitor<'de> for Power {
        type Value = Vec<[f32; 2]>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a bounded sequence of stereo noise powers")
        }

        fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let max_bins = MAX_WINDOW / 2 + 1;
            let mut bins = Vec::with_capacity(seq.size_hint().unwrap_or(0).min(max_bins));
            while let Some(bin) = seq.next_element()? {
                if bins.len() == max_bins {
                    return Err(de::Error::custom("Too many spectral noise bins"));
                }
                bins.push(bin);
            }
            Ok(bins)
        }
    }

    input.deserialize_seq(Power)
}

impl Profile {
    pub fn learn(
        rate: u32,
        window: usize,
        start: i64,
        frames: &[[f32; 2]],
    ) -> Result<Self, String> {
        let mut learner = Learner::new(rate, window)?;
        learner.push(start, frames)?;
        learner.finish()
    }

    pub fn valid(&self) -> bool {
        valid_format(self.rate, self.window)
            && self.power.len() == self.window / 2 + 1
            && self
                .power
                .iter()
                .flatten()
                .all(|p| p.is_finite() && *p >= 0.0)
    }

    /// Interpolates the reference in Hz. Frequencies beyond the learned
    /// Nyquist frequency have no noise estimate.
    pub fn interpolate(&self, rate: u32, window: usize) -> Result<Self, String> {
        if !self.valid() || !valid_format(rate, window) {
            return Err("Invalid spectral noise profile or destination format".into());
        }
        Ok(Self {
            rate,
            window,
            power: (0..=window / 2)
                .map(|bin| self.bin_power(bin, rate, window))
                .collect(),
        })
    }

    fn bin_power(&self, bin: usize, rate: u32, window: usize) -> [f32; 2] {
        let pos = bin as f64 * f64::from(rate) * self.window as f64
            / (window as f64 * f64::from(self.rate));
        let last = self.power.len() - 1;
        if pos > last as f64 {
            return [0.0; 2];
        }
        let first = pos as usize;
        let fraction = pos - first as f64;
        let a = self.power[first];
        let b = self.power[(first + 1).min(last)];
        std::array::from_fn(|ch| {
            let (a, b) = (f64::from(a[ch]), f64::from(b[ch]));
            (a + (b - a) * fraction) as f32
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// Maximum attenuation, in dB.
    pub reduction_db: f32,
    /// Decibels added to the estimated noise power before subtracting it.
    pub sensitivity: f32,
    /// Radius of frequency smoothing in FFT bins.
    pub smoothing: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            reduction_db: 12.0,
            sensitivity: 6.0,
            smoothing: 3,
        }
    }
}

impl Settings {
    pub fn valid(&self) -> bool {
        (0.0..=48.0).contains(&self.reduction_db)
            && (0.0..=24.0).contains(&self.sensitivity)
            && self.smoothing <= 12
    }
}

/// Builds a profile from consecutive frames of a room-tone selection.
/// Uses full analysis windows when possible. For a short selection, the
/// most complete observed window is accepted if at least half is present.
pub struct Learner {
    stft: Stft,
    scratch: Vec<[f32; 2]>,
    next: Option<i64>,
    origin: Option<i64>,
    estimate: Estimate,
}

struct Estimate {
    sum: Vec<[f64; 2]>,
    full_windows: usize,
    missing: Option<usize>,
}

impl Learner {
    pub fn new(rate: u32, window: usize) -> Result<Self, String> {
        let stft = Stft::new(rate, window)?;
        Ok(Self {
            stft,
            scratch: vec![[0.0; 2]; window],
            next: None,
            origin: None,
            estimate: Estimate {
                sum: vec![[0.0; 2]; window / 2 + 1],
                full_windows: 0,
                missing: None,
            },
        })
    }

    /// Accepts arbitrary block sizes on the same absolute frame grid as [Stft].
    /// Learns from the earliest [MAX_PROFILE_WINDOWS] complete windows.
    pub fn push(&mut self, start: i64, frames: &[[f32; 2]]) -> Result<(), String> {
        if frames.is_empty() {
            return Ok(());
        }
        let len = i64::try_from(frames.len()).map_err(|_| "Noise profile block too long")?;
        let end = start
            .checked_add(len)
            .ok_or("Noise profile frame overflow")?;
        let window = self.stft.window();
        start
            .checked_sub(window as i64)
            .ok_or("Noise profile frame underflow")?;
        if self.next.is_some_and(|next| next != start) {
            return Err("Noise profile selection must be contiguous".into());
        }
        // Keep all FFT butterflies finite even for unusual source amplitudes.
        let bound = f32::MAX / (64 * window) as f32;
        if !frames.iter().flatten().all(|sample| sample.abs() <= bound) {
            return Err("Noise profile input exceeds the finite processing range".into());
        }
        let origin = *self.origin.get_or_insert(start);
        let half = (window / 2) as i64;
        let estimate = &mut self.estimate;
        for (index, chunk) in frames.chunks(window).enumerate() {
            if estimate.full_windows >= MAX_PROFILE_WINDOWS {
                break;
            }
            let copy = &mut self.scratch[..chunk.len()];
            copy.copy_from_slice(chunk);
            self.stft.process_with_output(
                start + (index * window) as i64,
                copy,
                |center| center >= origin,
                |center, [left, right], _| {
                    let missing = origin.saturating_sub(center - half).max(0) as usize;
                    estimate.add(missing, left, right);
                    Ok(())
                },
                |_, _, _| [0.0; 2],
            )?;
        }
        self.next = Some(end);
        Ok(())
    }

    pub fn finish(self) -> Result<Profile, String> {
        let window = self.stft.window();
        let rate = self.stft.rate();
        let energy = if self.estimate.full_windows > 0 {
            self.estimate.full_windows as f64 * window as f64 * WINDOW_POWER
        } else if let Some(missing) = self.estimate.missing {
            self.stft.energy_after(missing)
        } else {
            return Err("Select at least one analysis window of room tone".into());
        };
        let scale = (f64::from(rate) * energy).recip();
        let power = self
            .estimate
            .sum
            .into_iter()
            .map(|p| p.map(|value| (value * scale).min(f64::from(f32::MAX)) as f32))
            .collect();
        Ok(Profile {
            rate,
            window,
            power,
        })
    }
}

impl Estimate {
    fn add(&mut self, missing: usize, left: &[Complex32], right: &[Complex32]) {
        if self.full_windows >= MAX_PROFILE_WINDOWS {
            return;
        }
        let initialize = self.full_windows == 0;
        if missing == 0 {
            self.full_windows += 1;
        } else if initialize {
            self.missing = Some(missing);
        }
        for ((sum, &l), &r) in self.sum.iter_mut().zip(left).zip(right) {
            let [a, b] = [complex_power(l), complex_power(r)];
            if initialize {
                *sum = [a, b];
            } else {
                sum[0] += a;
                sum[1] += b;
            }
        }
    }
}

/// Reusable, stereo-linked spectral gain bank. All storage is allocated by
/// [Self::new]. Apply before other edits in the same [Stft] callback.
pub struct Reduction {
    bins: Vec<Bin>,
    target: Vec<Target>,
    last: Option<i64>,
    hop: i64,
    floor: f32,
    radius: usize,
    power_response: f64,
    opening: f32,
    closing: f32,
}

struct Target {
    weight: f64,
    gain: f32,
}

struct Bin {
    noise: f64,
    observed: f64,
    gain: f32,
}

impl Reduction {
    pub fn new(
        profile: &Profile,
        settings: Settings,
        rate: u32,
        window: usize,
    ) -> Result<Self, String> {
        if !profile.valid() || !settings.valid() || !valid_format(rate, window) {
            return Err("Invalid spectral noise reduction format or settings".into());
        }
        let hop = window / 4;
        let delta = hop as f64 * 1000.0 / f64::from(rate);
        let response = |ms: f64| -(-delta / ms).exp_m1();
        let reference = f64::from(rate)
            * window as f64
            * WINDOW_POWER
            * 10.0_f64.powf(f64::from(settings.sensitivity) / 10.0);
        let bins: Vec<_> = (0..=window / 2)
            .map(|bin| {
                let [l, r] = profile.bin_power(bin, rate, window);
                Bin {
                    noise: (f64::from(l) + f64::from(r)) * reference,
                    observed: 0.0,
                    gain: 1.0,
                }
            })
            .collect();
        Ok(Self {
            // Weight smoothing by the learned noise amplitude. Averaging in
            // unweighted silent bins would let a narrow hum through again.
            target: bins
                .iter()
                .map(|bin| Target {
                    weight: bin.noise.sqrt(),
                    gain: 1.,
                })
                .collect(),
            bins,
            last: None,
            hop: hop as i64,
            floor: 10.0_f32.powf(-settings.reduction_db / 20.0),
            radius: usize::from(settings.smoothing),
            power_response: response(38.0),
            opening: response(7.0) as f32,
            closing: response(42.0) as f32,
        })
    }

    pub fn reset(&mut self) {
        self.last = None;
        for bin in &mut self.bins {
            bin.observed = 0.0;
            bin.gain = 1.0;
        }
    }

    /// Applies one real gain per bin to both channels to preserve phase and
    /// stereo balance. Discontinuous STFT centers reset the gain history.
    pub fn apply(&mut self, center: i64, left: &mut [Complex32], right: &mut [Complex32]) {
        if self.floor == 1.0 || left.len() != self.bins.len() || right.len() != self.bins.len() {
            return;
        }
        if self.last.and_then(|last| last.checked_add(self.hop)) != Some(center) {
            self.reset();
        }
        self.last = Some(center);
        self.detect(left, right);
        self.apply_gains(left, right);
    }

    fn detect(&mut self, left: &[Complex32], right: &[Complex32]) {
        for (((bin, target), &l), &r) in self
            .bins
            .iter_mut()
            .zip(&mut self.target)
            .zip(left)
            .zip(right)
        {
            let power = complex_power(l) + complex_power(r);
            bin.observed += (power - bin.observed) * self.power_response;
            // Allow prominent onsets through before the average can catch up.
            let observed = bin.observed.max(power * 0.42).max(1e-38);
            let clean = (1.0 - bin.noise / observed).max(0.0).sqrt() as f32;
            target.gain = self.floor + (1.0 - self.floor) * clean;
        }
    }

    fn apply_gains(&mut self, left: &mut [Complex32], right: &mut [Complex32]) {
        let (mut sum, mut total) = (0.0, 0.0);
        let mut begin = 0;
        let mut end = 0;
        for (index, ((bin, l), r)) in self.bins.iter_mut().zip(left).zip(right).enumerate() {
            let next_begin = index.saturating_sub(self.radius);
            let next_end = (index + self.radius + 1).min(self.target.len());
            for t in &self.target[end..next_end] {
                sum += f64::from(t.gain) * t.weight;
                total += t.weight;
            }
            for t in &self.target[begin..next_begin] {
                sum -= f64::from(t.gain) * t.weight;
                total -= t.weight;
            }
            begin = next_begin;
            end = next_end;
            if bin.noise == 0.0 {
                continue;
            }
            let raw = self.target[index].gain;
            let smooth = if total >= self.target[index].weight * 0.5 {
                (sum / total) as f32
            } else {
                raw
            };
            // Protect a clearly audible tone from neighboring noise bins.
            let protection = ((raw - 0.85) / 0.15).clamp(0.0, 1.0);
            let target = (smooth + (raw - smooth) * protection).clamp(self.floor, 1.0);
            let response = if target > bin.gain {
                self.opening
            } else {
                self.closing
            };
            bin.gain += (target - bin.gain) * response;
            *l *= bin.gain;
            *r *= bin.gain;
        }
    }
}

fn valid_format(rate: u32, window: usize) -> bool {
    (1000..=768_000).contains(&rate)
        && (64..=MAX_WINDOW).contains(&window)
        && window.is_power_of_two()
}

fn complex_power(value: Complex32) -> f64 {
    let re = f64::from(value.re);
    let im = f64::from(value.im);
    let power = re * re + im * im;
    if power.is_finite() { power } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 48_000;
    const WINDOW: usize = 2048;

    fn noise(length: usize, seed: u32) -> Vec<[f32; 2]> {
        let mut state = seed;
        (0..length)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                let sample = ((state as f64 / f64::from(u32::MAX)) * 2.0 - 1.0) as f32 * 0.06;
                [sample, -sample * 0.5]
            })
            .collect()
    }

    fn test_profile() -> Profile {
        Profile::learn(RATE, WINDOW, 731, &noise(24_576, 211)).unwrap()
    }

    fn tone(index: usize) -> f32 {
        (TAU * 1500.0 * index as f64 / f64::from(RATE)).sin() as f32
    }

    fn rms(frames: &[[f32; 2]]) -> f32 {
        (frames.iter().map(|f| f[0] * f[0]).sum::<f32>() / frames.len() as f32).sqrt()
    }

    fn tone_amplitude(frames: &[[f32; 2]], offset: usize) -> f32 {
        let amplitude = frames
            .iter()
            .enumerate()
            .map(|(i, frame)| frame[0] * tone(i + offset))
            .sum::<f32>();
        amplitude * 2.0 / frames.len() as f32
    }

    #[test]
    fn training_preserves_channel_power_and_absolute_alignment() {
        let samples = noise(24_576, 211);
        let mut learner = Learner::new(RATE, WINDOW).unwrap();
        let start = -713_i64;
        for (index, chunk) in samples.chunks(347).enumerate() {
            learner.push(start + (index * 347) as i64, chunk).unwrap();
        }
        let fragmented = learner.finish().unwrap();
        assert_eq!(
            fragmented,
            Profile::learn(RATE, WINDOW, start, &samples).unwrap()
        );
        assert!(fragmented.valid());
        let mean =
            fragmented.power.iter().map(|p| p[0]).sum::<f32>() / fragmented.power.len() as f32;
        let reference = 0.06_f32.powi(2) / 3.0 / RATE as f32;
        assert!((mean / reference - 1.0).abs() < 0.1);
        for [left, right] in fragmented.power {
            assert!((right - left / 4.0).abs() < 1e-14);
        }
    }

    #[test]
    fn short_off_grid_selection_uses_a_power_corrected_partial_window() {
        let frames = noise(WINDOW, 71);
        let profile = Profile::learn(RATE, WINDOW, 167, &frames).unwrap();
        let mean = profile.power.iter().map(|p| p[0]).sum::<f32>() / profile.power.len() as f32;
        let reference = 0.06_f32.powi(2) / 3.0 / RATE as f32;
        assert!((mean / reference - 1.0).abs() < 0.15);
        assert!(Profile::learn(RATE, WINDOW, 167, &frames[..240]).is_err());
    }

    #[test]
    fn interpolation_preserves_psd_and_does_not_invent_high_band_power() {
        let profile = Profile {
            rate: 24_000,
            window: 256,
            power: (0..=128).map(|bin| [bin as f32 * 1e-6, 1e-6]).collect(),
        };
        let high_rate = profile.interpolate(48_000, 1024).unwrap();
        assert_eq!(high_rate.power[200], profile.power[100]);
        assert!((high_rate.power[201][0] - 100.5e-6).abs() < 2e-11);
        assert_eq!(high_rate.power[256], profile.power[128]);
        assert_eq!(high_rate.power[257], [0.0; 2]);
        assert_eq!(high_rate.power[512], [0.0; 2]);
    }

    #[test]
    fn profile_round_trips_and_bounds_deserialization() {
        let profile = test_profile();
        let saved = serde_json::to_vec(&profile).unwrap();
        assert_eq!(serde_json::from_slice::<Profile>(&saved).unwrap(), profile);

        let oversized = Profile {
            window: MAX_WINDOW,
            power: vec![[0.0; 2]; MAX_WINDOW / 2 + 2],
            ..profile
        };
        let invalid = serde_json::to_vec(&oversized).unwrap();
        assert!(serde_json::from_slice::<Profile>(&invalid).is_err());
    }

    #[test]
    fn recorded_signature_reduces_noise_without_changing_tone_or_stereo_ratio() {
        let mut source = noise(36_864, 1001);
        for (i, frame) in source.iter_mut().enumerate().skip(16_384) {
            let note = tone(i) * 0.3;
            frame[0] += note;
            frame[1] -= note * 0.5;
        }
        let mut frames = source.clone();
        frames.resize(source.len() + WINDOW, [0.0; 2]);
        let mut stft = Stft::new(RATE, WINDOW).unwrap();
        let mut reducer =
            Reduction::new(&test_profile(), Settings::default(), RATE, WINDOW).unwrap();
        for (index, chunk) in frames.chunks_mut(379).enumerate() {
            stft.process((index * 379) as i64 - 439, chunk, |center, left, right| {
                reducer.apply(center, left, right);
            })
            .unwrap();
        }
        let aligned = &frames[WINDOW..];
        let quiet = 6144..14_336;
        let amplitude_ratio = rms(&aligned[quiet.clone()]) / rms(&source[quiet]);
        assert!(amplitude_ratio < 0.40, "noise RMS ratio {amplitude_ratio}");
        let steady = 24_576..32_768;
        let previous = tone_amplitude(&source[steady.clone()], steady.start);
        let enhanced = tone_amplitude(&aligned[steady.clone()], steady.start);
        assert!(
            (enhanced / previous - 1.0).abs() < 0.035,
            "tone ratio {}",
            enhanced / previous
        );
        assert!(
            aligned
                .iter()
                .all(|frame| (frame[1] + frame[0] * 0.5).abs() < 1e-6)
        );
    }

    #[test]
    fn zero_attenuation_high_bins_and_invalid_settings_are_handled() {
        let profile = Profile {
            rate: 24_000,
            window: 1024,
            power: vec![[1e-7; 2]; 513],
        };
        let settings = Settings {
            reduction_db: 0.0,
            ..Settings::default()
        };
        let mut bypass = Reduction::new(&profile, settings, RATE, 1024).unwrap();
        let mut reducer = Reduction::new(&profile, Settings::default(), RATE, 1024).unwrap();
        let source = Complex32::new(0.15, -0.05);
        let mut left = vec![source; 513];
        let mut right = left.clone();
        bypass.apply(0, &mut left, &mut right);
        assert!(left.iter().chain(&right).all(|&value| value == source));
        for center in (0..8192).step_by(256) {
            left[10] = source;
            right[10] = source;
            reducer.apply(center, &mut left, &mut right);
        }
        assert!(left[10].norm() < source.norm() * 0.35);
        assert_eq!(left[384], source);
        assert_eq!(right[384], source);
        assert!(
            !Settings {
                sensitivity: f32::NAN,
                ..Settings::default()
            }
            .valid()
        );
        assert!(
            !Profile {
                power: vec![[1.0; 2]],
                ..profile
            }
            .valid()
        );
        assert!(Learner::new(RATE, 65).is_err());
    }
}
