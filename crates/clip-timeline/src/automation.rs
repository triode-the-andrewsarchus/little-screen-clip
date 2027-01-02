//! Piecewise parameter curves. Duplicate times represent a jump, with the
//! outgoing value effective at the breakpoint. Empty curves leave controls alone.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub time: f64,
    pub value: f32,
}
impl Point {
    pub fn new(time: f64, value: f32) -> Self {
        Self { time, value }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Linear,
    /// Audacity interpolates amplitude envelopes in dB.
    Log,
    Hold,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub shape: Shape,
    pub points: Vec<Point>,
}

impl Curve {
    pub fn at(&self, time: f64, default: f32) -> f32 {
        let hi = self.points.partition_point(|p| p.time <= time);
        self.interpolate(hi, time, default)
    }

    /// Left-hand limit at a breakpoint, including the preceding held value.
    pub(crate) fn before(&self, time: f64, default: f32) -> f32 {
        let hi = self.points.partition_point(|p| p.time < time);
        match self.points.get(hi) {
            Some(p) if self.shape != Shape::Hold && p.time == time => p.value,
            _ => self.interpolate(hi, time, default),
        }
    }

    fn interpolate(&self, hi: usize, time: f64, default: f32) -> f32 {
        self.precise(hi, time, default) as f32
    }

    /// Keep the interpolated amplitude in double precision until the sample
    /// has been scaled. A jump on a frame takes the right-hand value even if
    /// the stored decimal time rounded slightly above that frame's time.
    pub(crate) fn amplitude(&self, time: f64, period: f64) -> f64 {
        let hi = self.points.partition_point(|p| p.time <= time);
        if let Some(p) = self.points.get(hi)
            && p.time - time < period * 0.5
            && self.points.get(hi + 1).is_some_and(|q| p.time == q.time)
        {
            return self.at(p.time, 1.) as f64;
        }
        self.precise(hi, time, 1.)
    }

    fn precise(&self, hi: usize, time: f64, default: f32) -> f64 {
        let Some(lo) = hi.checked_sub(1) else {
            return self.points.first().map_or(default, |p| p.value) as f64;
        };
        let a = self.points[lo];
        let Some(b) = self.points.get(hi) else {
            return a.value as f64;
        };
        let t = (time - a.time) / (b.time - a.time);
        let (x, y) = (f64::from(a.value), f64::from(b.value));
        match self.shape {
            Shape::Hold => x,
            Shape::Log if x > 0. && y > 0. => x * (y / x).powf(t),
            _ => x + (y - x) * t,
        }
    }

    pub fn set(&mut self, point: Point) {
        let i = self.points.partition_point(|p| p.time < point.time);
        if let Some(p) = self.points.get_mut(i).filter(|p| p.time == point.time) {
            *p = point;
            while self.points.get(i + 1).is_some_and(|p| p.time == point.time) {
                self.points.remove(i + 1);
            }
        } else {
            self.points.insert(i, point);
        }
    }

    /// Replace a section without changing the value on the outer side of
    /// either endpoint. Also works across disjoint tracks with different curves.
    pub fn ramp(&mut self, start: Point, end: Point, default: f32) {
        if start.time >= end.time {
            return;
        }
        self.splice(start.time, end.time, [start, end], default);
    }

    /// Segment with explicit interior endpoint values. Keep jumps at the
    /// edges on the side they belong to, including a held value at the cut.
    pub(crate) fn segment(&self, start: f64, end: f64) -> Self {
        if self.points.is_empty() || end <= start {
            return Self::default();
        }
        let a = self.points.partition_point(|p| p.time <= start);
        let b = self.points.partition_point(|p| p.time < end);
        let mut points = Vec::with_capacity(b - a + 2);
        points.push(Point::new(start, self.interpolate(a, start, 0.)));
        points.extend_from_slice(&self.points[a..b]);
        points.push(Point::new(end, self.interpolate(b, end, 0.)));
        Self {
            shape: self.shape,
            points,
        }
    }

    pub(crate) fn splice(
        &mut self,
        start: f64,
        end: f64,
        points: impl IntoIterator<Item = Point>,
        default: f32,
    ) {
        let a = self.points.partition_point(|p| p.time < start);
        let b = self.points.partition_point(|p| p.time <= end);
        let incoming = Point::new(start, self.interpolate(a, start, default));
        let outgoing = Point::new(end, self.interpolate(b, end, default));
        let section = std::iter::once(incoming).chain(points).chain([outgoing]);
        self.points.splice(a..b, section);
    }

    pub fn valid(&self, bounds: std::ops::RangeInclusive<f32>) -> bool {
        self.points.len() <= 200_000
            && self
                .points
                .iter()
                .all(|p| p.time.is_finite() && bounds.contains(&p.value))
            && self.points.windows(2).all(|w| w[0].time <= w[1].time)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn envelope_steps_ramps_and_restore() {
        let mut c = Curve {
            shape: Shape::Log,
            ..Default::default()
        };
        c.set(Point::new(8., 1.));
        c.set(Point::new(0., 0.25));
        assert_eq!(c.at(4., 0.), 0.5);
        let outer = [c.at(0.5, 0.), c.at(7.5, 0.)];
        c.ramp(Point::new(2., 1.), Point::new(6., 0.25), 1.);
        assert_eq!(c.at(2., 0.), 1.);
        assert_eq!(c.at(4., 0.), 0.5);
        assert_eq!(c.at(6., 0.), 0.25_f32.sqrt() * 2_f32.sqrt());
        assert_eq!(outer, [c.at(0.5, 0.), c.at(7.5, 0.)]);
        c.set(Point::new(2., 0.1));
        assert_eq!(c.points.len(), 5);
        assert_eq!(c.at(2., 0.), 0.1);
        assert!(c.valid(0.0..=1.));
    }
}
