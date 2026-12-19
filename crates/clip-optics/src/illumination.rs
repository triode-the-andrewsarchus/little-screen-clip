//! Köhler illumination by positive quadrature over independent source
//! directions. All positions in one mode retain mutual phase. Fields from
//! distinct source points are combined only after square-law detection.
//!
//! Directions are transverse direction cosines in air. The direction
//! cosines divided by the wavelength are object-space spatial frequencies.
//! See [angular source integration](https://open.bu.edu/server/api/core/bitstreams/2bdbe92c-c0ec-4304-b4ce-fcac565dc173/content#page=6)
//! and the [Jacobi construction of Gaussian quadrature](https://dlmf.nist.gov/3.5#vi).
use crate::{
    C,
    field::{Field, Grid, phasor},
};
use nalgebra::{DMatrix, SymmetricEigen};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Profile {
    #[default]
    Point,
    Pair,
    Disk,
    Annulus,
    Gaussian,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub profile: Profile,
    /// Center in units of 10⁻³ numerical aperture.
    pub center: [f64; 2],
    /// Outer radius, pair half-separation, or Gaussian one-axis σ in 10⁻³ NA.
    pub radius: f64,
    /// Inner radius of the annulus divided by its outer radius.
    pub inner: f64,
    pub azimuth_deg: f64,
    pub order: usize,
}

