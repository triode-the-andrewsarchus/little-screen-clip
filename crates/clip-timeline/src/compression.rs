//! Stereo dynamics and optional saturation for the timeline's native compressor.
//!
//! The gain computer and detector design refer to Giannoulis, Massberg and Reiss
//! ([2012](https://joshreiss.github.io/documents/2012/GiannoulisMassbergReiss-dynamicrangecompression-JAES2012.pdf)).
//! The saturation stage applies antiderivative antialiasing to the nonlinear
//! residual using the approach of Parker, Zavalishin and Le Bivic
//! ([2016](https://dafx.de/paper-archive/2016/dafxpapers/20-DAFx-16_paper_41-PN.pdf)).

use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Model {
    Clean,
    Fet,
    Optical,
    Bus,
    VariMu,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub model: Model,
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    pub mix: f32,
    pub sidechain_hz: f32,
    pub drive_db: f32,
    pub link: f32,
    pub auto_release: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self::preset(Model::Clean)
    }
}

impl Settings {
    pub const fn preset(model: Model) -> Self {
        let clean = Self {
            model,
            threshold_db: -18.0,
            ratio: 2.0,
            attack_ms: 12.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
            mix: 1.0,
            sidechain_hz: 0.0,
            drive_db: 0.0,
            link: 1.0,
            auto_release: false,
        };
        match model {
            Model::Clean => clean,
            Model::Fet => Self {
                threshold_db: -20.0,
                ratio: 4.0,
                attack_ms: 0.35,
                release_ms: 75.0,
                knee_db: 2.0,
                sidechain_hz: 45.0,
                drive_db: 5.0,
                ..clean
            },
            Model::Optical => Self {
                threshold_db: -24.0,
                ratio: 3.0,
                attack_ms: 14.0,
                release_ms: 230.0,
                knee_db: 12.0,
                sidechain_hz: 55.0,
                drive_db: 2.5,
                auto_release: true,
                ..clean
            },
            Model::Bus => Self {
                threshold_db: -15.0,
                ratio: 2.0,
                attack_ms: 20.0,
                release_ms: 110.0,
                knee_db: 4.0,
                sidechain_hz: 90.0,
                drive_db: 1.5,
                auto_release: true,
                ..clean
            },
            Model::VariMu => Self {
                threshold_db: -20.0,
                ratio: 2.4,
                attack_ms: 24.0,
                release_ms: 300.0,
                knee_db: 16.0,
                sidechain_hz: 65.0,
                drive_db: 3.5,
                auto_release: true,
                ..clean
            },
        }
    }

