//! Diffraction from a sampled, directly transmitted ray family.
//!
//! A ray with transverse direction q, arriving at h with optical path L,
//! supplies the tangent plane L + q·(x−h) + k_z Δz near the detector.
//! Remove common piston and tilt, then accumulate power and unwrapped
//! path in direction-cosine bins. A Fourier transform evaluates the local
//! superposition. This assumes a single-valued angular pupil. It is not
//! suitable for a caustic with overlapping sheets or a scattering path.
use crate::{
    C,
    field::{Field, Grid, phasor},
    pupil::{Aberration, Response},
};
use nalgebra::{Matrix3, Vector2, Vector3};
pub mod camera;
mod correlation;
pub use correlation::Correlation;
pub mod image;
mod project;
pub mod vector;
use project::Cell;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Model {
    /// Ideal thin lenses in slope coordinates with a quadratic eikonal.
    Paraxial,
    /// Refracting surfaces with physical distance and direction cosines.
    Refracted,
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    /// Launch location in normalized entrance-pupil coordinates.
    pub pupil: [f64; 2],
    /// Detector-plane intersection and d(x,y)/dz.
    pub point: [f64; 2],
    pub slope: [f64; 2],
    pub path_mm: f64,
    /// Radiant power in this equal-area launch cell.
    pub power: f64,
}

#[derive(Clone, Copy, Debug)]
struct Term {
    ray: Ray,
    q: Vector2<f64>,
    /// Piston-free path (mm) and first derivative with detector shift.
    path: Vector2<f64>,
}

impl Term {
    fn new(ray: Ray, model: Model, origin: f64) -> Self {
        let slopes = Vector2::from(ray.slope);
        let (q, dz) = match model {
            Model::Paraxial => (slopes, -0.5 * slopes.norm_squared()),
            Model::Refracted => {
                let axial = 1. / (1. + slopes.norm_squared()).sqrt();
                (slopes * axial, axial - 1.)
            }
        };
        let path = Vector2::new(ray.path_mm - origin - q.dot(&Vector2::from(ray.point)), dz);
        Self { ray, q, path }
    }
    fn at(&self, z: f64) -> f64 {
        self.path.x + self.path.y * z
    }
}

/// A common weighted least-squares reference for every detector position.
/// The fitted tip/tilt also gives the lateral displacement of the PSF.
fn detrend(terms: &mut [Term]) -> Result<[Vector2<f64>; 2], String> {
    let mut gram = Matrix3::zeros();
    let mut rhs = [Vector3::zeros(); 2];
    for t in terms.iter() {
        let v = t.q.push(1.);
        let w = t.ray.power;
        gram += w * v * v.transpose();
        for (r, opd) in rhs.iter_mut().zip(t.path.iter()) {
            *r += v * (opd * w);
        }
    }
    let inverse = gram
        .try_inverse()
        .ok_or("An angular pupil needs a two-dimensional ray distribution.")?;
    let fit = rhs.map(|r| inverse * r);
    for t in terms {
        let v = t.q.push(1.);
        for (k, line) in fit.iter().enumerate() {
            t.path[k] -= line.dot(&v);
        }
    }
    Ok(fit.map(|p| Vector2::new(-p.x, -p.y)))
}

#[derive(Debug, Clone, Copy)]
pub struct Statistics {
    pub rms_um: f64,
    pub peak_to_valley_um: f64,
    /// Maximum adjacent unwrapped phase change in illuminated pupil cells.
    pub max_step_waves: f64,
    /// Within-bin path spread. A large value signals multiple ray sheets
    /// or a pupil sampled too coarsely to interpolate the phase.
    pub spread_waves: f64,
}

impl Statistics {
    pub fn aliased(self) -> bool {
        self.max_step_waves > 0.5 || self.spread_waves > 0.25
    }
}

pub struct Pupil {
    terms: Vec<Term>,
    bins: Vec<Cell>,
    reference: [Vector2<f64>; 2],
    projection: project::Projection,
    power: f64,
}

impl Pupil {
    /// The field grid is a direction-cosine plot at a reference distance
    /// of 1 mm. Its reciprocal grid has physical detector pitch λ/(N Δq).
    pub fn new(side: usize, nm: f64, model: Model, rays: Vec<Ray>) -> Result<Self, String> {
        if !side.is_power_of_two() || !(32..=1024).contains(&side) {
            return Err("Use a power-of-two pupil grid from 32 to 1024.".into());
        }
        let first = rays
            .first()
            .ok_or("No light reached this point on the detector.")?
            .path_mm;
        let mut terms = Vec::with_capacity(rays.len());
        let mut power = 0.;
        for ray in rays {
            if !ray.valid() {
                return Err("Invalid optical path, coordinates or ray power.".into());
            }
            if ray.power > 0. {
                power += ray.power;
                terms.push(Term::new(ray, model, first));
            }
        }
        if terms.len() < 12 || !power.is_finite() {
            return Err("Too few transmitted rays to reconstruct this pupil. Increase the grid or open the stop.".into());
        }
        let reference = detrend(&mut terms)?;
        let projection = project::Projection::new(side, nm, &terms)?;
        let bins = projection.bin(&terms);
        Ok(Self {
            terms,
            bins,
            reference,
            projection,
            power,
        })
    }

