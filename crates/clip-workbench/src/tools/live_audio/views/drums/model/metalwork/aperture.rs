//! All planar coordinates are in outer radii. A cut's width and length
//! are fractions of the instrument *diameter*, so a width of 0.1 has a
//! half-width of 0.1 in these coordinates.
use super::{PI, Pt, TAU, unit};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Circle,
    Ellipse,
    Capsule,
    Slot,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cutter {
    pub shape: Shape,
    pub width: f32,
    pub length: f32,
    pub angle: f32,
}

impl Cutter {
    pub fn round(width: f32) -> Self {
        Self {
            shape: Shape::Circle,
            width,
            length: width,
            angle: 0.,
        }
    }

    pub(super) fn valid(self) -> bool {
        (0.001..=0.4).contains(&self.width)
            && (0.001..=0.55).contains(&self.length)
            && self.angle.is_finite()
    }

    fn half_length(self) -> f32 {
        if self.shape == Shape::Circle {
            self.width
        } else {
            self.length.max(self.width)
        }
    }
}

impl Default for Cutter {
    fn default() -> Self {
        Self::round(0.055)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    pub center: [f32; 2],
    pub tool: Cutter,
}

impl Cut {
    pub(super) fn valid(self) -> bool {
        self.tool.valid() && self.center.iter().all(|x| (-1.2..=1.2).contains(x))
    }

    pub fn bore(self) -> Bore {
        let x = unit(self.tool.angle);
        Bore {
            center: Pt::from(self.center),
            shape: self.tool.shape,
            a: self.tool.half_length(),
            b: self.tool.width,
            x,
            y: Pt::new(-x.y, x.x),
        }
    }
}

/// The very same convex silhouette supplies both collision tests and
/// the integration mask. Slots have square ends, capsules round ends.
#[derive(Clone, Copy, Debug)]
pub struct Bore {
    pub center: Pt,
    shape: Shape,
    a: f32,
    b: f32,
    x: Pt,
    y: Pt,
}

impl Bore {
    fn local(&self, v: Pt) -> Pt {
        Pt::new(self.x.dot(&v), self.y.dot(&v))
    }

    pub fn extent(&self) -> f32 {
        if self.shape == Shape::Slot {
            self.a.hypot(self.b)
        } else {
            self.a
        }
    }

    /// Length of free edge in units of the blank radius. For an ellipse
    /// Ramanujan's second approximation stays within 0.05% even in the
    /// limit of a slit.
    pub fn perimeter(&self) -> f32 {
        match self.shape {
            Shape::Circle => 2. * PI * self.a,
            Shape::Ellipse => {
                let sum = self.a + self.b;
                let h = ((self.a - self.b) / sum).powi(2);
                PI * sum * (1. + 3. * h / (10. + (4. - 3. * h).sqrt()))
            }
            Shape::Capsule => 2. * PI * self.b + 4. * (self.a - self.b),
            Shape::Slot => 4. * (self.a + self.b),
        }
    }

    pub fn area(&self) -> f32 {
        match self.shape {
            Shape::Circle | Shape::Ellipse => PI * self.a * self.b,
            Shape::Capsule => PI * self.b.powi(2) + 4. * self.b * (self.a - self.b),
            Shape::Slot => 4. * self.a * self.b,
        }
    }

    pub fn contains(&self, p: Pt) -> bool {
        let d = self.local(p - self.center);
        match self.shape {
            Shape::Circle => d.norm_squared() < self.b * self.b,
            Shape::Ellipse => (d.x / self.a).powi(2) + (d.y / self.b).powi(2) < 1.,
            Shape::Capsule => {
                (d.x.abs() - self.a + self.b).max(0.).powi(2) + d.y * d.y < self.b * self.b
            }
            Shape::Slot => d.x.abs() < self.a && d.y.abs() < self.b,
        }
    }

    // Maximum projection on a unit vector, relative to the centre.
    pub(super) fn support(&self, axis: Pt) -> f32 {
        let v = self.local(axis).abs();
        match self.shape {
            Shape::Circle => self.b,
            Shape::Ellipse => (self.a * v.x).hypot(self.b * v.y),
            Shape::Capsule => (self.a - self.b) * v.x + self.b,
            Shape::Slot => self.a * v.x + self.b * v.y,
        }
    }

    /// A separating axis proves clearance. Extra candidate directions
    /// bound the conservative error for nearly tangent curved outlines.
    pub(super) fn clear(&self, other: &Self, gap: f32) -> bool {
        let v = other.center - self.center;
        if v.norm_squared() >= (self.extent() + other.extent() + gap).powi(2) {
            return true;
        }
        let separates = |d: Pt| v.dot(&d).abs() >= gap + self.support(d) + other.support(d);
        [
            self.x,
            self.y,
            other.x,
            other.y,
            v.try_normalize(1e-8).unwrap_or(self.x),
        ]
        .into_iter()
        .any(separates)
            || (0..32).any(|k| separates(unit(PI * k as f32 / 32.)))
    }

