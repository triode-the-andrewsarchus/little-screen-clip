//! Stereo-linked, feed-forward compressor before the amp. The detector
//! filter never touches the audio path.
use super::engine::{Sample, blend, mix::Fader::*};

#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Curve {
    pub threshold: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
}

#[derive(Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Settings {
    pub enabled: bool,
    pub amount: f32,
    pub trim: Curve,
    pub auto: bool,
    pub makeup: f32,
    pub blend: f32,
    pub level: f32,
    pub high_pass: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            amount: 0.5,
            trim: Curve::default(),
            auto: true,
            makeup: 0.,
            blend: 85.,
            level: 0.,
            high_pass: true,
        }
    }
}

impl Settings {
    pub fn valid(&self) -> bool {
        (0.0..=1.).contains(&self.amount)
            && (0.0..=100.).contains(&self.blend)
            && (0.0..=24.).contains(&self.makeup)
            && (-24.0..=12.).contains(&self.level)
            && [
                self.trim.threshold,
                self.trim.ratio,
                self.trim.attack,
                self.trim.release,
            ]
            .into_iter()
            .all(f32::is_finite)
    }
    // Keep the user's edits relative to the knob, even if a sweep hits
    // a slider limit. A round trip must recover the exact original setting.
    pub fn nominal(&self) -> Curve {
        let a = self.amount;
        Curve {
            threshold: -16. - 24. * a,
            ratio: 1. + a * (2. + 4. * a),
            attack: 24. * 0.25_f32.powf(a),
            release: 90. + 100. * a,
        }
    }

    pub fn curve(&self) -> Curve {
        let base = self.nominal();
        Curve {
            threshold: (base.threshold + self.trim.threshold).clamp(-54., 0.),
            ratio: (base.ratio + self.trim.ratio).clamp(1., 20.),
            attack: (base.attack + self.trim.attack).clamp(0.2, 100.),
            release: (base.release + self.trim.release).clamp(15., 1500.),
        }
    }

    pub fn makeup_gain(&self, curve: Curve) -> f32 {
        if self.auto {
            // Recover half the reduction at a nominal -18 dBFS pick peak.
            ((-18. - curve.threshold).max(0.) * (1. - curve.ratio.recip()) * 0.5).min(9.)
        } else {
            self.makeup
        }
    }
}

pub(super) struct Compressor {
    samples_per_ms: f32,
    low: [f32; 2],
    pole: f32,
    peak: f32,
    reduction: f32,
    sustained: f32,
}

impl Compressor {
    pub fn new(rate: u32) -> Self {
        Self {
            samples_per_ms: rate as f32 * 0.001,
            low: [0.; 2],
            pole: 1. - (-std::f32::consts::TAU * 80. / rate as f32).exp(),
            peak: 0.,
            reduction: 0.,
            sustained: 0.,
        }
    }

