//! The display, real-time filter bank and linear-phase kernel share designs.
//! Filter frequencies are in Hz, slopes in dB/octave, and gain in dB.
pub mod filter;
pub mod fit;
pub mod linear;
pub mod selective;
pub use filter::{Design, Shape};
use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_1_SQRT_2;

pub const MAX_BANDS: usize = 32;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    #[default]
    Stereo,
    Left,
    Right,
    Mid,
    Side,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
    #[default]
    Minimum,
    LinearShort,
    Linear,
    LinearLong,
}

impl Phase {
    /// Stereo mean-square gain for decorrelated inputs. The order of the
    /// matrices matters when mixing left/right with mid/side processing.
    pub fn power(self, bands: &[(Design, Channel)], hz: f64) -> f64 {
        linear::matrix(bands, hz, self != Self::Minimum)
            .iter()
            .flatten()
            .map(|z| z.norm_sqr())
            .sum::<f64>()
            * 0.5
    }

    pub fn taps(self) -> Option<usize> {
        match self {
            Self::Minimum => None,
            Self::LinearShort => Some(2048),
            Self::Linear => Some(8192),
            Self::LinearLong => Some(32768),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dynamics {
    pub range_db: f32,
    pub auto: bool,
    pub threshold_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub spectral: bool,
    pub external: bool,
}

impl Default for Dynamics {
    fn default() -> Self {
        Self {
            range_db: 0.,
            auto: true,
            threshold_db: -30.,
            attack_ms: 10.,
            release_ms: 150.,
            knee_db: 6.,
            spectral: false,
            external: false,
        }
    }
}

impl Dynamics {
    fn valid(self) -> bool {
        (-30.0..=30.).contains(&self.range_db)
            && (-100.0..=0.).contains(&self.threshold_db)
            && (0.05..=500.).contains(&self.attack_ms)
            && (1.0..=4000.).contains(&self.release_ms)
            && (0.0..=36.).contains(&self.knee_db)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Band {
    pub shape: Shape,
    pub channel: Channel,
    pub hz: f32,
    pub gain_db: f32,
    pub q: f32,
    pub slope: u8,
    pub enabled: bool,
    pub dynamics: Dynamics,
}

impl Shape {
    pub fn has_gain(self) -> bool {
        matches!(
            self,
            Self::Bell | Self::LowShelf | Self::HighShelf | Self::Tilt | Self::FlatTilt
        )
    }
    pub fn slopes(self) -> &'static [u8] {
        match self {
            Self::FlatTilt | Self::AllPass => &[12],
            Self::Notch | Self::BandPass | Self::Bell => &[12, 24, 36, 48, 60, 72, 84, 96],
            _ => &[6, 12, 24, 36, 48, 60, 72, 84, 96],
        }
    }
    pub fn max_q(self) -> f32 {
        match self {
            Self::LowShelf | Self::HighShelf | Self::Tilt => 5.,
            Self::LowCut | Self::HighCut => 10.,
            _ => 100.,
        }
    }
}

impl Band {
    pub fn new(shape: Shape, hz: f32, gain_db: f32) -> Self {
        Self {
            shape,
            channel: Channel::Stereo,
            hz,
            gain_db,
            q: if shape == Shape::Bell {
                1.
            } else {
                FRAC_1_SQRT_2
            },
            slope: 12,
            enabled: true,
            dynamics: Dynamics::default(),
        }
    }

    pub fn reshape(&mut self, shape: Shape) {
        self.shape = shape;
        if !shape.slopes().contains(&self.slope) {
            self.slope = 12;
        }
        self.q = self.q.min(shape.max_q());
        if !shape.has_gain() {
            self.gain_db = 0.;
            self.dynamics.range_db = 0.;
        }
    }

    pub fn dynamic(&self) -> bool {
        self.shape.has_gain() && self.dynamics.range_db != 0.
    }

    pub fn design(&self, rate: u32) -> Design {
        Design::new(
            self.shape,
            self.hz.into(),
            self.gain_db.into(),
            self.q.into(),
            self.slope.into(),
            rate.into(),
        )
    }

    pub fn valid(&self) -> bool {
        (1.0..=384_000.).contains(&self.hz)
            && (-48.0..=48.).contains(&self.gain_db)
            && (0.025..=self.shape.max_q()).contains(&self.q)
            && self.shape.slopes().contains(&self.slope)
            && self.dynamics.valid()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Equalizer {
    pub bands: Vec<Band>,
    pub phase: Phase,
    pub trim_db: f32,
    pub auto_gain: bool,
}

impl Equalizer {
    pub fn valid(&self) -> bool {
        self.bands.len() <= MAX_BANDS
            && (-48.0..=48.).contains(&self.trim_db)
            && self.bands.iter().all(Band::valid)
            && (self.phase == Phase::Minimum || !self.bands.iter().any(Band::dynamic))
    }

    pub fn designs(&self, rate: u32) -> Vec<(Design, Channel)> {
        self.bands
            .iter()
            .filter(|b| b.enabled)
            .map(|b| (b.design(rate), b.channel))
            .collect()
    }

    /// Approximate equal loudness against pink noise. Bound the correction
    /// for steep high/low cuts and update only when editing a static control.
    pub fn compensation(&self, rate: u32) -> f32 {
        if !self.auto_gain {
            return 0.;
        }
        let bands = self.designs(rate);
        let octaves = (20_000f64.min(rate as f64 * 0.49) / 30.).log2();
        let power = (0..120)
            .map(|i| {
                let hz = 30. * (octaves * (i as f64 + 0.5) / 120.).exp2();
                self.phase.power(&bands, hz)
            })
            .sum::<f64>()
            / 120.;
        (-10. * power.max(1e-9).log10()).clamp(-18., 12.) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_right_and_mid_side_corrections_share_the_display_and_trim_response() {
        for phase in [Phase::Minimum, Phase::Linear] {
            for channels in [
                [Channel::Left, Channel::Right],
                [Channel::Mid, Channel::Side],
            ] {
                let bands = channels.map(|channel| Band {
                    channel,
                    ..Band::new(Shape::Bell, 1000., 12.)
                });
                let eq = Equalizer {
                    bands: bands.into(),
                    phase,
                    auto_gain: true,
                    ..Default::default()
                };
                let stereo = Equalizer {
                    bands: vec![Band::new(Shape::Bell, 1000., 12.)],
                    ..eq.clone()
                };
                assert!((phase.power(&eq.designs(48000), 1000.).log10() * 10. - 12.).abs() < 0.001);
                assert!((eq.compensation(48000) - stereo.compensation(48000)).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn opposite_gains_on_one_side_cancel_before_auto_gain() {
        let eq = Equalizer {
            bands: [12., -12.]
                .map(|db| Band {
                    channel: Channel::Left,
                    ..Band::new(Shape::Bell, 700., db)
                })
                .into(),
            auto_gain: true,
            ..Default::default()
        };
        assert!(eq.compensation(48000).abs() < 0.001);
    }
}
