//! Stereo-linked, feed-forward compressor before the amp. The detector
//! filter never touches the audio path.
use super::engine::{Sample, blend, mix::Fader::*};

pub(super) struct Settings {
    pub enabled: bool,
    pub threshold: f32,
    pub ratio: f32,
    pub attack: f32,
    pub release: f32,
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
            threshold: -24.,
            ratio: 4.,
            attack: 12.,
            release: 140.,
            auto: true,
            makeup: 0.,
            blend: 85.,
            level: 0.,
            high_pass: true,
        }
    }
}

impl Settings {
    pub fn makeup_gain(&self) -> f32 {
        if self.auto {
            // Recover half the gain reduction at a nominal -12 dBFS peak.
            ((-12. - self.threshold).max(0.) * (1. - self.ratio.recip()) * 0.5).min(15.)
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
}

impl Compressor {
    pub fn new(rate: u32) -> Self {
        Self {
            samples_per_ms: rate as f32 * 0.001,
            low: [0.; 2],
            pole: 1. - (-std::f32::consts::TAU * 80. / rate as f32).exp(),
            peak: 0.,
            reduction: 0.,
        }
    }

    pub fn process(&mut self, block: &mut [Sample]) {
        for s in block {
            let m = &s.mix;
            let mut peak = 0f32;
            for (low, &x) in self.low.iter_mut().zip(&s.frame.audio) {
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
            if m[CompBlend] == 0. && m[CompLevel] == 1. {
                continue;
            }
            let gain = 10f32.powf(-self.reduction / 20.) * m[Makeup];
            for x in &mut s.frame.audio {
                // A soft, unity-slope saturation stage on the wet path.
                let wet = (*x * gain * 1.5).tanh() / 1.5;
                *x = blend(*x, wet, m[CompBlend]) * m[CompLevel];
            }
        }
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
}
