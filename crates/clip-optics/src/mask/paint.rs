//! Nondestructive drawing on sampled optical planes. Geometry in millimeters
//! is rasterized again for each wavelength, resolution and image tile.
use super::{C, falloff};
use crate::field::Grid;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Point = [f64; 2];

/// A rectangular tile with square pixels. `origin_px` locates the zero
/// of the physical coordinates relative to the tile's top-left pixel center.
#[derive(Clone, Copy, Debug)]
pub struct Raster {
    pub size: [usize; 2],
    pub origin_px: Point,
    pub pitch_mm: f64,
}

impl Raster {
    pub fn xy(self, x: usize, y: usize) -> Point {
        let [cx, cy] = self.origin_px;
        [
            (x as f64 - cx) * self.pitch_mm,
            (y as f64 - cy) * self.pitch_mm,
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Brush,
    Disk,
    Ring,
    Rectangle,
    Wedge,
    Line,
    Polygon,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ink {
    #[default]
    Amplitude,
    Phase,
    Restore,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Stroke {
    pub shape: Shape,
    pub points: Vec<Point>,
    pub ink: Ink,
    pub radius_mm: f64,
    pub feather_mm: f64,
    pub amplitude: f64,
    pub phase_deg: f64,
    pub sector_deg: f64,
    pub conjugate: bool,
}

impl Default for Stroke {
    fn default() -> Self {
        Self {
            shape: Shape::Brush,
            points: Vec::new(),
            ink: Ink::Amplitude,
            radius_mm: 0.07,
            feather_mm: 0.,
            amplitude: 0.,
            phase_deg: 90.,
            sector_deg: 40.,
            conjugate: true,
        }
    }
}

fn distance(a: Point, b: Point) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn line_distance([x, y]: Point, [a, b]: Point, [c, d]: Point) -> f64 {
    let (dx, dy) = (c - a, d - b);
    let t = (((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy).max(1e-30)).clamp(0., 1.);
    (x - a - t * dx).hypot(y - b - t * dy)
}

fn polygon(points: &[Point], p: Point) -> f64 {
    let mut inside = false;
    let mut edge = f64::INFINITY;
    for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1])
        {
            inside = !inside;
        }
        edge = edge.min(line_distance(p, a, b));
    }
    if inside { -edge } else { edge }
}

impl Stroke {
    pub fn valid(&self) -> bool {
        let cap = if self.shape == Shape::Polygon {
            128
        } else {
            2048
        };
        self.points.len() <= cap
            && self.points.iter().flatten().all(|v| v.abs() <= 1e5)
            && (1e-7..=1e4).contains(&self.radius_mm)
            && (0.0..=1e4).contains(&self.feather_mm)
            && (0.0..=1.).contains(&self.amplitude)
            && self.phase_deg.abs() <= 3600.
            && (1.0..=360.).contains(&self.sector_deg)
    }

    pub fn translate(&mut self, [dx, dy]: Point) {
        for [x, y] in &mut self.points {
            *x += dx;
            *y += dy;
        }
    }

    /// Signed distance to the drawn shape. A negative distance is inside.
    pub fn distance(&self, p: Point) -> f64 {
        let (Some(&a), Some(&b)) = (self.points.first(), self.points.last()) else {
            return f64::INFINITY;
        };
        let r = distance(a, b);
        let d = distance(a, p);
        let width = self.radius_mm;
        match self.shape {
            Shape::Brush => {
                self.points
                    .windows(2)
                    .map(|pair| line_distance(p, pair[0], pair[1]))
                    .fold(d, f64::min)
                    - width
            }
            Shape::Line => line_distance(p, a, b) - width,
            Shape::Disk => d - if r == 0. { width } else { r },
            Shape::Ring => (d - r).abs() - width,
            Shape::Rectangle => (0..2)
                .map(|k| (p[k] - (a[k] + b[k]) * 0.5).abs() - (a[k] - b[k]).abs() * 0.5)
                .fold(f64::NEG_INFINITY, f64::max),
            Shape::Polygon if self.points.len() >= 3 => polygon(&self.points, p),
            Shape::Polygon => line_distance(p, a, b) - width,
            Shape::Wedge => {
                let alpha = (b[1] - a[1]).atan2(b[0] - a[0]);
                let theta = (p[1] - a[1]).atan2(p[0] - a[0]);
                let angle = (theta - alpha).cos().clamp(-1., 1.).acos();
                (d - r).max(d * (angle - 0.5 * self.sector_deg.to_radians()))
            }
        }
    }

    fn bounds(&self, points: &[Point]) -> [Point; 2] {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in points {
            for k in 0..2 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let mut pad = self.radius_mm + self.feather_mm;
        if matches!(self.shape, Shape::Disk | Shape::Ring | Shape::Wedge) {
            pad += distance(min, max);
        }
        [min.map(|v| v - pad), max.map(|v| v + pad)]
    }

    fn raster_part(
        &self,
        g: Raster,
        points: &[Point],
        coverage: &mut [f32],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let pitch = g.pitch_mm;
        let [lo, hi] = self.bounds(points);
        let corner = |at: Point, margin: f64| -> [usize; 2] {
            std::array::from_fn(|k| {
                (at[k] / pitch + g.origin_px[k] + margin).clamp(0., g.size[k] as f64) as usize
            })
        };
        let [x0, y0] = corner(lo, -1.);
        let [x1, y1] = corner(hi, 2.);
        for y in y0..y1 {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            for x in x0..x1 {
                let i = x + y * g.size[0];
                let point = g.xy(x, y);
                let sd = if self.shape == Shape::Brush {
                    line_distance(point, points[0], points[points.len() - 1]) - self.radius_mm
                } else {
                    self.distance(point)
                };
                let a = falloff(sd, self.feather_mm.max(pitch)) as f32;
                coverage[i] = coverage[i].max(a);
            }
        }
        Ok(())
    }

    /// Rasterize one stroke into a zeroed or reused tile. Overlapping
    /// segments take the maximum coverage so slow strokes do not darken.
    pub fn coverage(
        &self,
        tile: Raster,
        dest: &mut [f32],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if tile.size[0].checked_mul(tile.size[1]) != Some(dest.len())
            || !tile.origin_px.iter().all(|v| v.is_finite())
            || !(1e-12..=1e8).contains(&tile.pitch_mm)
            || !self.valid()
        {
            return Err("Invalid stroke or drawing surface.".into());
        }
        dest.fill(0.);
        if self.points.is_empty() {
            return Ok(());
        }
        if self.shape == Shape::Brush && self.points.len() > 1 {
            for segment in self.points.windows(2) {
                self.raster_part(tile, segment, dest, cancel)?;
            }
        } else {
            self.raster_part(tile, &self.points, dest, cancel)?;
        }
        Ok(())
    }

    fn blend(&self, z: C, base: C, w: f64, symmetric: bool, fixed: bool) -> C {
        let target = match self.ink {
            Ink::Amplitude => C::from_polar(self.amplitude, z.arg()),
            Ink::Restore => base,
            Ink::Phase => {
                // Interpolate on the unit circle. A linear complex blend
                // would turn a π phase edge into an absorbing strip.
                let phase = self.phase_deg.to_radians();
                let target = if symmetric { -phase } else { phase };
                let delta = target - z.arg();
                let step = delta.sin().atan2(delta.cos());
                let angle = z.arg() + w * step;
                return if self.conjugate && fixed {
                    // DC and the self-paired Nyquist bins must be real.
                    C::from(z.norm().copysign(angle.cos()))
                } else {
                    C::from_polar(z.norm(), angle)
                };
            }
        };
        z + w * (target - z)
    }
}

/// Contiguous rows in the Fourier plane and their periodically inverted
/// partners. The Nyquist row is processed alone so the partner rows always
/// form a contiguous strip. Keep only two coverage strips across all strokes.
pub(super) fn paint(
    strokes: &[Stroke],
    g: Grid,
    start: usize,
    dest: &mut [C],
    cancel: &AtomicBool,
) -> Result<(), String> {
    if strokes.is_empty() {
        return Ok(());
    }
    let base = dest.to_vec();
    let n = g.side();
    let rows = dest.len() / n;
    let mirror = (n - (start + rows - 1)) % n;
    let tile = |y: usize| Raster {
        size: [n, rows],
        origin_px: [(n / 2) as f64, (n / 2) as f64 - y as f64],
        pitch_mm: g.pitch_mm(),
    };
    let mut local = vec![0f32; dest.len()];
    let mut reflected = Vec::new();
    for stroke in strokes {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        stroke.coverage(tile(start), &mut local, cancel)?;
        if stroke.conjugate {
            reflected.resize(dest.len(), 0.);
            stroke.coverage(tile(mirror), &mut reflected, cancel)?;
        }
        for (j, z) in dest.iter_mut().enumerate() {
            let i = start * n + j;
            let other = g.opposite(i);
            let (weight, symmetric) = if stroke.conjugate {
                let w = reflected[other - mirror * n];
                (
                    local[j].max(w),
                    w > local[j] || (w == local[j] && other < i),
                )
            } else {
                (local[j], false)
            };
            if weight > 0. {
                *z = stroke.blend(*z, base[j], weight as f64, symmetric, i == other);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translated_rows_match_monolithic_rectangular_paint() {
        let s = Stroke {
            points: vec![[-0.3, -0.17], [0.42, 0.2], [0.5, 0.25]],
            feather_mm: 0.014,
            ..Default::default()
        };
        let tile = Raster {
            size: [73, 51],
            pitch_mm: 0.015,
            origin_px: [36., 25.],
        };
        let mut whole = vec![0.; 73 * 51];
        let mut part = vec![1.; 73 * 9];
        let cancel = false.into();
        s.coverage(tile, &mut whole, &cancel).unwrap();
        assert!(whole.iter().any(|&v| v > 0.5));
        s.coverage(
            Raster {
                size: [73, 9],
                origin_px: [36., 25. - 31.],
                ..tile
            },
            &mut part,
            &cancel,
        )
        .unwrap();
        assert_eq!(part, &whole[31 * 73..40 * 73]);
        assert!(s.coverage(tile, &mut part, &cancel).is_err());
    }
}
