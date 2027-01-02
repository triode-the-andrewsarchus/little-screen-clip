// SPDX-License-Identifier: GPL-3.0-only
//
// Adapted to Rust for Little Screen Clip on 2027-01-02. The libSoX portion
// is distributed under GPLv3 pursuant to section 3 of its original LGPLv2.1.
// Reverb_libSoX.h: Copyright (c) 2007-2013 robs@users.sourceforge.net.
// Filter configuration based on Freeverb by Jezar Wakefield.
// Audacity Reverb: Rob Sykes and Vaughan Johnson, Audacity Team (1999–2013).
// Sources:
// https://github.com/audacity/audacity/blob/Audacity-3.7.9/libraries/lib-math/Reverb_libSoX.h
// https://github.com/audacity/audacity/blob/Audacity-3.7.9/libraries/lib-builtin-effects/ReverbBase.cpp
// https://github.com/audacity/audacity/blob/Audacity-4.0.2/src/effects/builtin_collection/reverb/reverbeffect.cpp
// Distributed without warranty, including merchantability or fitness for a particular purpose.

use std::f64::consts::{LN_10, PI};

use crate::parameters::{Parameters, boolean, number};

const COMB_LENGTHS: [f64; 8] = [1116., 1188., 1277., 1356., 1422., 1491., 1557., 1617.];
const ALLPASS_LENGTHS: [f64; 4] = [225., 341., 441., 556.];

pub(crate) struct Reverb {
    left: Input,
    right: Option<Input>,
    wet: Wet,
    dry_gain: f32,
}

struct Wet {
    feedback: f32,
    damping: f32,
    gain: f32,
}

impl Wet {
    fn new(params: &Parameters) -> Result<Self, String> {
        let reverberance = number(params, "Reverberance", 50.0, 0.0..=100.0)?;
        let damping = number(params, "HfDamping", 50.0, 0.0..=100.0)? / 100.0 * 0.3 + 0.2;
        let gain = gain_from_db(number(params, "WetGain", -1.0, -20.0..=10.0)?) * 0.015;
        // Map reverberance to the original feedback range of 0.3 through 0.98.
        let feedback_scale = -1.0 / (1.0 - 0.3_f64).ln();
        let feedback_offset = 100.0 / ((1.0 - 0.98_f64).ln() * feedback_scale + 1.0);
        let feedback =
            1.0 - ((reverberance - feedback_offset) / (feedback_scale * feedback_offset)).exp();
        Ok(Self {
            feedback: feedback as f32,
            damping: damping as f32,
            gain: gain as f32,
        })
    }
}

impl Reverb {
    pub(crate) fn new(params: &Parameters, rate: u32, channels: usize) -> Result<Self, String> {
        if !matches!((rate, channels), (1000..=768_000, 1 | 2)) {
            return Err(format!(
                "Invalid Reverb format ({rate} Hz, {channels} channels)"
            ));
        }
        let stereo = channels == 2;
        let rate = f64::from(rate);
        let room = number(params, "RoomSize", 75.0, 0.0..=100.0)? / 100.0 * 0.9 + 0.1;
        let delay = (number(params, "Delay", 10.0, 0.0..=200.0)? / 1000.0 * rate + 0.5) as usize;
        let dry_gain = gain_from_db(number(params, "DryGain", -1.0, -20.0..=10.0)?);
        let width = number(params, "StereoWidth", 100.0, 0.0..=100.0)? / 100.0;
        let wet_only = boolean(params, "WetOnly", false)?;
        let wet = Wet::new(params)?;
        let eq = tone_filters(params, rate)?;

        let scaled_rate = rate * (1.0 / 44100.0);
        let make_input = || Input {
            delay: (delay > 0).then(|| Delay::new(delay)),
            unshifted: FilterBank::new(scaled_rate, room, 0.0, eq),
            shifted: (stereo && width > 0.0).then(|| FilterBank::new(scaled_rate, room, width, eq)),
        };
        Ok(Self {
            left: make_input(),
            right: stereo.then(make_input),
            wet,
            dry_gain: if wet_only { 0.0 } else { dry_gain as f32 },
        })
    }

