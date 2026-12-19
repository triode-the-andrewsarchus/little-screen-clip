//! Transverse Jones fields, expressed in the same S/P basis as the ray engine.
//! A polarized coherent mode always has unit polarization where its power is
//! nonzero. Incoherent mixtures are summed in Stokes space at the detector.
mod basis;
pub(crate) use basis::validate;
pub use basis::{Axis, Basis, Stokes};
mod matrix;
use super::{Field, Grid, Propagation, phasor};
use crate::C;
pub use matrix::Matrix;

/// Bench S is the projection of the horizontal image axis Z into the plane
/// transverse to the unit propagation direction. Near the poles use Y.
/// The other axis is P = direction × S.
pub fn reference(dir: nalgebra::Vector3<f64>) -> nalgebra::Vector3<f64> {
    use nalgebra::Vector3;
    let anchor = if dir.z.abs() < 1. - 1e-12 {
        Vector3::z()
    } else {
        Vector3::y()
    };
    (anchor - dir * dir.dot(&anchor)).normalize()
}

/// Parallel-transport a transverse axis on the shortest great-circle arc
/// from one unit ray direction to the next. Exactly antipodal directions
/// require an explicit incidence frame (e.g. a mirror).
pub fn transport(
    axis: nalgebra::Vector3<f64>,
    from: nalgebra::Vector3<f64>,
    to: nalgebra::Vector3<f64>,
) -> Option<nalgebra::Vector3<f64>> {
    let denom = 1. + from.dot(&to);
    (denom > 1e-12).then(|| axis - (from + to) * (axis.dot(&to) / denom))
}

#[derive(Debug, Clone)]
pub struct Jones {
    s: Field,
    p: Field,
}

pub fn vector(axis_deg: f64, ellipticity_deg: f64) -> [C; 2] {
    let (s, c) = axis_deg.to_radians().sin_cos();
    let (b, a) = ellipticity_deg.to_radians().sin_cos();
    [C::new(c * a, -s * b), C::new(s * a, c * b)]
}

pub fn stokes([s, p]: [C; 2]) -> [f64; 4] {
    let z = 2. * p * s.conj();
    [
        s.norm_sqr() + p.norm_sqr(),
        s.norm_sqr() - p.norm_sqr(),
        z.re,
        z.im,
    ]
}

/// Applies a rotated diagonal Jones matrix. Axis angles are measured from
/// S toward P. Retardance is the phase of the slow axis minus the fast axis.
pub fn element([s, p]: [C; 2], axis_deg: f64, [a, b]: [C; 2]) -> [C; 2] {
    let (sin, cos) = axis_deg.to_radians().sin_cos();
    let u = a * (s * cos + p * sin);
    let v = b * (p * cos - s * sin);
    [u * cos - v * sin, u * sin + v * cos]
}

