// SPDX-License-Identifier: GPL-3.0-only
//
// Adapted to Rust for Little Screen Clip on 2027-01-02 from Audacity's
// GPL-2.0-or-later Phaser programmed by Nasca Octavian Paul (Paul Nasca).
// https://github.com/audacity/audacity/blob/Audacity-3.7.9/libraries/lib-builtin-effects/PhaserBase.cpp
// https://github.com/audacity/audacity/blob/Audacity-4.0.2/au3/libraries/au3-builtin-effects/PhaserBase.cpp
// Distributed without warranty, including merchantability or fitness for a particular purpose.

use crate::parameters::{Parameters, number};
use std::f64::consts::PI;

const MAX_STAGES: usize = 24;

pub(crate) struct Phaser {
    modulation: Modulation,
    stages: usize,
    dry_wet: f64,
    depth: f64,
    feedback: f64,
    coefficient: f64,
    history: [PhaserHistory; 2],
}

#[derive(Default)]
struct PhaserHistory {
    allpass: [f64; MAX_STAGES],
    feedback: f64,
}

impl Phaser {
    pub(crate) fn new(
        params: &Parameters,
        rate: u32,
        channels: usize,
        version: u8,
    ) -> Result<Self, String> {
        Ok(Self {
            modulation: Modulation::new(params, rate, channels, version, 0.001, 0.4)?,
            stages: number(params, "Stages", 2, 2..=MAX_STAGES)? & !1,
            dry_wet: f64::from(number(params, "DryWet", 128, 0..=255)?),
            depth: f64::from(number(params, "Depth", 100, 0..=255)?),
            feedback: f64::from(number(params, "Feedback", 0, -100..=100)?),
            coefficient: 0.0,
            history: Default::default(),
        })
    }

    pub(crate) fn process(&mut self, data: &mut [[f32; 2]]) {
        for frame in data {
            if let Some(wave) = self.modulation.wave(20) {
                let shaped = (wave * 4.0).exp_m1() / 4.0_f64.exp_m1();
                self.coefficient = 1.0 - shaped / 255.0 * self.depth;
            }
            self.modulation
                .apply(frame, &mut self.history, |state, input| {
                    // The divisor keeps the feedback magnitude below one.
                    let mut sample = input + state.feedback * self.feedback / 101.0;
                    for previous in &mut state.allpass[..self.stages] {
                        let old = *previous;
                        *previous = self.coefficient * old + sample;
                        sample = old - self.coefficient * *previous;
                    }
                    state.feedback = sample;
                    self.modulation.gain * (sample * self.dry_wet + input * (255.0 - self.dry_wet))
                        / 255.0
                });
        }
    }
}

struct Modulation {
    frame: u64,
    phase: f64,
    phase_step: f64,
    gain: f64,
    channels: usize,
}

impl Modulation {
    fn new(
        params: &Parameters,
        rate: u32,
        channels: usize,
        version: u8,
        min_frequency: f64,
        default_frequency: f64,
    ) -> Result<Self, String> {
        if !matches!((rate, channels, version), (1000..=768_000, 1 | 2, 3 | 4)) {
            return Err("Unsupported Audacity modulation format".into());
        }
        let frequency = number(params, "Freq", default_frequency, min_frequency..=4.0)?;
        let degrees = number(params, "Phase", 0.0, 0.0..=360.0)?;
        let gain_db = number(params, "Gain", -6.0, -30.0..=30.0)?;
        Ok(Self {
            frame: 0,
            phase: degrees * PI / 180.0,
            phase_step: frequency * 2.0 * PI / f64::from(rate),
            gain: 10.0_f64.powf(gain_db / 20.0),
            channels,
        })
    }

    fn wave(&mut self, interval: u64) -> Option<f64> {
        // Audacity checks the counter before incrementing and uses the new value for the LFO.
        let update = self.frame.is_multiple_of(interval);
        self.frame = self.frame.wrapping_add(1);
        update.then(|| (1.0 + (self.frame as f64 * self.phase_step + self.phase).cos()) / 2.0)
    }

    fn apply<T>(
        &self,
        frame: &mut [f32; 2],
        history: &mut [T; 2],
        mut process: impl FnMut(&mut T, f64) -> f64,
    ) {
        frame[0] = process(&mut history[0], f64::from(frame[0])) as f32;
        frame[1] = if self.channels == 2 {
            // Audacity initializes each realtime channel with the same LFO phase.
            process(&mut history[1], f64::from(frame[1])) as f32
        } else {
            frame[0]
        };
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

    fn stimulus(sample: i32, channel: i32) -> f32 {
        if sample == 0 {
            return if channel == 0 { 0.5 } else { -0.5 };
        }
        let impulse = if sample % 1009 == channel * 13 {
            -0.75
        } else {
            0.0
        };
        let shaped = if sample % 257 < 32 {
            (sample % 64 - 31) as f32 / 512.0
        } else {
            0.0
        };
        impulse + shaped
    }

    fn input() -> Vec<[f32; 2]> {
        (0..1025)
            .map(|sample| [stimulus(sample, 0), stimulus(sample, 1)])
            .collect()
    }

    fn assert_reference(actual: [f32; 2], expected_bits: [u32; 2]) {
        for (actual, expected) in actual.into_iter().zip(expected_bits.map(f32::from_bits)) {
            assert!((actual - expected).abs() <= 1e-7, "{actual} != {expected}");
        }
    }

    #[test]
    fn phaser_matches_audacity_reference() {
        let mut effect = Phaser::new(
            &parameters([
                ("Stages", "19"),
                ("DryWet", "173"),
                ("Freq", "0,777"),
                ("Phase", "70.5"),
                ("Depth", "255"),
                ("Feedback", "-84"),
                ("Gain", "4.25"),
            ]),
            48_000,
            2,
            3,
        )
        .unwrap();
        let mut frames = input();
        effect.process(&mut frames[..20]);
        for block in frames[20..].chunks_mut(127) {
            effect.process(block);
        }

        assert_reference(frames[0], [0x3e87e024, 0xbe87e024]);
        assert_reference(frames[19], [0xbe448bd1, 0x3e250bb6]);
        assert_reference(frames[20], [0x3d8e0adf, 0x3ec219bd]);
        assert_reference(frames[21], [0xbe099944, 0xbe839311]);
        assert_reference(frames[1024], [0x3e0a91d9, 0xbeb6c713]);
    }

    #[test]
    fn mono_uses_only_left_input() {
        let mut phaser = Phaser::new(&Parameters::new(), 44_100, 1, 4).unwrap();
        let mut frames = input();
        for block in frames.chunks_mut(512) {
            phaser.process(block);
        }
        assert!(frames.iter().all(|[l, r]| l == r));
    }

    #[test]
    fn rejects_out_of_range_settings_and_formats() {
        for (key, value) in [("Stages", "25"), ("Depth", "3.5"), ("Freq", "NaN")] {
            assert!(Phaser::new(&parameters([(key, value)]), 48_000, 2, 3).is_err());
        }
        assert!(Phaser::new(&Parameters::new(), 0, 2, 3).is_err());
        assert!(Phaser::new(&Parameters::new(), 48_000, 3, 4).is_err());
        assert!(Phaser::new(&Parameters::new(), 48_000, 2, 0).is_err());
    }
}
