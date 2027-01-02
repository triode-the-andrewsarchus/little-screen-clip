// SPDX-License-Identifier: GPL-3.0-only
//
// Rust adaptation for Little Screen Clip, 2027-01-02. Audacity sources:
// https://github.com/audacity/audacity/tree/Audacity-3.7.9/libraries/lib-dynamic-range-processor
// https://github.com/audacity/audacity/tree/Audacity-4.0.2/au3/libraries/au3-dynamic-range-processor
// CompressorProcessor, CompressorInstance, DynamicRangeProcessorTypes and MathApprox
// by Matthieu Hodgkinson (GPL-2.0-or-later). FastLog2 derives from stackoverflow.com/a/28730362.
// GainReductionComputer and LookAheadGainReduction from SimpleCompressor,
// https://github.com/DanielRudrich/SimpleCompressor
// Copyright (c) 2019 Daniel Rudrich (GNU General Public License version 3).
// Distributed without warranty, including merchantability or fitness for a particular purpose.

use std::collections::VecDeque;

use crate::parameters::{Parameters, number};

const BLOCK: usize = 512;

#[derive(PartialEq)]
struct Settings {
    threshold: f64,
    makeup: f64,
    knee: f64,
    ratio: f64,
    lookahead: f64,
    attack: f64,
    release: f64,
}

impl Settings {
    const COMPRESSOR_3: Self = Self {
        threshold: -10.,
        makeup: 0.,
        knee: 5.,
        ratio: 10.,
        lookahead: 1.,
        attack: 30.,
        release: 150.,
    };

    const COMPRESSOR_4: Self = Self {
        threshold: -12.,
        makeup: 9.,
        knee: 6.,
        ratio: 4.,
        lookahead: 3.,
        attack: 3.,
        release: 100.,
    };

    fn limiter(params: &Parameters, version: u8) -> Result<Self, String> {
        let default = if version == 3 { -5. } else { -6. };
        let threshold = number(params, "thresholdDb", default, -30.0..=0.)?;
        Ok(Self {
            threshold,
            makeup: number(params, "makeupTargetDb", -1., -30.0..=0.)? - threshold,
            knee: number(params, "kneeWidthDb", 2., 0.0..=10.)?,
            ratio: f64::INFINITY,
            lookahead: number(params, "lookaheadMs", 1., 0.0..=50.)?,
            attack: 0.,
            release: number(params, "releaseMs", 20., 0.0..=1000.)?,
        })
    }

    fn compressor(params: &Parameters, version: u8) -> Result<Self, String> {
        let (defaults, max_lookahead) = if version == 3 {
            (Self::COMPRESSOR_3, 1000.)
        } else {
            (Self::COMPRESSOR_4, 100.)
        };
        let mut settings = Self {
            threshold: number(params, "thresholdDb", defaults.threshold, -60.0..=0.)?,
            makeup: number(params, "makeupGainDb", defaults.makeup, -30.0..=30.)?,
            knee: number(params, "kneeWidthDb", defaults.knee, 0.0..=30.)?,
            ratio: number(params, "compressionRatio", defaults.ratio, 1.0..=100.)?,
            lookahead: number(
                params,
                "lookaheadMs",
                defaults.lookahead,
                0.0..=max_lookahead,
            )?,
            attack: number(params, "attackMs", defaults.attack, 0.0..=200.)?,
            release: number(params, "releaseMs", defaults.release, 0.0..=1000.)?,
        };
        // In 3.7.9 ApplySettingsIfNeeded skips initialization if every setting
        // (even meter visibility) matches the defaults. The detector then uses
        // its own initial values. In 4.0.2 the constructor applies settings.
        if version == 3 && settings == Self::COMPRESSOR_3 && default_meters_v3(params)? {
            settings.knee = 0.;
            settings.ratio = 2.;
            settings.attack = 10.;
        }
        Ok(settings)
    }
}