    pub fn grid(&self) -> Grid {
        self.projection.grid
    }
    pub fn count(&self) -> usize {
        self.terms.len()
    }
    pub fn power(&self) -> f64 {
        self.power
    }
    pub fn position(&self, z_mm: f64) -> [f64; 2] {
        (self.reference[0] + z_mm * self.reference[1]).into()
    }

    /// Detector-plane incoherent cutoff in cycles/mm along the widest axis.
    pub fn cutoff(&self) -> f64 {
        (self.grid().side() / 2 - 2) as f64 * self.grid().pitch_mm() / self.grid().wavelength_mm()
    }

    /// Detector translation minimizing power-weighted RMS wavefront error.
    ///
    /// The piston and tilt fit is linear in the detector shift. Each
    /// residual path is therefore a + b z, and the minimum of Σ w(a+b z)²
    /// is −Σ w a b / Σ w b². A single cone of directions has no measurable
    /// relative axial phase, so it cannot determine a focus.
    pub fn minimum_rms_shift_mm(&self) -> Option<f64> {
        let mut ab = 0.;
        let mut bb = 0.;
        for term in &self.terms {
            let [a, b]: [f64; 2] = term.path.into();
            let wb = term.ray.power * b;
            ab += wb * a;
            bb += wb * b;
        }
        if bb <= (64. * f64::EPSILON).powi(2) * self.power {
            return None;
        }
        let z = -ab / bb;
        z.is_finite().then_some(z)
    }

    pub fn statistics(&self, z_mm: f64) -> Statistics {
        let (mut min, mut max, mut sum) = (f64::INFINITY, f64::NEG_INFINITY, 0.);
        for t in &self.terms {
            let path = t.at(z_mm);
            min = min.min(path);
            max = max.max(path);
            sum += t.ray.power * path * path;
        }
        let (max_step_waves, spread_waves) = project::sampling(&self.bins, self.grid(), z_mm);
        Statistics {
            rms_um: 1000. * (sum / self.power).sqrt(),
            peak_to_valley_um: 1000. * (max - min),
            max_step_waves,
            spread_waves,
        }
    }

    /// Weighted Zernike fit on the entrance disk. Vignetted or missing
    /// rays are excluded. Piston and best-fit angular tilt are removed.
    pub fn aberration(&self, z_mm: f64) -> Option<Aberration> {
        Aberration::fit(
            self.terms
                .iter()
                .map(|t| (t.ray.pupil, 1000. * t.at(z_mm), t.ray.power)),
        )
    }

    pub fn opd_um(&self, z_mm: f64) -> Vec<f64> {
        self.bins
            .iter()
            .map(|b| {
                if b.weight > 0. {
                    1000. * b.mean(z_mm)
                } else {
                    f64::NAN
                }
            })
            .collect()
    }

    /// Absolute field, including vignetting, for each bin of the padded pupil.
    fn amplitudes(&self, z_mm: f64, ideal: bool) -> impl ExactSizeIterator<Item = C> + '_ {
        let wavelength = self.grid().wavelength_mm();
        self.bins.iter().map(move |b| {
            if b.weight == 0. || ideal {
                C::from(b.weight.sqrt())
            } else {
                b.weight.sqrt() * phasor(b.mean(z_mm) / wavelength)
            }
        })
    }

    pub fn field(&self, z_mm: f64, ideal: bool) -> Result<Field, String> {
        let scale = (self.grid().size() as f64 / self.power).sqrt();
        let data = self.amplitudes(z_mm, ideal).map(|v| v * scale).collect();
        Field::from_samples(self.grid(), data)
    }

    pub fn response(&self, z_mm: f64, ideal: bool) -> Result<Response, String> {
        Response::new(&self.field(z_mm, ideal)?, 1.)
    }

    /// Shifted geometric intercepts relative to the same best-tilt origin
    /// as the diffraction PSF. Each weight is a fraction of total power.
    pub fn intercepts(&self, z_mm: f64) -> impl Iterator<Item = ([f64; 2], f64)> + '_ {
        let center = Vector2::from(self.position(z_mm));
        self.terms.iter().map(move |t| {
            let p = Vector2::from(t.ray.point) + Vector2::from(t.ray.slope) * z_mm - center;
            (p.into(), t.ray.power / self.power)
        })
    }
}

impl Ray {
    fn valid(self) -> bool {
        self.power >= 0.
            && self.power.is_finite()
            && self.path_mm.is_finite()
            && self
                .slope
                .into_iter()
                .chain(self.point)
                .chain(self.pupil)
                .all(|v| v.is_finite())
    }
}

#[cfg(test)]
mod tests;
