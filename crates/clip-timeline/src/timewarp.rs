//! Time tracks map project audio positions to audible time by integrating the
//! reciprocal playback rate, independent of tempo and of the audio sample rate.
mod resampler;

pub use resampler::{AudacityResampler, Resampler};

use serde::{Deserialize, Serialize, Serializer};
use std::sync::Arc;

pub const MIN_RATE: f64 = 0.01;
pub const MAX_RATE: f64 = 10.;
const MAX_POINTS: usize = 200_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interpolation {
    Linear,
    #[default]
    Log,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RatePoint {
    /// Absolute project time in seconds.
    pub time: f64,
    /// Project time traversed per second of audible time.
    pub rate: f64,
}

/// Time-track display settings. Interpolation is set independently on the curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Display {
    pub name: String,
    pub range_lower: f64,
    pub range_upper: f64,
    pub log: bool,
}

impl Default for Display {
    fn default() -> Self {
        Self {
            name: "Time Track".into(),
            range_lower: 0.2,
            range_upper: 2.,
            log: false,
        }
    }
}

impl Display {
    fn validate(&self) -> Result<(), String> {
        if (MIN_RATE..=MAX_RATE).contains(&self.range_lower)
            && (MIN_RATE..=MAX_RATE).contains(&self.range_upper)
            && self.range_lower < self.range_upper
        {
            Ok(())
        } else {
            Err("Invalid time-track display range".into())
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct CurveData {
    #[serde(default)]
    bypassed: bool,
    interpolation: Interpolation,
    points: Vec<RatePoint>,
    #[serde(default)]
    display: Display,
}

/// A validated, monotone map between project seconds and audible seconds.
///
/// Both axes meet at zero. Before the first and after the last point the rate
/// stays constant. At duplicate times the first and last points supply the
/// incoming and outgoing rates of a jump.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "CurveData")]
pub struct TimeWarp {
    data: Arc<CurveData>,
    knots: Arc<[Knot]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Knot {
    source: f64,
    wall: f64,
    incoming: f64,
    outgoing: f64,
}

impl Knot {
    fn new(source: f64, rate: f64) -> Self {
        Self {
            source,
            wall: 0.,
            incoming: rate,
            outgoing: rate,
        }
    }
}

impl Default for TimeWarp {
    fn default() -> Self {
        Self {
            data: Arc::default(),
            knots: [Knot::new(0., 1.)].into(),
        }
    }
}

impl Serialize for TimeWarp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.data.serialize(serializer)
    }
}

impl TryFrom<CurveData> for TimeWarp {
    type Error = String;

    fn try_from(data: CurveData) -> Result<Self, Self::Error> {
        data.display.validate()?;
        if data.points.len() > MAX_POINTS {
            return Err("Too many time-track points".into());
        }
        let mut knots: Vec<Knot> = Vec::with_capacity(data.points.len() + 1);
        for point in &data.points {
            if !point.time.is_finite() || !(MIN_RATE..=MAX_RATE).contains(&point.rate) {
                return Err("Invalid time-track position or playback rate".into());
            }
            match knots.last_mut() {
                Some(last) if last.source > point.time => {
                    return Err("Time-track points must be in order".into());
                }
                Some(last) if last.source == point.time => last.outgoing = point.rate,
                _ => knots.push(Knot::new(point.time, point.rate)),
            }
        }
        let origin = knots.partition_point(|knot| knot.source < 0.);
        if knots.get(origin).is_none_or(|knot| knot.source != 0.) {
            let rate = match (origin.checked_sub(1).map(|i| &knots[i]), knots.get(origin)) {
                (Some(a), Some(b)) => {
                    Span::new(data.interpolation, a, b).rate(-a.source / (b.source - a.source))
                }
                (None, Some(b)) => b.incoming,
                (Some(a), None) => a.outgoing,
                (None, None) => 1.,
            };
            knots.insert(origin, Knot::new(0., rate));
        }
        for i in (0..origin).rev() {
            let duration = Span::new(data.interpolation, &knots[i], &knots[i + 1]).wall(1.);
            knots[i].wall = knots[i + 1].wall - duration;
        }
        for i in origin + 1..knots.len() {
            let duration = Span::new(data.interpolation, &knots[i - 1], &knots[i]).wall(1.);
            knots[i].wall = knots[i - 1].wall + duration;
        }
        if !knots.iter().all(|knot| knot.wall.is_finite())
            || knots.windows(2).any(|pair| pair[0].wall >= pair[1].wall)
        {
            return Err("Time-track points exceed the available time precision".into());
        }
        Ok(Self {
            data: data.into(),
            knots: knots.into(),
        })
    }
}

impl TimeWarp {
    pub fn new(interpolation: Interpolation, points: &[RatePoint]) -> Result<Self, String> {
        if points.len() > MAX_POINTS {
            return Err("Too many time-track points".into());
        }
        CurveData {
            bypassed: false,
            interpolation,
            points: points.to_vec(),
            display: Display::default(),
        }
        .try_into()
    }

    pub fn interpolation(&self) -> Interpolation {
        self.data.interpolation
    }

    pub fn points(&self) -> &[RatePoint] {
        &self.data.points
    }

    pub fn bypassed(&self) -> bool {
        self.data.bypassed
    }

    pub fn with_bypass(mut self, bypassed: bool) -> Self {
        Arc::make_mut(&mut self.data).bypassed = bypassed;
        self
    }

    pub fn display(&self) -> &Display {
        &self.data.display
    }

    pub fn with_display(mut self, display: Display) -> Result<Self, String> {
        display.validate()?;
        Arc::make_mut(&mut self.data).display = display;
        Ok(self)
    }

    /// Instantaneous playback rate at the project position. At a jump, returns
    /// the outgoing rate.
    pub fn rate_at(&self, source: f64) -> f64 {
        let i = self.knots.partition_point(|knot| knot.source <= source);
        if i == 0 {
            return self.knots[0].incoming;
        }
        let a = &self.knots[i - 1];
        self.knots.get(i).map_or(a.outgoing, |b| {
            self.span(a, b)
                .rate((source - a.source) / (b.source - a.source))
        })
    }

    pub fn wall_at(&self, source: f64) -> f64 {
        let i = self.knots.partition_point(|knot| knot.source <= source);
        if i == 0 {
            let first = self.knots[0];
            return first.wall + (source - first.source) / first.incoming;
        }
        let a = &self.knots[i - 1];
        a.wall
            + self.knots.get(i).map_or_else(
                || (source - a.source) / a.outgoing,
                |b| {
                    self.span(a, b)
                        .wall((source - a.source) / (b.source - a.source))
                },
            )
    }

    /// Invert the map in logarithmic search time, without iterative fitting.
    pub fn source_at(&self, wall: f64) -> f64 {
        let i = self.knots.partition_point(|knot| knot.wall <= wall);
        if i == 0 {
            let first = self.knots[0];
            return first.source + (wall - first.wall) * first.incoming;
        }
        let a = &self.knots[i - 1];
        a.source
            + self.knots.get(i).map_or_else(
                || (wall - a.wall) * a.outgoing,
                |b| self.span(a, b).source_offset(wall - a.wall),
            )
    }

    pub fn wall_duration(&self, start: f64, end: f64) -> f64 {
        self.wall_at(end) - self.wall_at(start)
    }

    fn span(&self, a: &Knot, b: &Knot) -> Span {
        Span::new(self.interpolation(), a, b)
    }

    pub(crate) fn rate_bounds(&self) -> (f64, f64) {
        self.knots
            .iter()
            .fold((MAX_RATE, MIN_RATE), |(lo, hi), knot| {
                (
                    lo.min(knot.incoming).min(knot.outgoing),
                    hi.max(knot.incoming).max(knot.outgoing),
                )
            })
    }
}

struct Span {
    interpolation: Interpolation,
    share: f64,
    start_rate: f64,
    duration: f64,
}

impl Span {
    fn new(interpolation: Interpolation, a: &Knot, b: &Knot) -> Self {
        let relative = (b.incoming - a.outgoing) / a.outgoing;
        let share = match interpolation {
            Interpolation::Linear => relative,
            Interpolation::Log => relative.ln_1p(),
        };
        Self {
            interpolation,
            share,
            start_rate: a.outgoing,
            duration: b.source - a.source,
        }
    }

    fn rate(&self, part: f64) -> f64 {
        self.start_rate
            * match self.interpolation {
                Interpolation::Linear => 1. + part * self.share,
                Interpolation::Log => (part * self.share).exp(),
            }
    }

    fn wall(&self, part: f64) -> f64 {
        let x = part * self.share;
        let unit = if x == 0. {
            1.
        } else {
            match self.interpolation {
                Interpolation::Linear => x.ln_1p() / x,
                Interpolation::Log => -(-x).exp_m1() / x,
            }
        };
        part * self.duration / self.start_rate * unit
    }

    fn source_offset(&self, wall: f64) -> f64 {
        let z = wall * self.start_rate / self.duration;
        let part = if self.share == 0. {
            z
        } else {
            match self.interpolation {
                Interpolation::Linear => (self.share * z).exp_m1() / self.share,
                Interpolation::Log => -(-self.share * z).ln_1p() / self.share,
            }
        };
        self.duration * part.clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests;