    pub(crate) fn process(&mut self, data: &mut [[f32; 2]]) {
        for frame in data {
            let left_wet = self.left.process(frame[0], &self.wet);
            if let Some(right) = &mut self.right {
                let right_wet = right.process(frame[1], &self.wet);
                for channel in 0..2 {
                    let dry = self.dry_gain * frame[channel];
                    let wet = left_wet[channel] + right_wet[channel];
                    frame[channel] = (f64::from(dry) + 0.5 * f64::from(wet)) as f32;
                }
            } else {
                let mono = self.dry_gain * frame[0] + left_wet[0];
                *frame = [mono; 2];
            }
        }
    }
}

fn gain_from_db(db: f64) -> f64 {
    (db * LN_10 * 0.05).exp()
}

fn tone_filters(params: &Parameters, rate: f64) -> Result<[OnePole; 2], String> {
    let pole = |note| (-2.0 * PI * (440.0 * 2.0_f64.powf((note - 69.0) / 12.0)) / rate).exp();
    let low_tone = number(params, "ToneLow", 100.0, 0.0..=100.0)?;
    let high_tone = number(params, "ToneHigh", 100.0, 0.0..=100.0)?;
    let highpass = pole(72.0 - low_tone / 100.0 * 48.0);
    let lowpass = pole(72.0 + high_tone / 100.0 * 48.0);
    let highpass_gain = (1.0 + highpass) / 2.0;
    Ok([
        OnePole::new(highpass_gain, -highpass_gain, -highpass),
        OnePole::new(1.0 - lowpass, 0.0, -lowpass),
    ])
}

struct Input {
    delay: Option<Delay>,
    unshifted: FilterBank,
    shifted: Option<FilterBank>,
}

impl Input {
    fn process(&mut self, sample: f32, wet: &Wet) -> [f32; 2] {
        let input = self
            .delay
            .as_mut()
            .map_or(sample, |delay| delay.step(|_| sample));
        let left = self.unshifted.process(input, wet);
        // Audacity skips the second wet output at zero stereo width.
        let right = self
            .shifted
            .as_mut()
            .map_or(0.0, |bank| bank.process(input, wet));
        [left, right]
    }
}

struct Delay {
    samples: Vec<f32>,
    cursor: usize,
}

impl Delay {
    fn new(length: usize) -> Self {
        Self {
            samples: vec![0.0; length],
            cursor: 0,
        }
    }

    fn step(&mut self, update: impl FnOnce(f32) -> f32) -> f32 {
        let old = self.samples[self.cursor];
        self.samples[self.cursor] = update(old);
        self.cursor += 1;
        if self.cursor == self.samples.len() {
            self.cursor = 0;
        }
        old
    }
}

struct Comb {
    delay: Delay,
    store: f32,
}

struct FilterBank {
    comb: [Comb; COMB_LENGTHS.len()],
    allpass: [Delay; ALLPASS_LENGTHS.len()],
    eq: [OnePole; 2],
}

impl FilterBank {
    fn new(rate: f64, room: f64, width: f64, eq: [OnePole; 2]) -> Self {
        let length = |base: f64, index: usize, scale: f64| {
            let offset = if index.is_multiple_of(2) {
                width
            } else {
                -width
            };
            (scale * rate * (base + 12.0 * offset) + 0.5) as usize
        };
        Self {
            comb: std::array::from_fn(|i| Comb {
                delay: Delay::new(length(COMB_LENGTHS[i], i, room)),
                store: 0.0,
            }),
            allpass: std::array::from_fn(|i| Delay::new(length(ALLPASS_LENGTHS[i], i, 1.0))),
            eq,
        }
    }

    fn process(&mut self, input: f32, wet: &Wet) -> f32 {
        let mut sample = 0.0;
        for comb in self.comb.iter_mut().rev() {
            sample += comb.delay.step(|output| {
                comb.store = output + (comb.store - output) * wet.damping;
                input + comb.store * wet.feedback
            });
        }
        for allpass in self.allpass.iter_mut().rev() {
            let output =
                allpass.step(|output| (f64::from(sample) + 0.5 * f64::from(output)) as f32);
            sample = output - sample;
        }
        let high_passed = self.eq[0].process(sample);
        self.eq[1].process(high_passed) * wet.gain
    }
}

#[derive(Clone, Copy)]
struct OnePole {
    b0: f64,
    b1: f64,
    a1: f64,
    input: f32,
    output: f32,
}