impl Default for Source {
    fn default() -> Self {
        Self {
            profile: Profile::Point,
            center: [0.; 2],
            radius: 0.5,
            inner: 0.75,
            azimuth_deg: 0.,
            order: 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    pub direction: [f64; 2],
    pub weight: f64,
}

impl Mode {
    pub fn spatial_frequency(self, nm: f64) -> [f64; 2] {
        self.direction.map(|v| v / (nm * 1e-6))
    }

    /// Separable ramps reduce the number of trigonometric evaluations from
    /// the area of the field to the sum of its two dimensions.
    pub fn illuminate(self, field: &mut Field) {
        if self.direction == [0.; 2] {
            return;
        }
        let g = field.grid();
        let n = g.side();
        let [x, y] = self.spatial_frequency(g.nm()).map(|f| {
            (0..n)
                .map(|j| phasor((j as f64 - (n / 2) as f64) * g.pitch_mm() * f))
                .collect::<Vec<_>>()
        });
        for (row, v) in field.samples_mut().chunks_exact_mut(n).zip(y) {
            for (z, u) in row.iter_mut().zip(&x) {
                *z *= v * u;
            }
        }
    }
}

/// Orthogonal-polynomial Jacobi matrix. The first eigenvector components
/// give weights normalized to a probability distribution. Normal space uses
/// probabilists' Hermite polynomials, so the variance is one.
fn nodes(n: usize, normal: bool) -> Vec<(f64, f64)> {
    let mut a = DMatrix::zeros(n, n);
    for i in 1..n {
        let k = i as f64;
        let entry = if normal {
            k.sqrt()
        } else {
            k / (4. * k * k - 1.).sqrt()
        };
        a[(i - 1, i)] = entry;
        a[(i, i - 1)] = entry;
    }
    let e = SymmetricEigen::new(a);
    (0..n)
        .map(|i| (e.eigenvalues[i], e.eigenvectors[(0, i)].powi(2)))
        .collect()
}

/// Independent contributions to one detector band. Directional weights
/// already include the fraction of power supplied by the angular source.
pub struct Mixture {
    pub directions: Vec<Mode>,
    pub independent: f64,
}

impl Mixture {
    /// Each directional field propagates once. All independent object
    /// pixels share a single intensity convolution.
    pub fn exposures(&self) -> usize {
        self.directions.len() + usize::from(self.independent > 0.)
    }
}

impl Source {
    /// Allocate power between angular illumination and independently
    /// emitting pixels. A zero share skips all directional calculations.
    pub fn mixture(self, share: f64) -> Result<Mixture, String> {
        if !(0.0..=1.).contains(&share) {
            return Err("Invalid illumination fraction.".into());
        }
        let mut directions = if share > 0. {
            self.modes()?
        } else {
            Vec::new()
        };
        for mode in &mut directions {
            mode.weight *= share;
        }
        Ok(Mixture {
            directions,
            independent: 1. - share,
        })
    }

    pub fn valid(self) -> bool {
        (1..=7).contains(&self.order)
            && self.center.into_iter().all(|v| v.abs() <= 500.)
            && (0.0..=500.).contains(&self.radius)
            && (0.0..=1.).contains(&self.inner)
            && self.azimuth_deg.abs() <= 360.
    }

    pub fn extended(self) -> bool {
        self.profile != Profile::Point && self.radius > 0.
    }

    pub fn modes(self) -> Result<Vec<Mode>, String> {
        if !self.valid() {
            return Err("Invalid illumination geometry or quadrature order.".into());
        }
        let mut modes = vec![];
        let azimuth = self.azimuth_deg.to_radians();
        let mut add = |x: f64, y: f64, weight: f64| {
            let direction = [x, y].map(|v| v * self.radius);
            modes.push(Mode {
                direction: std::array::from_fn(|k| (self.center[k] + direction[k]) * 1e-3),
                weight,
            });
        };
        if !self.extended() {
            add(0., 0., 1.);
        } else {
            match self.profile {
                Profile::Pair => {
                    let (s, c) = azimuth.sin_cos();
                    add(c, s, 0.5);
                    add(-c, -s, 0.5);
                }
                Profile::Gaussian => {
                    let rule = nodes(2 * self.order + 1, true);
                    for &(x, u) in &rule {
                        for &(y, v) in &rule {
                            add(x, y, u * v);
                        }
                    }
                }
                Profile::Disk | Profile::Annulus => self.rings(add),
                Profile::Point => unreachable!(),
            }
        }
        if modes
            .iter()
            .any(|m| m.direction[0].hypot(m.direction[1]) >= 1.)
        {
            return Err(
                "The source includes non-propagating directions. Reduce its extent or tilt.".into(),
            );
        }
        let sum = modes.iter().map(|m| m.weight).sum::<f64>();
        for m in &mut modes {
            m.weight /= sum;
        }
        // Cache the modes contributing most energy first.
        modes.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        Ok(modes)
    }

    fn rings(self, mut add: impl FnMut(f64, f64, f64)) {
        // Uniform area in an annulus is uniform in squared radius.
        let inner = if self.profile == Profile::Disk {
            0.
        } else {
            self.inner * self.inner
        };
        let count = 4 * self.order;
        for (x, w) in nodes(if inner == 1. { 1 } else { self.order }, false) {
            let r = (inner + (1. - inner) * 0.5 * (x + 1.)).sqrt();
            for i in 0..count {
                let (s, c) =
                    (self.azimuth_deg.to_radians() + TAU * i as f64 / count as f64).sin_cos();
                add(r * c, r * s, w / count as f64);
            }
        }
    }

    /// Complex degree of coherence between two points separated by d in mm.
    pub fn coherence(self, d: [f64; 2], nm: f64) -> Result<C, String> {
        if !d.iter().all(|v| v.is_finite()) || !(1.0..=1e7).contains(&nm) {
            return Err("Invalid separation or wavelength.".into());
        }
        Ok(self
            .modes()?
            .iter()
            .map(|m| {
                let [x, y] = m.spatial_frequency(nm);
                phasor(x * d[0] + y * d[1]) * m.weight
            })
            .sum())
    }

    pub fn warnings(self, grid: Grid, span_mm: f64, modes: &[Mode]) -> Vec<String> {
        let mut warnings = vec![];
        let highest = modes
            .iter()
            .flat_map(|m| m.spatial_frequency(grid.nm()).map(f64::abs))
            .fold(0., f64::max);
        if highest * grid.pitch_mm() >= 0.5 {
            warnings.push("An illumination tilt exceeds the grid Nyquist frequency. Reduce source angles or decrease pitch.".into());
        }
        if modes
            .iter()
            .any(|m| m.direction[0].hypot(m.direction[1]) > 0.25)
        {
            warnings.push("Wide illumination cone. Scalar and paraxial pupil approximations may be inaccurate.".into());
        }
        if modes.len() > 2
            && span_mm * self.radius * 1e-3 / grid.wavelength_mm() > 0.5 * self.order as f64
        {
            warnings.push("The illumination quadrature may miss fringes across this object. Increase angular order and compare results.".into());
        }
        warnings
    }
}

#[cfg(test)]
mod tests;
