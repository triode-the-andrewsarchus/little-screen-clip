//! Two transverse polarizations on a shared, directly transmitted pupil.
//! Ray power carries the absolute unpolarized throughput. The ray's Jones
//! operator retains the ratio, leakage, handedness and phase of its channels.
//! Project the operator with the same flux weights as the scalar wavefront.
use super::{Model, Pupil, Ray};
mod point;
use crate::{
    C,
    field::{Grid, jones::Matrix, phasor},
    pupil::Amplitude,
};
pub use point::{Focus, Measurement};
use std::sync::atomic::AtomicBool;

pub struct VectorPupil {
    geometry: Pupil,
    operators: Vec<Matrix>,
    // Keep the unbinned operators for geometric comparisons. Their
    // intercepts can be distinct even when the exit directions coincide.
    rays: Vec<[C; 4]>,
    averaging_loss: f64,
    step: f64,
}

// Frobenius chord between unit directions in the eight real dimensions
// of a Jones operator. The common phase is significant for diffraction.
fn operator_step(p: &Pupil, operators: &[Matrix]) -> f64 {
    let mut maximum = 0.0_f64;
    for (i, neighbors) in super::project::illuminated(&p.bins, p.grid()) {
        let a = operators[i];
        let norm_a = a.throughput().sqrt();
        for j in neighbors {
            let b = operators[j];
            let norm_b = b.throughput().sqrt();
            if norm_a.min(norm_b) < 1e-8 {
                continue;
            }
            let chord =
                a.0.into_iter()
                    .zip(b.0)
                    .map(|(x, y)| (x / norm_a - y / norm_b).norm_sqr())
                    .sum::<f64>();
            maximum = maximum.max(chord);
        }
    }
    // The throughput norm is 1/√2 times the Frobenius norm.
    (maximum / 8.).min(1.).sqrt().asin() / std::f64::consts::PI
}

impl VectorPupil {
    /// Each ray supplies its power for unit unpolarized input, including all
    /// scalar losses. The Jones operator may omit common positive gains.
    /// Its phase must exclude the geometric optical path already in the ray.
    pub fn new(
        side: usize,
        nm: f64,
        model: Model,
        samples: Vec<(Ray, Matrix)>,
    ) -> Result<Self, String> {
        let mut rays = Vec::with_capacity(samples.len());
        let mut transfer = Vec::with_capacity(samples.len());
        for (ray, matrix) in samples {
            if ray.power == 0. {
                continue;
            }
            let rms = matrix.throughput().sqrt();
            if !rms.is_finite() || rms == 0. {
                return Err("A transmitted ray needs a nonzero finite Jones operator.".into());
            }
            rays.push(ray);
            transfer.push(matrix.0.map(|z| z / rms));
        }
        let geometry = Pupil::new(side, nm, model, rays)?;
        let mut operators = vec![Matrix::default(); geometry.grid().size()];
        for (t, &m) in geometry.terms.iter().zip(&transfer) {
            for (i, w) in geometry.projection.weights(t) {
                for (sum, factor) in operators[i].0.iter_mut().zip(m) {
                    *sum += w * factor;
                }
            }
        }
        // Averaging unit-norm vectors is contractive. Preserve any loss in
        // the coherent sum and report it as an angular sampling diagnostic.
        let mut power = 0.;
        for (b, m) in geometry.bins.iter().zip(&mut operators) {
            if b.weight > 0. {
                m.0 = m.0.map(|z| z / b.weight);
                power += b.weight * m.throughput();
            }
        }
        let averaging_loss = (1. - power / geometry.power()).clamp(0., 1.);
        Ok(Self {
            step: operator_step(&geometry, &operators),
            geometry,
            operators,
            rays: transfer,
            averaging_loss,
        })
    }

    pub fn geometry(&self) -> &Pupil {
        &self.geometry
    }

    /// Absolute geometric transfer per ray. Ray contributions add in
    /// Stokes space at the detector, without interference between them.
    pub(super) fn ray_matrices(&self) -> impl Iterator<Item = Matrix> + '_ {
        self.geometry.terms.iter().zip(&self.rays).map(|(term, m)| {
            let amp = term.ray.power.sqrt();
            Matrix(m.map(|z| amp * z))
        })
    }

    /// Fraction of the unpolarized ray flux lost when different normalized
    /// Jones matrices share the same direction bin.
    pub fn averaging_loss(&self) -> f64 {
        self.averaging_loss
    }

    /// Largest change in normalized Jones operator between adjacent
    /// illuminated cells, in turns of a great circle. This is the wrapped
    /// phase step for a scalar phase ramp. An unresolved whole cycle
    /// can be invisible, so check convergence at a finer sampling pitch.
    pub fn step_turns(&self) -> f64 {
        self.step
    }

    /// Conservative sampling warning for a measured pupil. At least four
    /// samples per full rotation of the Jones operator leave headroom for
    /// unobserved structure and simultaneous geometric phase changes.
    pub fn sampling_risk(&self, stats: super::Statistics, flat_path: bool) -> bool {
        self.step >= 0.25
            || self.averaging_loss > 1e-3
            || !flat_path && (stats.aliased() || self.step + stats.max_step_waves >= 0.5)
    }

    /// A direction-cosine pupil at a reference distance of 1 mm.
    pub fn grid(&self) -> Grid {
        self.geometry.grid()
    }

    /// Flux per cell. An ideal wavefront removes geometric path errors
    /// while leaving spatially varying polarization phases intact.
    pub fn matrices(&self, z_mm: f64, ideal: bool) -> impl ExactSizeIterator<Item = Matrix> + '_ {
        let wavelength = self.grid().wavelength_mm();
        self.geometry
            .bins
            .iter()
            .zip(&self.operators)
            .map(move |(bin, m)| {
                let a = if bin.weight == 0. || ideal {
                    C::from(bin.weight.sqrt())
                } else {
                    bin.weight.sqrt() * phasor(bin.mean(z_mm) / wavelength)
                };
                Matrix(m.0.map(|v| v * a))
            })
    }

    pub fn focus(&self, z_mm: f64, ideal: bool, cancel: &AtomicBool) -> Result<Amplitude, String> {
        let pupil = self.geometry.field(z_mm, ideal)?;
        let output = self.grid().focal(1.)?;
        let scale = self.geometry.power().sqrt();
        Amplitude::transform(
            pupil,
            output,
            |i, a| Matrix(self.operators[i].0.map(|v| v * (a * scale))),
            cancel,
        )
    }
}

#[cfg(test)]
mod tests;