impl OnePole {
    fn new(b0: f64, b1: f64, a1: f64) -> Self {
        Self {
            b0,
            b1,
            a1,
            input: 0.0,
            output: 0.0,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        self.output = (f64::from(input) * self.b0 + f64::from(self.input) * self.b1
            - f64::from(self.output) * self.a1) as f32;
        self.input = input;
        self.output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parameters<const N: usize>(pairs: [(&str, &str); N]) -> Parameters {
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    fn assert_reference(actual: [f32; 2], expected_bits: [u32; 2]) {
        for (actual, expected) in actual.into_iter().zip(expected_bits.map(f32::from_bits)) {
            assert!((actual - expected).abs() <= 1e-8, "{actual} != {expected}");
        }
    }

    #[test]
    fn stereo_impulses_match_audacity_reference() {
        let mut reverb = Reverb::new(&Parameters::new(), 44_100, 2).unwrap();
        let mut frames = vec![[0.0; 2]; 15_001];
        frames[0][0] = 0.75;
        frames[300][1] = -1.0;
        frames[7571][0] = -0.5;
        for block in frames.chunks_mut(223) {
            reverb.process(block);
        }

        // Reference samples from Reverb_libSoX.h and Audacity's InstanceProcess.
        assert_reference(frames[0], [0x3f2b1ec4, 0]);
        assert_eq!(frames[1305], [0.0; 2]);
        assert_reference(frames[1306], [0x3b6458df, 0]);
        assert_reference(frames[1315], [0xb7bba4f8, 0x3b6458df]);
        assert_reference(frames[3000], [0x3a94aaba, 0x3b21f027]);
        assert_reference(frames[15000], [0xb9352c72, 0x3a06b015]);
    }

    #[test]
    fn customized_reverb_matches_audacity_reference() {
        let mut reverb = Reverb::new(
            &parameters([
                ("RoomSize", "17,5"),
                ("Delay", "62.3"),
                ("HfDamping", "72.2"),
                ("Reverberance", "100"),
                ("ToneLow", "30"),
                ("ToneHigh", "12"),
                ("StereoWidth", "27.48"),
                ("WetGain", "8.15"),
                ("WetOnly", "1"),
            ]),
            48_000,
            2,
        )
        .unwrap();
        let mut frames = vec![[0.0; 2]; 15_001];
        frames[0][0] = 0.75;
        frames[300][1] = -1.0;
        frames[7571][0] = -0.5;
        for block in frames.chunks_mut(512) {
            reverb.process(block);
        }
        assert_eq!(frames[0], [0.0; 2]);
        assert_eq!(frames[3300], [0.0; 2]);
        assert_reference(frames[3365], [0xb96e34aa, 0xb952e70e]);
        assert_reference(frames[5000], [0x3a5cb8ca, 0x39d837e4]);
        assert_reference(frames[15000], [0xba7ed130, 0x3a16526d]);
    }

    #[test]
    fn mono_predelay_and_zero_width_stereo_preserve_audacity_routing() {
        let mut mono = Reverb::new(
            &parameters([("Delay", "200"), ("WetOnly", "true")]),
            44_100,
            1,
        )
        .unwrap();
        let mut impulse = vec![[0.0; 2]; 9686];
        impulse[0] = [1.0, -1.0];
        for sample in &mut impulse {
            mono.process(std::slice::from_mut(sample));
        }
        assert!(impulse[..9685].iter().all(|frame| *frame == [0.0; 2]));
        assert_reference(impulse[9685], [0x3c183b3f; 2]);

        let mut stereo = Reverb::new(
            &parameters([("StereoWidth", "0"), ("Delay", "0"), ("DryGain", "0")]),
            44_100,
            2,
        )
        .unwrap();
        let mut impulse = vec![[0.0; 2]; 866];
        impulse[0] = [0.0, 1.0];
        for block in impulse.chunks_mut(512) {
            stereo.process(block);
        }
        assert_eq!(impulse[0], [0.0, 1.0]);
        assert!(impulse[865][0] > 0.004);
        assert_eq!(impulse[865][1], 0.0);
    }

    #[test]
    fn rejects_unbounded_settings_and_invalid_formats() {
        for (key, value) in [("Delay", "201"), ("RoomSize", "NaN"), ("DryGain", "-inf")] {
            assert!(Reverb::new(&parameters([(key, value)]), 48_000, 2).is_err());
        }
        assert!(Reverb::new(&Parameters::new(), u32::MAX, 2).is_err());
        assert!(Reverb::new(&Parameters::new(), 48_000, 3).is_err());
    }
}
