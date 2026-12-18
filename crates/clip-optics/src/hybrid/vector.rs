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
    averaging_loss: f64,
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
        for (t, m) in geometry.terms.iter().zip(transfer) {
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
            geometry,
            operators,
            averaging_loss,
        })
    }

    pub fn geometry(&self) -> &Pupil {
        &self.geometry
    }

    /// Fraction of the unpolarized ray flux lost when different normalized
    /// Jones matrices share the same direction bin.
    pub fn averaging_loss(&self) -> f64 {
        self.averaging_loss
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