    /// Steady-state input versus gain reduction for linked channels. Excludes
    /// detector filtering, drive, makeup and dry/wet. Feedback models need the
    /// fixed point of the same gain computer that processes samples.
    pub fn transfer(self, external: bool) -> impl Fn(f32) -> f32 {
        let c = Controls::new(self, 48_000.);
        let feedback = if external { 0. } else { c.feedback };
        move |level| {
            let level = f64::from(level);
            let mut hi = c.reduction(level, feedback).0;
            if feedback == 0. || hi == 0. {
                return hi as f32;
            }
            let mut lo = 0.;
            for _ in 0..18 {
                let mid = (lo + hi) * 0.5;
                if c.reduction(level - feedback * mid, feedback).0 > mid {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            hi as f32
        }
    }

    pub fn valid(&self) -> bool {
        [
            (self.threshold_db, -80.0..=0.0),
            (self.ratio, 1.0..=20.0),
            (self.attack_ms, 0.05..=250.0),
            (self.release_ms, 5.0..=3000.0),
            (self.knee_db, 0.0..=24.0),
            (self.makeup_db, -24.0..=24.0),
            (self.mix, 0.0..=1.0),
            (self.sidechain_hz, 0.0..=500.0),
            (self.drive_db, 0.0..=24.0),
            (self.link, 0.0..=1.0),
        ]
        .into_iter()
        .all(|(value, range)| range.contains(&value))
    }
}

/// A continuous stereo processor. Each call advances the detector by the length of the block.
pub struct Compressor {
    settings: Settings,
    rate: f64,
    current: Controls,
    target: Controls,
    ramp_frames: u32,
    detector_rates: DetectorRates,
    channels: [Channel; 2],
    reduction_db: f64,
}

impl Compressor {
    /// Creates an uncharged detector at the supplied sample rate.
    pub fn new(settings: Settings, rate: u32) -> Self {
        let settings = if settings.valid() {
            settings
        } else {
            Settings::default()
        };
        let rate = f64::from(rate.clamp(1000, 768_000));
        let controls = Controls::new(settings, rate);
        Self {
            settings,
            rate,
            current: controls,
            target: controls,
            ramp_frames: 0,
            detector_rates: DetectorRates {
                peak_decay: 1.0 - response(7.0, rate),
                rms: response(16.0, rate),
                memory: response(220.0, rate),
            },
            channels: [Channel::new(), Channel::new()],
            reduction_db: 0.0,
        }
    }

    /// Ramps valid parameter changes over 10 ms while retaining detector history.
    pub fn update(&mut self, settings: Settings) {
        if settings == self.settings || !settings.valid() {
            return;
        }
        self.settings = settings;
        self.target = Controls::new(settings, self.rate);
        self.ramp_frames = (0.01 * self.rate).round() as u32;
    }

    /// Processes stereo frames in place. An external key is aligned to the
    /// beginning of the block and is silent for any missing frames.
    pub fn process(&mut self, data: &mut [[f32; 2]], sidechain: Option<&[[f32; 2]]>) {
        for (index, frame) in data.iter_mut().enumerate() {
            if self.ramp_frames != 0 {
                if self.ramp_frames == 1 {
                    self.current = self.target;
                } else {
                    self.current
                        .approach(self.target, 1.0 / f64::from(self.ramp_frames));
                }
                self.ramp_frames -= 1;
            }
            let input = frame.map(finite_sample);
            let (key, feedback) = match sidechain {
                Some(external) => (
                    external
                        .get(index)
                        .copied()
                        .unwrap_or_default()
                        .map(finite_sample),
                    0.0,
                ),
                None => (input, self.current.feedback),
            };
            let reductions: [f64; 2] = std::array::from_fn(|channel| {
                self.channels[channel].detect(
                    key[channel],
                    &self.current,
                    self.detector_rates,
                    feedback,
                )
            });
            self.reduction_db = reductions[0].max(reductions[1]);
            for (index, (channel, output)) in self.channels.iter_mut().zip(frame).enumerate() {
                let reduction = lerp(reductions[index], self.reduction_db, self.current.link);
                channel.feedback_gain = linear_gain(-reduction * self.current.feedback);
                let dry = input[index];
                let wet = channel.saturate(dry, self.current.drive)
                    * self.current.makeup
                    * linear_gain(-reduction);
                *output = lerp(dry, wet, self.current.mix)
                    .clamp(-f64::from(f32::MAX), f64::from(f32::MAX))
                    as f32;
            }
        }
    }

    /// The strongest channel's gain reduction in dB, before makeup and the blend.
    pub fn reduction_db(&self) -> f32 {
        self.reduction_db as f32
    }
}

struct Profile {
    feedback: f64,
    rms_weight: f64,
    recovery_multiplier: f64,
    ratio_bend: f64,
    drive: f64,
}

impl Model {
    fn profile(self) -> Profile {
        match self {
            Self::Clean => Profile {
                feedback: 0.0,
                rms_weight: 0.0,
                recovery_multiplier: 2.0,
                ratio_bend: 0.0,
                drive: 0.45,
            },
            Self::Fet => Profile {
                feedback: 0.68,
                rms_weight: 0.0,
                recovery_multiplier: 1.8,
                ratio_bend: 0.0,
                drive: 0.82,
            },
            Self::Optical => Profile {
                feedback: 0.76,
                rms_weight: 1.0,
                recovery_multiplier: 5.5,
                ratio_bend: 0.0,
                drive: 0.45,
            },
            Self::Bus => Profile {
                feedback: 0.0,
                rms_weight: 0.68,
                recovery_multiplier: 3.0,
                ratio_bend: 0.0,
                drive: 0.32,
            },
            Self::VariMu => Profile {
                feedback: 0.82,
                rms_weight: 0.90,
                recovery_multiplier: 3.8,
                ratio_bend: 2.0,
                drive: 0.70,
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Controls {
    threshold_db: f64,
    ratio: f64,
    knee_db: f64,
    attack: f64,
    release: f64,
    slow_release: f64,
    makeup: f64,
    mix: f64,
    drive: f64,
    link: f64,
    high_pass_mix: f64,
    low_pass_coefficient: f64,
    feedback: f64,
    rms_weight: f64,
    ratio_bend: f64,
}

impl Controls {
    fn reduction(&self, level: f64, feedback: f64) -> (f64, f64) {
        let over = soft_knee(level - self.threshold_db, self.knee_db);
        let ratio = 1. + (self.ratio - 1.) * (1. + self.ratio_bend * over / (over + 12.));
        let feedforward = 1. - ratio.recip();
        // Compensate for the smaller overshoot at a feedback detector.
        let slope = feedforward / (1. - feedback * feedforward);
        ((slope * over).min(120.), slope)
    }

    fn new(settings: Settings, rate: f64) -> Self {
        let profile = settings.model.profile();
        let release = f64::from(settings.release_ms);
        let recovery = if settings.auto_release {
            profile.recovery_multiplier
        } else {
            1.0
        };
        let high_pass_hz = f64::from(settings.sidechain_hz).clamp(1.0, rate * 0.45);
        Self {
            threshold_db: f64::from(settings.threshold_db),
            ratio: f64::from(settings.ratio),
            knee_db: f64::from(settings.knee_db),
            attack: response(f64::from(settings.attack_ms), rate),
            release: response(release, rate),
            slow_release: response(release * recovery, rate),
            makeup: linear_gain(f64::from(settings.makeup_db)),
            mix: f64::from(settings.mix),
            drive: (linear_gain(f64::from(settings.drive_db)) - 1.0) * profile.drive,
            link: f64::from(settings.link),
            high_pass_mix: f64::from(settings.sidechain_hz > 0.0),
            low_pass_coefficient: -(-TAU * high_pass_hz / rate).exp_m1(),
            feedback: profile.feedback,
            rms_weight: profile.rms_weight,
            ratio_bend: profile.ratio_bend,
        }
    }

    fn approach(&mut self, target: Self, fraction: f64) {
        *self = Self {
            threshold_db: lerp(self.threshold_db, target.threshold_db, fraction),
            ratio: lerp(self.ratio, target.ratio, fraction),
            knee_db: lerp(self.knee_db, target.knee_db, fraction),
            attack: lerp(self.attack, target.attack, fraction),
            release: lerp(self.release, target.release, fraction),
            slow_release: lerp(self.slow_release, target.slow_release, fraction),
            makeup: lerp(self.makeup, target.makeup, fraction),
            mix: lerp(self.mix, target.mix, fraction),
            drive: lerp(self.drive, target.drive, fraction),
            link: lerp(self.link, target.link, fraction),
            high_pass_mix: lerp(self.high_pass_mix, target.high_pass_mix, fraction),
            low_pass_coefficient: lerp(
                self.low_pass_coefficient,
                target.low_pass_coefficient,
                fraction,
            ),
            feedback: lerp(self.feedback, target.feedback, fraction),
            rms_weight: lerp(self.rms_weight, target.rms_weight, fraction),
            ratio_bend: lerp(self.ratio_bend, target.ratio_bend, fraction),
        };
    }
}

#[derive(Clone, Copy)]
struct DetectorRates {
    peak_decay: f64,
    rms: f64,
    memory: f64,
}

struct Channel {
    detector_low: f64,
    peak_power: f64,
    rms_power: f64,
    reduction_db: f64,
    feedback_gain: f64,
    sustained: f64,
    previous_sample: f64,
}

impl Channel {
    fn new() -> Self {
        Self {
            detector_low: 0.0,
            peak_power: 0.0,
            rms_power: 0.0,
            reduction_db: 0.0,
            feedback_gain: 1.0,
            sustained: 0.0,
            previous_sample: 0.0,
        }
    }

    fn detect(
        &mut self,
        key: f64,
        controls: &Controls,
        rates: DetectorRates,
        feedback: f64,
    ) -> f64 {
        const FLOOR: f64 = 1e-24;
        let sensed = if feedback > 0.0 {
            key * self.feedback_gain
        } else {
            key
        };
        self.detector_low = lerp(self.detector_low, sensed, controls.low_pass_coefficient);
        let side = sensed - self.detector_low * controls.high_pass_mix;
        let power = side * side;
        self.peak_power = power.max(self.peak_power * rates.peak_decay).max(FLOOR);
        self.rms_power = lerp(self.rms_power, power, rates.rms).max(FLOOR);
        let level = 10.0 * lerp(self.peak_power, self.rms_power, controls.rms_weight).log10();
        let (target, slope) = controls.reduction(level, feedback);
        // A detector tail can keep the release target up after the input stops.
        // Feed the slower memory only while the signal is present.
        let signal = (power / self.rms_power).min(1.0);
        self.sustained = lerp(
            self.sustained,
            signal * (target / 10.0).min(1.0),
            rates.memory,
        );
        let response = if target > self.reduction_db {
            controls.attack
        } else {
            lerp(controls.release, controls.slow_release, self.sustained)
        } / (1.0 + feedback * slope);
        self.reduction_db = lerp(self.reduction_db, target, response);
        if self.reduction_db < 1e-8 {
            self.reduction_db = 0.0;
        }
        self.reduction_db
    }

    fn saturate(&mut self, sample: f64, drive: f64) -> f64 {
        let previous = std::mem::replace(&mut self.previous_sample, sample);
        if drive == 0.0 {
            return sample;
        }
        // The integral of x / sqrt(1 + (drive * x)^2) gives a divided
        // difference that (after rationalizing) is stable even when x equals
        // the previous sample. Apply it only to the nonlinear residual so
        // the linear term stays on the current sample at every drive setting.
        let a = sample * drive;
        let b = previous * drive;
        let sum = (1.0 + a * a).sqrt() + (1.0 + b * b).sqrt();
        sample + (sample + previous) * (sum.recip() - 0.5)
    }
}

fn soft_knee(over: f64, width: f64) -> f64 {
    let half = width * 0.5;
    if over >= half {
        over
    } else if over <= -half {
        0.0
    } else {
        (over + half).powi(2) / (2.0 * width)
    }
}

fn response(milliseconds: f64, rate: f64) -> f64 {
    -(-1000.0 / (milliseconds * rate)).exp_m1()
}

fn linear_gain(db: f64) -> f64 {
    (db * (std::f64::consts::LOG2_10 / 20.0)).exp2()
}

fn lerp(from: f64, to: f64, fraction: f64) -> f64 {
    from + (to - from) * fraction
}

fn finite_sample(sample: f32) -> f64 {
    if sample.is_finite() {
        f64::from(sample)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn curve(model: Model) -> Settings {
        Settings {
            model,
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 10.0,
            knee_db: 0.0,
            ..Settings::default()
        }
    }

    #[test]
    fn displayed_reduction_follows_the_detectors_including_the_soft_knee() {
        for model in [
            Model::Clean,
            Model::Bus,
            Model::Fet,
            Model::Optical,
            Model::VariMu,
        ] {
            let s = Settings {
                knee_db: 7.,
                ..curve(model)
            };
            let transfer = s.transfer(false);
            for db in [-24., -20., -3.] {
                let mut compressor = Compressor::new(s, RATE);
                let mut input = vec![[linear_gain(db) as f32; 2]; RATE as usize];
                compressor.process(&mut input, None);
                assert!(
                    (compressor.reduction_db() - transfer(db as f32)).abs() < 0.02,
                    "{model:?} at {db}"
                );
            }
        }
    }

    #[test]
    fn feedforward_and_feedback_reach_the_requested_ratio() {
        for model in [Model::Clean, Model::Fet, Model::Optical, Model::Bus] {
            let mut compressor = Compressor::new(curve(model), RATE);
            let mut frames = vec![[1.0; 2]; RATE as usize];
            compressor.process(&mut frames, None);
            assert!(
                (compressor.reduction_db() - 15.0).abs() < 0.1,
                "{model:?}: {}",
                compressor.reduction_db()
            );
            assert!((frames.last().unwrap()[0] - 10.0_f32.powf(-0.75)).abs() < 0.003);
        }
    }

    #[test]
    fn attack_is_rate_independent_and_no_buffer_is_delayed() {
        for rate in [8000, 44_100, 96_000] {
            let mut compressor = Compressor::new(curve(Model::Clean), rate);
            let mut frames = vec![[1.0; 2]; (rate / 100) as usize];
            compressor.process(&mut frames, None);
            assert!(frames[0][0] > 0.9);
            assert!((compressor.reduction_db() - 15.0 * (1.0 - (-1.0_f32).exp())).abs() < 0.001);
            let mut quiet = [[0.01, -0.01]; 7];
            let unity = Settings {
                ratio: 1.0,
                ..Settings::default()
            };
            let mut unity = Compressor::new(unity, rate);
            unity.process(&mut quiet, None);
            assert_eq!(quiet, [[0.01, -0.01]; 7]);
        }
    }

    #[test]
    fn full_stereo_link_preserves_balance() {
        let probe = |link| {
            let settings = Settings {
                link,
                ..curve(Model::Clean)
            };
            let mut compressor = Compressor::new(settings, RATE);
            let mut frames = vec![[0.8, -0.02]; 6000];
            compressor.process(&mut frames, None);
            *frames.last().unwrap()
        };
        let independent = probe(0.0);
        let linked = probe(1.0);
        assert_eq!(independent[1], -0.02);
        assert_eq!(independent[0], linked[0]);
        assert!((linked[0] / 0.8 - linked[1] / -0.02).abs() < 1e-6);
    }

    #[test]
    fn external_key_ducks_quiet_audio_and_silence_remains_a_key() {
        let settings = curve(Model::Fet);
        let mut compressor = Compressor::new(settings, RATE);
        let mut frames = vec![[0.02; 2]; 8000];
        let key = vec![[0.8; 2]; frames.len()];
        compressor.process(&mut frames, Some(&key));
        assert!(compressor.reduction_db() > 12.0);
        assert!(frames.last().unwrap()[0] < 0.006);

        let mut compressor = Compressor::new(settings, RATE);
        let mut frames = vec![[0.8; 2]; 8000];
        compressor.process(&mut frames, Some(&[]));
        assert_eq!(frames.last(), Some(&[0.8; 2]));
        assert_eq!(compressor.reduction_db(), 0.0);
    }

    #[test]
    fn sidechain_high_pass_reduces_bass_triggering() {
        let probe = |frequency: f64, sidechain_hz| {
            let settings = Settings {
                sidechain_hz,
                ..curve(Model::Clean)
            };
            let mut compressor = Compressor::new(settings, RATE);
            let mut frames: Vec<_> = (0..8000)
                .map(|index| {
                    let phase = TAU * frequency * f64::from(index) / f64::from(RATE);
                    [(0.6 * phase.sin()) as f32; 2]
                })
                .collect();
            compressor.process(&mut frames, None);
            compressor.reduction_db()
        };
        assert!(probe(30.0, 0.0) - probe(30.0, 120.0) > 7.0);
        assert!((probe(2000.0, 0.0) - probe(2000.0, 120.0)).abs() < 0.2);
    }

    #[test]
    fn program_release_recovers_more_slowly_after_sustained_compression() {
        let recovery = |milliseconds, auto_release| {
            let settings = Settings {
                auto_release,
                attack_ms: 4.0,
                release_ms: 100.0,
                ..curve(Model::Optical)
            };
            let mut compressor = Compressor::new(settings, RATE);
            let mut input = vec![[1.0; 2]; (RATE * milliseconds / 1000) as usize];
            compressor.process(&mut input, None);
            let held = compressor.reduction_db();
            let mut tail = vec![[0.0; 2]; 6000];
            compressor.process(&mut tail, None);
            compressor.reduction_db() / held
        };
        let sustained = recovery(800, true);
        let accent = recovery(55, true);
        let manual = recovery(800, false);
        assert!(
            sustained - accent > 0.18,
            "Sustained {sustained}, accent {accent}"
        );
        assert!(
            sustained - manual > 0.15,
            "Sustained {sustained}, manual {manual}"
        );
    }

    #[test]
    fn saturation_reduces_the_folded_third_harmonic() {
        const LENGTH: usize = 4096;
        const TONE_BIN: usize = 1450;
        const ALIAS_BIN: usize = 3 * TONE_BIN - LENGTH;
        let tone = |phase: f64| 0.75 * (TAU * TONE_BIN as f64 * phase / LENGTH as f64).sin();
        let drive: f64 = 2.5;
        let mut channel = Channel::new();
        channel.saturate(tone(-1.0), drive);
        let mut reference = [0.0_f64; 2];
        let mut band_limited = [0.0_f64; 2];
        for i in 0..LENGTH {
            let phase = TAU * ALIAS_BIN as f64 * i as f64 / LENGTH as f64;
            let sample = tone(i as f64);
            let naive = sample / (1.0 + (sample * drive).powi(2)).sqrt();
            let filtered = channel.saturate(sample, drive);
            let (sine, cosine) = phase.sin_cos();
            reference[0] += naive * sine;
            reference[1] += naive * cosine;
            band_limited[0] += filtered * sine;
            band_limited[1] += filtered * cosine;
        }
        assert!(band_limited[0].hypot(band_limited[1]) < 0.65 * reference[0].hypot(reference[1]));
    }

    #[test]
    fn parameter_updates_ramp_and_survive_block_boundaries() {
        let mut whole = Compressor::new(
            Settings {
                ratio: 1.0,
                ..Settings::default()
            },
            RATE,
        );
        let mut split = Compressor::new(
            Settings {
                ratio: 1.0,
                ..Settings::default()
            },
            RATE,
        );
        let settings = Settings {
            makeup_db: -12.0,
            ..Settings::preset(Model::VariMu)
        };
        whole.update(settings);
        split.update(settings);
        let mut whole_frames = [[0.5; 2]; 640];
        let mut split_frames = whole_frames;
        whole.process(&mut whole_frames, None);
        for block in split_frames.chunks_mut(61) {
            split.process(block, None);
        }
        assert_eq!(whole_frames, split_frames);
        assert!(whole_frames[0][0] > 0.49);
        assert!(whole_frames.last().unwrap()[0] < 0.15);
    }

    #[test]
    fn presets_are_valid_and_extreme_input_remains_finite() {
        for model in [
            Model::Clean,
            Model::Fet,
            Model::Optical,
            Model::Bus,
            Model::VariMu,
        ] {
            assert!(Settings::preset(model).valid());
            let settings = Settings {
                attack_ms: 0.05,
                ratio: 20.0,
                drive_db: 24.0,
                threshold_db: -80.0,
                ..Settings::preset(model)
            };
            let mut compressor = Compressor::new(settings, 1000);
            let mut frames = [[f32::MAX, f32::NAN]; 512];
            compressor.process(&mut frames, None);
            assert!(frames.into_iter().flatten().all(f32::is_finite));
            assert!((0.0..=120.0).contains(&compressor.reduction_db()));
        }
        assert!(
            !Settings {
                threshold_db: f32::NAN,
                ..Settings::default()
            }
            .valid()
        );
    }
}