impl Jones {
    pub fn new(s: Field, p: Field) -> Result<Self, String> {
        if s.grid() != p.grid() {
            return Err("Jones components need identical sampling.".into());
        }
        Ok(Self { s, p })
    }
    pub fn polarized(mut s: Field, axis_deg: f64, ellipticity_deg: f64) -> Self {
        let mut p = s.clone();
        let [a, b] = vector(axis_deg, ellipticity_deg);
        for (s, p) in s.data.iter_mut().zip(&mut p.data) {
            *s *= a;
            *p *= b;
        }
        Self { s, p }
    }
    pub fn grid(&self) -> Grid {
        self.s.grid
    }
    pub fn components(&self) -> [&Field; 2] {
        [&self.s, &self.p]
    }
    /// For internal transforms which apply the same grid change to both
    /// components. Discard the pair if either operation fails.
    pub(crate) fn components_mut(&mut self) -> [&mut Field; 2] {
        [&mut self.s, &mut self.p]
    }
    pub fn samples(&self) -> impl Iterator<Item = [C; 2]> + '_ {
        self.s.data.iter().zip(&self.p.data).map(|(&s, &p)| [s, p])
    }
    pub fn map(&mut self, mut op: impl FnMut(f64, f64, [C; 2]) -> [C; 2]) {
        let Ok(()) = self.try_map(|x, y, v| Ok::<_, std::convert::Infallible>(op(x, y, v)));
    }

    /// Evaluate a local element in row-major order. On failure the caller
    /// discards the partially transformed field. Useful for sampled formulas
    /// and early cancellation during expensive screen evaluations.
    pub fn try_map<E>(
        &mut self,
        mut op: impl FnMut(f64, f64, [C; 2]) -> Result<[C; 2], E>,
    ) -> Result<(), E> {
        for (i, (s, p)) in self.s.data.iter_mut().zip(&mut self.p.data).enumerate() {
            let [x, y] = self.s.grid.xy(i);
            [*s, *p] = op(x, y, [*s, *p])?;
        }
        Ok(())
    }

    /// Apply a spatial-frequency dependent Jones element in lp/mm. The
    /// closure can run in parallel. On failure discard this field.
    pub fn try_spectrum<E: Send>(
        &mut self,
        op: impl Fn([f64; 2], [C; 2]) -> Result<[C; 2], E> + Send + Sync,
    ) -> Result<(), E> {
        let grid = self.grid();
        self.s.fft(false);
        self.p.fft(false);
        let rows = self
            .s
            .data
            .chunks_mut(grid.side())
            .zip(self.p.data.chunks_mut(grid.side()));
        crate::try_tiles(rows.enumerate(), |(row, (s, p))| {
            for (col, (a, b)) in s.iter_mut().zip(p).enumerate() {
                [*a, *b] = op(grid.frequency(row * grid.side() + col), [*a, *b])?;
            }
            Ok::<_, E>(())
        })?;
        self.s.fft(true);
        self.p.fft(true);
        Ok(())
    }

    pub fn plate(&mut self, axis_deg: f64, delay_nm: f64) {
        let b = phasor(delay_nm / self.grid().nm);
        self.map(|_, _, v| element(v, axis_deg, [C::from(1.), b]));
    }
    pub fn analyzer(&mut self, axis_deg: f64, leakage: f64) {
        let b = C::from(leakage.clamp(0., 1.).sqrt());
        self.map(|_, _, v| element(v, axis_deg, [C::from(1.), b]));
    }
    pub fn propagate(&mut self, z_mm: f64, model: Propagation) -> Result<(), String> {
        self.s.propagate(z_mm, model)?;
        self.p.propagate(z_mm, model)
    }
    pub fn focal_transform(&mut self, f_mm: f64) -> Result<(), String> {
        self.s.focal_transform(f_mm)?;
        self.p.focal_transform(f_mm)
    }
    /// Apply a polarization-independent lens. Returns true for a
    /// sampled phase step larger than half a wave within the aperture.
    pub fn lens(
        &mut self,
        f_mm: f64,
        center: [f64; 2],
        radius: Option<f64>,
    ) -> Result<bool, String> {
        let mut lens = super::ThinLens::new(self.grid(), f_mm, center, radius)?;
        self.map(|x, y, v| {
            let h = lens.transmission(x, y, |_, _| 0.);
            v.map(|z| z * h)
        });
        Ok(lens.undersampled())
    }
    pub fn power(&self) -> f64 {
        self.s.power() + self.p.power()
    }
}

impl Jones {
    /// Reflect a planar beam. Positive image Y is S × k, so a reflection
    /// reverses the image rows about the centered origin. The supplied
    /// amplitudes include the sign of the reflected P basis vector.
    pub fn fold(&mut self, coefficients: [C; 2]) {
        let n = self.grid().side();
        for (component, gain) in self.components_mut().into_iter().zip(coefficients) {
            let data = &mut component.data;
            for y in 1..n / 2 {
                let (top, bottom) = data.split_at_mut((n - y) * n);
                top[y * n..(y + 1) * n].swap_with_slice(&mut bottom[..n]);
            }
            for z in data {
                *z *= gain;
            }
        }
    }

    /// Move a beam onto a common detector's row grid without periodic
    /// repetition. Positive offset moves the beam toward increasing Y.
    pub fn translate_y(&mut self, offset_mm: f64) -> Result<(), String> {
        if !offset_mm.is_finite() {
            return Err("The beam offset must be finite.".into());
        }
        let g = self.grid();
        let rows = offset_mm / g.pitch_mm();
        for component in self.components_mut() {
            super::transform::shift_rows(&mut component.data, g.side(), rows);
        }
        Ok(())
    }
}