    pub fn process(&mut self, block: &mut [Sample]) {
        for s in block {
            self.frame(&mut s.frame.audio, &s.mix);
        }
    }
    pub fn frame(&mut self, audio: &mut [f32; 2], m: &super::engine::mix::Mix) -> f32 {
        let mut peak = 0f32;
        for (low, &x) in self.low.iter_mut().zip(audio.iter()) {
            *low += self.pole * (x - *low);
            peak = peak.max((x - m[HighPass] * *low).abs());
        }
        // A short peak hold with exponential decay avoids tracking
        // individual half cycles on the low strings.
        self.peak = peak.max(self.peak - self.peak / (1. + 12. * self.samples_per_ms));
        let over = 20. * self.peak.max(1e-8).log10() - m[Threshold];
        // Continuous slope over a 6 dB knee.
        let target = m[Slope]
            * if over >= 3. {
                over
            } else {
                (over + 3.).max(0.).powi(2) / 12.
            };
        let ms = if target > self.reduction {
            m[Attack]
        } else {
            m[Release]
        };
        self.reduction += (target - self.reduction) / (1. + ms * self.samples_per_ms);
        // A sustained phrase builds a second, slower release tail.
        // Brief picks barely charge it and recover at the dialed rate.
        let memory_ms = if self.reduction > self.sustained {
            250.
        } else {
            2. * m[Release]
        };
        self.sustained +=
            (self.reduction - self.sustained) / (1. + memory_ms * self.samples_per_ms);
        self.reduction = self.reduction.max(0.4 * self.sustained);
        if m[CompBlend] == 0. && m[CompLevel] == 1. {
            return 0.;
        }
        let gain = 10f32.powf(-self.reduction / 20.) * m[Makeup];
        for x in audio {
            // A soft, unity-slope saturation stage on the wet path.
            let wet = (*x * gain * 1.5).tanh() / 1.5;
            *x = blend(*x, wet, m[CompBlend]) * m[CompLevel];
        }
        self.reduction
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::live_audio::{Signal, engine::mix::Mix};

    fn run(c: Settings, hz: f32) -> (f32, f32) {
        let mix = Mix::from(&Signal {
            comp: c,
            ..Default::default()
        });
        let mut processor = Compressor::new(48000);
        let mut sample = Sample {
            mix,
            ..Default::default()
        };
        let mut peak = 0f32;
        for i in 0..24000 {
            let x = 0.4 * (std::f32::consts::TAU * hz * i as f32 / 48000.).cos();
            sample.frame.audio = [x, -x];
            processor.process(std::slice::from_mut(&mut sample));
            assert_eq!(sample.frame.audio[0], -sample.frame.audio[1]);
            if i >= 18000 {
                peak = peak.max(sample.frame.audio[0].abs());
            }
        }
        (processor.reduction, peak)
    }

    #[test]
    fn sidechain_spares_bass_and_links_opposite_polarities() {
        let probe = |hz, high_pass| {
            run(
                Settings {
                    enabled: true,
                    high_pass,
                    auto: false,
                    blend: 100.,
                    ..Default::default()
                },
                hz,
            )
        };
        let (full, quiet) = probe(40., false);
        let (filtered, louder) = probe(40., true);
        assert!(full > 10. && full - filtered > 4. && louder > quiet * 1.5);
        assert!((probe(1500., true).0 - probe(1500., false).0).abs() < 0.2);
    }

    #[test]
    fn level_is_post_blend_and_bypass_is_unity() {
        let c = Settings {
            level: -6.0206,
            makeup: 18.,
            auto: false,
            blend: 0.,
            ..Default::default()
        };
        assert_eq!(run(c, 40.).1, 0.4);
        let c = Settings {
            enabled: true,
            level: -6.0206,
            blend: 0.,
            ..Default::default()
        };
        assert!((run(c, 40.).1 - 0.2).abs() < 1e-5);
    }

    #[test]
    fn amount_increases_reduction_and_retains_manual_offsets_at_the_limits() {
        let mut c = Settings {
            enabled: true,
            ..Default::default()
        };
        let mut previous = 0.;
        for amount in [0., 0.25, 0.5, 0.75, 1.] {
            let (reduction, peak) = run(
                Settings {
                    amount,
                    enabled: true,
                    ..Default::default()
                },
                440.,
            );
            if amount == 0. {
                assert_eq!(peak, 0.4);
            } else {
                assert!(reduction > previous + 1.);
            }
            previous = reduction;
        }
        c.trim.attack = -9.;
        c.trim.ratio = 15.;
        c.amount = 1.;
        assert_eq!(c.curve().attack, 0.2);
        assert_eq!(c.curve().ratio, 20.);
        c.amount = 0.5;
        assert_eq!(c.curve().attack, 3.);
        assert_eq!(c.curve().ratio, 18.);
    }

    #[test]
    fn a_short_accent_recovers_faster_than_a_held_note() {
        let mix = Mix::from(&Signal {
            comp: Settings {
                enabled: true,
                high_pass: false,
                ..Default::default()
            },
            ..Default::default()
        });
        let remaining = |duration| {
            let mut c = Compressor::new(48000);
            let mut s = Sample {
                mix,
                ..Default::default()
            };
            for i in 0..duration {
                s.frame.audio = [0.4; 2];
                c.process(std::slice::from_mut(&mut s));
                if i == 239 {
                    assert!(c.reduction > 2. && c.reduction < 6.);
                }
            }
            let initial = c.reduction;
            for _ in 0..48 * 350 {
                s.frame.audio = [0.; 2];
                c.process(std::slice::from_mut(&mut s));
            }
            c.reduction / initial
        };
        let short = remaining(48 * 80);
        let long = remaining(48 * 1500);
        assert!(short < 0.13 && long > 1.5 * short, "{short} {long}");
    }
}
