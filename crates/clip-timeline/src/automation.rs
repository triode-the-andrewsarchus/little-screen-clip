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

    fn interpolate(&self, hi: usize, time: f64, default: f32) -> f32 {
        let Some(lo) = hi.checked_sub(1) else {
            return self.points.first().map_or(default, |p| p.value);
        };
        let a = self.points[lo];
        let Some(b) = self.points.get(hi) else {
            return a.value;
        };
        let t = ((time - a.time) / (b.time - a.time)) as f32;
        match self.shape {
            Shape::Hold => a.value,
            Shape::Log if a.value > 0. && b.value > 0. => a.value * (b.value / a.value).powf(t),
            _ => a.value + (b.value - a.value) * t,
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
        let a = self.points.partition_point(|p| p.time < start.time);
        let b = self.points.partition_point(|p| p.time <= end.time);
        let incoming = Point::new(start.time, self.interpolate(a, start.time, default));
        let outgoing = Point::new(end.time, self.interpolate(b, end.time, default));
        self.points.splice(a..b, [incoming, start, end, outgoing]);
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
