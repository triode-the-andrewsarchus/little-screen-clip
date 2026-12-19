//! Eikonal propagation in a smooth isotropic index distribution n(x,y).
//! X is axial, Y is meridional and Z is invariant. The ray may point in
//! any spatial direction. Thickness and coordinates are in millimeters.
mod integrate;
use crate::formula::{Expr, Scope};
pub use integrate::{Exit, Segment};
use nalgebra::Vector3;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
type V = Vector3<f64>;

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Profile {
    #[default]
    ParabolicY,
    LinearY,
    Radial,
    /// A bounded expression for the dimensionless index perturbation.
    /// x and y are *local* coordinates in millimeters, nm is wavelength.
    Formula(String),
}

enum Shape {
    Quadratic {
        xx: f64,
        yy: f64,
        y: f64,
    },
    Expression {
        program: Arc<Expr>,
        nm: f64,
        scale: f64,
    },
}

pub struct Medium {
    half: [f64; 2],
    index: f64,
    shape: Shape,
}

impl Medium {
    pub fn new(
        profile: &Profile,
        half: [f64; 2],
        index: f64,
        delta: f64,
        nm: f64,
    ) -> Result<Self, String> {
        if !half.iter().all(|h| (1e-6..=1e6).contains(h))
            || !(1.0..=5.).contains(&index)
            || delta.abs() > 1.
            || !delta.is_finite()
            || !(1.0..=1e7).contains(&nm)
        {
            return Err("Gradient glass needs valid dimensions, index and wavelength.".into());
        }
        let [x, y] = half;
        let parabola = -delta / (y * y);
        let shape = match profile {
            Profile::ParabolicY => Shape::Quadratic {
                xx: 0.,
                yy: parabola,
                y: 0.,
            },
            Profile::LinearY => Shape::Quadratic {
                xx: 0.,
                yy: 0.,
                y: delta / y,
            },
            Profile::Radial => Shape::Quadratic {
                xx: -delta / (x * x),
                yy: parabola,
                y: 0.,
            },
            Profile::Formula(src) => Shape::Expression {
                program: Scope::Field.cached(src)?,
                nm,
                scale: delta,
            },
        };
        Ok(Self { half, index, shape })
    }

    pub fn at(&self, x: f64, y: f64) -> Option<f64> {
        match &self.shape {
            Shape::Quadratic { xx, yy, y: linear } => {
                Some((self.index + xx * x * x + (yy * y + linear) * y).max(1.001))
            }
            Shape::Expression { program, scale, nm } => {
                let n = self.index + scale * program.at(x, y, *nm);
                (1.001..=5.).contains(&n).then_some(n)
            }
        }
    }

    /// Axial chord OPD relative to air for a thin phase screen. Simpson
    /// estimates on nested grids expose a phase convergence diagnostic.
    pub fn chord(&self, y: f64, steps: usize) -> Option<[f64; 2]> {
        let count = steps.clamp(16, 512).next_multiple_of(4);
        let dx = 2. * self.half[0] / count as f64;
        let weight = |i: usize, m| {
            if i == 0 || i == m {
                1.
            } else if i.is_multiple_of(2) {
                2.
            } else {
                4.
            }
        };
        let (mut fine, mut coarse) = (0., 0.);
        for i in 0..=count {
            let x = i as f64 * dx - self.half[0];
            let excess = self.at(x, y)? - 1.;
            fine += weight(i, count) * excess;
            if i.is_multiple_of(2) {
                coarse += weight(i / 2, count / 2) * excess;
            }
        }
        Some([fine * dx / 3., coarse * 2. * dx / 3.])
    }

    fn sample(&self, r: V) -> Option<(f64, V)> {
        let [a, b] = self.half;
        let (x, y) = (r.x.clamp(-a, a), r.y.clamp(-b, b));
        let n = self.at(x, y)?;
        let gradient = match &self.shape {
            Shape::Quadratic { .. } if n <= 1.001 => V::zeros(),
            Shape::Quadratic { xx, yy, y: linear } => V::new(2. * xx * x, 2. * yy * y + linear, 0.),
            Shape::Expression { .. } => {
                // Centered differences in the interior, one-sided at a face.
                let bounds = |x: f64, r: f64| [(x - r * 1e-5).max(-r), (x + r * 1e-5).min(r)];
                let [l, h] = bounds(x, a);
                let [u, v] = bounds(y, b);
                let dx = (self.at(h, y)? - self.at(l, y)?) / (h - l);
                let dy = (self.at(x, v)? - self.at(x, u)?) / (v - u);
                V::new(dx, dy, 0.)
            }
        };
        Some((n, gradient))
    }
}

#[cfg(test)]
mod tests;
