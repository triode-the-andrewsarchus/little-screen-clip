//! A spectral stroke is a narrow strip following a frequency contour. Store
//! the path relative to the selection so resizing and moving it stay cheap.
use super::{Action, Edit};
use crate::{Curve, Point, Shape, equalizer::Channel};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const MAX_PARTIALS: u8 = 32;
pub const MAX_POINTS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    pub channel: Channel,
    /// Number of bands including the fundamental.
    pub partials: u8,
    contour: Option<Arc<Contour>>,
}

impl Default for Brush {
    fn default() -> Self {
        Self {
            channel: Channel::Stereo,
            partials: 1,
            contour: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Contour {
    /// Full bandwidth, as a fraction of the selection height.
    width: f32,
    /// Linear normalized time and height within the available travel.
    path: Curve,
}

impl Brush {
    pub(super) fn plain(&self) -> bool {
        *self == Self::default()
    }
    pub(super) fn valid(&self) -> bool {
        (1..=MAX_PARTIALS).contains(&self.partials)
            && self.contour.as_deref().is_none_or(Contour::valid)
    }
    /// Normalized vertices in drawing order, or none for a rectangle.
    pub fn points(&self) -> Option<&[Point]> {
        self.contour
            .as_ref()
            .map(|line| line.path.points.as_slice())
    }
}

impl Contour {
    fn valid(&self) -> bool {
        let p = &self.path.points;
        (2..=MAX_POINTS).contains(&p.len())
            && self.width > 0.
            && self.width <= 1.
            && self.path.shape == Shape::Linear
            && p[0].time == 0.
            && p[p.len() - 1].time == 1.
            && p.windows(2).all(|w| w[0].time < w[1].time)
            && self.path.valid(0.0..=1.)
    }
}

/// The selected band at one project time. Overtones have the same width in Hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    pub low: f32,
    pub high: f32,
}

impl Band {
    pub fn center(self) -> f32 {
        self.low.midpoint(self.high)
    }

    /// Zero-based index, so partial 0 is the fundamental.
    pub fn partial(self, index: u8) -> Self {
        let offset = self.center() * f32::from(index);
        Self {
            low: self.low + offset,
            high: self.high + offset,
        }
    }
}

impl Edit {
    /// Trace absolute project seconds and frequencies, in time order.
    /// Keep the entire stroke inside the sampled spectrum. A horizontal
    /// stroke is equivalent to a rectangle and needs no extra path data.
    pub fn stroke(points: &[Point], width: f32, nyquist: f32) -> Option<Self> {
        if !(2..=MAX_POINTS).contains(&points.len())
            || !nyquist.is_finite()
            || !(width > 0. && width <= nyquist)
            || points.windows(2).any(|w| w[0].time >= w[1].time)
            || points
                .iter()
                .any(|p| !p.time.is_finite() || !p.value.is_finite())
        {
            return None;
        }
        let start = points.first()?.time;
        let end = points.last()?.time;
        let mut path = Curve::default();
        let half = width * 0.5;
        let mut min = nyquist;
        let mut max = 0_f32;
        for p in points {
            let hz = p.value.clamp(half, nyquist - half);
            min = min.min(hz);
            max = max.max(hz);
            path.points
                .push(Point::new((p.time - start) / (end - start), hz));
        }
        let mut edit = Self::rectangle(start, end, min - half, max + half);
        if min < max {
            for p in &mut path.points {
                p.value = (p.value - min) / (max - min);
            }
            edit.brush.contour = Some(Arc::new(Contour {
                width: width / (width + (max - min)),
                path,
            }));
        }
        edit.valid().then_some(edit)
    }

    pub fn rectangle(start: f64, end: f64, low_hz: f32, high_hz: f32) -> Self {
        Self {
            start,
            end,
            low_hz,
            high_hz,
            action: Action::Gain(-9.),
            fade_ms: 6.,
            feather_hz: 12.,
            enabled: true,
            brush: Brush::default(),
        }
    }

    pub fn band_at(&self, time: f64) -> Band {
        let mut band = Band {
            low: self.low_hz,
            high: self.high_hz,
        };
        if let Some(line) = &self.brush.contour {
            let y = line
                .path
                .at((time - self.start) / (self.end - self.start), 0.);
            let height = self.high_hz - self.low_hz;
            let width = height * line.width;
            band.low += (height - width) * y;
            band.high = band.low + width;
        }
        band
    }

    /// Crop before shifting. Stretching a whole contour to fit a cut would
    /// target the wrong pitch on both sides of the splice.
    pub(crate) fn fragment(&self, start: f64, end: f64) -> Self {
        let mut part = Self {
            start,
            end,
            ..self.clone()
        };
        if let Some(line) = &self.brush.contour {
            let range = self.end - self.start;
            let a = (start - self.start) / range;
            let b = (end - self.start) / range;
            let mut path = line.path.segment(a, b);
            if path.points.is_empty() {
                path.points = vec![
                    Point::new(0., line.path.at(a, 0.)),
                    Point::new(1., line.path.at(a, 0.)),
                ];
            } else {
                for p in &mut path.points {
                    p.time = (p.time - a) / (b - a);
                }
            }
            part.brush.contour = Some(Arc::new(Contour {
                width: line.width,
                path,
            }));
        }
        part
    }
}