fn default_meters_v3(params: &Parameters) -> Result<bool, String> {
    for (name, default) in [
        ("showInput", 0.),
        ("showOutput", 1.),
        ("showActual", 1.),
        ("showTarget", 0.),
    ] {
        if number(params, name, default, 0.0..=1.)? != default {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(crate) struct Dynamics {
    mono: bool,
    latency: usize,
    pending: VecDeque<([f32; 2], f32)>,
    threshold: f32,
    makeup: f32,
    knee: f32,
    slope: f32,
    attack: f32,
    release: f32,
    reduction: f32,
}

impl Dynamics {
    pub(crate) fn new(
        limiter: bool,
        params: &Parameters,
        rate: u32,
        channels: usize,
        version: u8,
    ) -> Result<Self, String> {
        if !matches!((rate, channels, version), (1000..=768_000, 1 | 2, 3 | 4)) {
            return Err("Unsupported Audacity dynamics format".into());
        }
        let settings = if limiter {
            Settings::limiter(params, version)?
        } else {
            Settings::compressor(params, version)?
        };
        // LookAheadGainReduction stores seconds as float, while GetLatency
        // uses double throughout. At 48 kHz, 10 ms delays 479 but reports 480.
        let delay = (f64::from((settings.lookahead / 1000.) as f32) * f64::from(rate)) as usize;
        let mut pending = VecDeque::with_capacity(delay + BLOCK);
        pending.resize(delay, ([0.; 2], 0.));
        let alpha = |ms: f64| {
            let seconds = (ms / 1000.) as f32;
            if seconds == 0. {
                1.
            } else {
                1. - (-1. / (rate as f32 * seconds)).exp()
            }
        };
        Ok(Self {
            mono: channels == 1,
            latency: (settings.lookahead * f64::from(rate) / 1000.) as usize,
            pending,
            threshold: settings.threshold as f32,
            makeup: settings.makeup as f32,
            knee: settings.knee as f32,
            slope: 1. / settings.ratio as f32 - 1.,
            attack: alpha(settings.attack),
            release: alpha(settings.release),
            reduction: 0.,
        })
    }

    pub(crate) fn latency(&self) -> usize {
        self.latency
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.pending.capacity() * size_of::<([f32; 2], f32)>()
    }

    pub(crate) fn process(&mut self, data: &mut [[f32; 2]]) {
        for block in data.chunks_mut(BLOCK) {
            let delay = self.pending.len();
            for &[left, right] in block.iter() {
                let right = if self.mono { left } else { right };
                let peak = left.abs().max(right.abs());
                let diff = self.target(peak) - self.reduction;
                let alpha = if diff < 0. { self.attack } else { self.release };
                self.reduction += alpha * diff;
                self.pending.push_back(([left, right], self.reduction));
            }
            if delay > 0 {
                self.ramp(delay, block.len());
            }
            let output = self.pending.drain(..block.len());
            for (frame, (input, db)) in block.iter_mut().zip(output) {
                let gain = 10_f32.powf(0.05 * (db + self.makeup));
                *frame = input.map(|sample| sample * gain);
            }
        }
    }

    fn target(&self, peak: f32) -> f32 {
        let over = level_db(peak) - self.threshold;
        let half = self.knee / 2.;
        if over <= -half {
            0.
        } else if over <= half {
            let x = over + half;
            0.5 * self.slope * x * x / self.knee
        } else {
            self.slope * over
        }
    }

    fn ramp(&mut self, delay: usize, fresh: usize) {
        let mut next = 0.;
        let mut step = 0.;
        // Walk backwards from local minima in the incoming gain envelope.
        // A previous block already has ramps, so stop at the first intersection.
        for (index, (_, db)) in self.pending.iter_mut().rev().enumerate() {
            if *db > next {
                *db = next;
                next += step;
            } else if index < fresh {
                step = -*db / delay as f32;
                next = *db + step;
            } else {
                break;
            }
        }
    }
}

// Match MathApprox.h's polynomial and rounding, including the nonzero
// offset at unity. A standard log10 changes the whole gain envelope.
fn level_db(peak: f32) -> f32 {
    let bits = peak.to_bits();
    let exponent = ((bits >> 23) & 255) as f32 - 128.;
    let x = f32::from_bits((bits & 0x007f_ffff) | (127 << 23));
    let correction = (-0.335_828_78 * x + 2.) * x - 0.658_717_6;
    (20. / std::f32::consts::LOG2_10) * (exponent + correction)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference values from 3.7.9 and 4.0.2 CompressorProcessor, initialized
    // with ApplySettingsIfNeeded then Init like CompressorInstance.
    fn render(effect: &mut Dynamics) -> [[f32; 2]; 12] {
        let mut data = [[0.; 2]; 36];
        data[..12].copy_from_slice(&[
            [1., 0.2],
            [0.25, -0.125],
            [-0.12, 0.02],
            [0.4, 0.15],
            [0.05, 0.1],
            [0.15, 0.45],
            [0.1, 0.08],
            [0.125, 1.],
            [0.125, 0.5],
            [0.25, 0.125],
            [-0.75, 0.1],
            [0.5, 0.6],
        ]);
        effect.process(&mut data[..6]);
        effect.process(&mut data[6..10]);
        effect.process(&mut data[10..]);
        let skip = effect.latency();
        assert!(data[..skip].iter().all(|frame| *frame == [0.; 2]));
        data[skip..skip + 12].try_into().unwrap()
    }

    #[test]
    fn compressor_factory_settings_follow_the_saved_version() {
        let mut params = Parameters::new();
        let mut effect = Dynamics::new(false, &params, 8000, 1, 3).unwrap();
        let v3 = render(&mut effect);
        assert!(v3.iter().all(|[l, r]| l == r));
        assert!((v3[0][0] - 0.9928514).abs() < 1e-7);
        assert!((v3[10][0] + 0.7392725).abs() < 1e-7);

        params.insert("showInput".into(), "1".into());
        let mut effect = Dynamics::new(false, &params, 8000, 1, 3).unwrap();
        assert!((render(&mut effect)[0][0] - 0.99568677).abs() < 1e-7);

        let mut effect = Dynamics::new(false, &params, 8000, 2, 4).unwrap();
        let v4 = render(&mut effect);
        assert!((v4[0][0] - 2.5622792).abs() < 5e-7);
        assert!((v4[7][1] - 2.4341557).abs() < 5e-7);
    }

    #[test]
    fn limiter_links_channels_and_ramps_back_across_blocks() {
        let params = Parameters::from([
            ("lookaheadMs".into(), "0.5".into()),
            ("releaseMs".into(), "0".into()),
        ]);
        let mut effect = Dynamics::new(true, &params, 8000, 2, 4).unwrap();
        let out = render(&mut effect);
        // The right-channel peak in the second block reduces the first
        // block's last two left-channel samples.
        assert!((out[4][0] - 0.07474112).abs() < 1e-7);
        assert!((out[5][0] - 0.18848224).abs() < 1e-7);
        assert!((out[7][1] - 0.88788825).abs() < 1e-7);
        assert!((out[11][0] - 0.7454661).abs() < 1e-7);
    }

    #[test]
    fn latency_is_reported_separately_from_the_float_delay_line() {
        let params = Parameters::from([("lookaheadMs".into(), "10".into())]);
        let mut effect = Dynamics::new(true, &params, 48000, 2, 4).unwrap();
        assert_eq!(effect.latency(), 480);
        let mut frames = [[0.; 2]; 481];
        frames[0] = [1.; 2];
        effect.process(&mut frames);
        assert_eq!(frames.iter().position(|v| v[0] > 0.), Some(479));
    }

    #[test]
    fn invalid_settings_are_rejected_before_allocation() {
        for (key, raw) in [
            ("compressionRatio", "0"),
            ("thresholdDb", "NaN"),
            ("attackMs", "-1"),
            ("lookaheadMs", "1e30"),
            ("releaseMs", "inf"),
        ] {
            let params = Parameters::from([(key.into(), raw.into())]);
            assert!(Dynamics::new(false, &params, 48000, 1, 4).is_err());
        }
        let params = Parameters::from([("lookaheadMs".into(), "1000".into())]);
        assert!(Dynamics::new(false, &params, 8000, 1, 3).is_ok());
        assert!(Dynamics::new(false, &params, 8000, 1, 4).is_err());
        assert!(Dynamics::new(true, &params, 8000, 1, 3).is_err());
        assert!(Dynamics::new(false, &params, u32::MAX, 1, 3).is_err());
    }
}
