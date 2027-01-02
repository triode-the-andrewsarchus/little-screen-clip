//! Modulate around a saved base value. Amounts use the unit of the destination
//! (octaves for frequency, Q and time). A negative amount reverses the movement.
use crate::{Curve, MAX_TIME, Point};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Gain,
    Amplitude,
    Pan,
    Width,
    Frequency(usize),
    BandGain(usize),
    Resonance(usize),
    Threshold,
    Ratio,
    Attack,
    Release,
    Drive,
    Mix,
}

impl Target {
    pub fn range(self) -> f32 {
        match self {
            Self::Gain | Self::BandGain(_) | Self::Threshold => 48.,
            Self::Frequency(_) => 12.,
            Self::Resonance(_) | Self::Attack | Self::Release => 8.,
            Self::Ratio => 19.,
            Self::Drive => 24.,
            Self::Amplitude | Self::Pan => 2.,
            Self::Width => 3.,
            Self::Mix => 1.,
        }
    }
    pub fn band(self) -> Option<usize> {
        match self {
            Self::Frequency(i) | Self::BandGain(i) | Self::Resonance(i) => Some(i),
            _ => None,
        }
    }

    pub(super) fn remove_band(&mut self, index: usize) -> bool {
        let (Self::Frequency(i) | Self::BandGain(i) | Self::Resonance(i)) = self else {
            return true;
        };
        let keep = *i != index;
        if *i > index {
            *i -= 1;
        }
        keep
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub source: usize,
    pub target: Target,
    pub depth: f32,
}
impl Link {
    pub(super) fn valid(&self, sources: usize) -> bool {
        self.source < sources && self.depth.abs() <= self.target.range()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Wave {
    Sine,
    Triangle,
    Ramp,
    Pulse,
    Random,
    Draw,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Oscillator {
    pub wave: Wave,
    pub hz: f32,
    /// When set, one cycle lasts this number of quarter notes.
    pub beats: Option<f32>,
    pub phase: f32,
    pub bipolar: bool,
    pub shape: Curve,
}

impl Default for Oscillator {
    fn default() -> Self {
        Self {
            wave: Wave::Sine,
            hz: 1.,
            beats: Some(1.),
            phase: 0.,
            bipolar: true,
            shape: Curve {
                points: vec![
                    Point::new(0., 0.),
                    Point::new(0.1, 1.),
                    Point::new(0.4, 0.6),
                    Point::new(0.67, 0.6),
                    Point::new(1., 0.),
                ],
                ..Default::default()
            },
        }
    }
}

impl Oscillator {
    /// Stateless phase anchoring retains sync across seeks and loop jumps.
    pub fn at(&self, seconds: f64, beat: f64) -> f32 {
        let position = self
            .beats
            .map_or_else(|| seconds * f64::from(self.hz), |n| beat / f64::from(n))
            + f64::from(self.phase);
        self.sample(position)
    }

    pub fn sample(&self, position: f64) -> f32 {
        let t = position.rem_euclid(1.);
        let v = match self.wave {
            Wave::Sine => (0.5 + 0.5 * (std::f64::consts::TAU * t).cos()) as f32,
            Wave::Triangle => (2. * (t - 0.5).abs()) as f32,
            Wave::Ramp => t as f32,
            Wave::Pulse => {
                if t < 0.5 {
                    1.
                } else {
                    0.
                }
            }
            Wave::Random => {
                let mut x = (position.floor() as i64 as u32).wrapping_add(0x9e37_79b9);
                x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
                x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
                (x ^ (x >> 16)) as f32 / u32::MAX as f32
            }
            Wave::Draw => self.shape.at(t, 0.),
        };
        if self.bipolar { 2. * v - 1. } else { v }
    }

    pub fn valid(&self) -> bool {
        (0.001..=50.).contains(&self.hz)
            && self.beats.is_none_or(|n| (1. / 64.0..=64.).contains(&n))
            && (0.0..=1.).contains(&self.phase)
            && self.shape.points.len() <= 1024
            && self.shape.valid(0.0..=1.)
            && self
                .shape
                .points
                .iter()
                .all(|p| (0.0..=1.).contains(&p.time))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Follower {
    pub attack_ms: f32,
    pub release_ms: f32,
    pub floor_db: f32,
    pub span_db: f32,
    pub external: bool,
}

impl Default for Follower {
    fn default() -> Self {
        Self {
            attack_ms: 5.,
            release_ms: 160.,
            floor_db: -42.,
            span_db: 36.,
            external: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Oscillator(Oscillator),
    Follower(Follower),
    /// Drawn in project seconds. Values are signed fractions of the depth.
    Envelope(Curve),
}

impl Source {
    pub fn valid(&self) -> bool {
        match self {
            Self::Oscillator(osc) => osc.valid(),
            Self::Follower(f) => {
                (0.05..=1000.).contains(&f.attack_ms)
                    && (1.0..=5000.).contains(&f.release_ms)
                    && (-96.0..=0.).contains(&f.floor_db)
                    && (1.0..=96.).contains(&f.span_db)
            }
            Self::Envelope(c) => {
                c.valid(-1.0..=1.)
                    && c.points.len() <= 100_000
                    && c.points.iter().all(|p| p.time.abs() <= MAX_TIME)
            }
        }
    }
}