    pub fn vertices(&self, resolution: usize) -> impl Iterator<Item = Pt> + '_ {
        let n = if self.shape == Shape::Slot {
            4
        } else {
            resolution.max(8).next_multiple_of(4)
        };
        (0..n).map(move |i| {
            let (s, c) = (TAU * i as f32 / n as f32).sin_cos();
            let (x, y) = match self.shape {
                Shape::Ellipse | Shape::Circle => (self.a * c, self.b * s),
                Shape::Capsule => {
                    // Sample both ends of both straight segments exactly.
                    let j = i % (n / 2);
                    let a = PI * (j as f32 / (n / 2 - 1) as f32 - 0.5);
                    let sign = if i < n / 2 { 1. } else { -1. };
                    (
                        sign * (self.a - self.b + self.b * a.cos()),
                        sign * self.b * a.sin(),
                    )
                }
                Shape::Slot => (
                    [1., 1., -1., -1.][i] * self.a,
                    [-1., 1., 1., -1.][i] * self.b,
                ),
            };
            self.center + x * self.x + y * self.y
        })
    }

    // Clip the parametric segment p + t*d to the opening, including
    // segments that start inside it. Used by the moving wire surface.
    pub fn interval(&self, p: Pt, d: Pt) -> Option<(f32, f32)> {
        let a = self.local(p - self.center);
        let b = self.local(d);
        match self.shape {
            Shape::Circle | Shape::Ellipse => {
                let scale = Pt::new(self.a, self.b);
                disc(a.component_div(&scale), b.component_div(&scale), 1.)
            }
            Shape::Slot => rect(a, b, self.a, self.b),
            Shape::Capsule => {
                let c = self.a - self.b;
                let mut span = rect(a, b, c, self.b);
                for end in [-c, c] {
                    if let Some((lo, hi)) = disc(a - Pt::new(end, 0.), b, self.b) {
                        span = Some(span.map_or((lo, hi), |(l, h)| (l.min(lo), h.max(hi))));
                    }
                }
                span
            }
        }
    }

    /// Move the stick tip onto the adjacent lip, with no allocations
    /// or iterative closest-point search in the audio callback.
    pub(super) fn lip(&self, p: Pt) -> Pt {
        let d = self.local(p - self.center);
        let sign = d.y.signum();
        let q = match self.shape {
            Shape::Slot if self.a - d.x.abs() < self.b - d.y.abs() => {
                Pt::new(self.a * d.x.signum(), d.y)
            }
            Shape::Slot => Pt::new(d.x, self.b * sign),
            Shape::Capsule => {
                let z = Pt::new(d.x.clamp(self.b - self.a, self.a - self.b), 0.);
                z + self.b * (d - z).try_normalize(1e-7).unwrap_or_else(Pt::y)
            }
            Shape::Ellipse | Shape::Circle => {
                let scale = Pt::new(self.a, self.b);
                let dir = d
                    .component_div(&scale)
                    .try_normalize(1e-7)
                    .unwrap_or_else(Pt::y);
                dir.component_mul(&scale)
            }
        };
        // Leave a few ULPs after the rotation and conversion to polar
        // coordinates, including on the smallest bores by the edge.
        let pad = 1. + 6. * f32::EPSILON / self.b;
        self.center + pad * (q.x * self.x + q.y * self.y)
    }
}

fn disc(p: Pt, d: Pt, r: f32) -> Option<(f32, f32)> {
    let len = d.norm_squared();
    let cross = p.perp(&d);
    let determinant = r * r * len - cross * cross;
    if determinant <= 0. {
        return None;
    }
    let mid = -p.dot(&d) / len;
    let delta = determinant.sqrt() / len;
    let lo = (mid - delta).max(0.);
    let hi = (mid + delta).min(1.);
    (lo < hi).then_some((lo, hi))
}

fn rect(p: Pt, d: Pt, x: f32, y: f32) -> Option<(f32, f32)> {
    let (mut lo, mut hi) = (0_f32, 1_f32);
    for (a, b, r) in [(p.x, d.x, x), (p.y, d.y, y)] {
        if b.abs() < 1e-9 {
            if a.abs() > r {
                return None;
            }
            continue;
        }
        let (l, h) = ((-r - a) / b, (r - a) / b);
        lo = lo.max(l.min(h));
        hi = hi.min(l.max(h));
    }
    (lo < hi).then_some((lo, hi))
}
