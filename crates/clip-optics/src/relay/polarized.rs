//! Incoherent imaging through a spatially varying Jones pupil.
//!
//! For an ideal 4f system with fixed polarization eigenaxes, the four
//! Mueller point-spread convolutions reduce to two eigen-intensities and
//! one complex mutual term. Points across the object are independent.
//! The two components at ONE point retain their mutual coherence, which
//! is essential for retarders and circular polarization.
//!
//! See W. S. T. Lam, *Anisotropic Ray Trace* (2015),
//! [Fig. 1.11 and ch. 6](https://wp.optics.arizona.edu/alumni/wp-content/uploads/sites/113/2023/06/Wai-Sze-T-Lam-Dissertation.pdf).
use super::{C, Field, Model, Relay, Response, phasor};
use crate::field::Grid;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

pub type Stokes = [f64; 4];

/// Orientation and ellipticity of the first eigenpolarization, in the
/// same S/P convention as [`crate::field::jones::vector`].
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Axis {
    pub angle_deg: f64,
    pub ellipticity_deg: f64,
}

impl Axis {
    pub fn valid(self) -> bool {
        self.angle_deg.abs() <= 180. && self.ellipticity_deg.abs() <= 45.
    }

    pub fn basis(self) -> Basis {
        let (sa, ca) = (2. * self.angle_deg).to_radians().sin_cos();
        let (se, ce) = (2. * self.ellipticity_deg).to_radians().sin_cos();
        Basis { sa, ca, se, ce }
    }
}

#[derive(Clone, Copy)]
pub struct Basis {
    sa: f64,
    ca: f64,
    se: f64,
    ce: f64,
}

impl Basis {
    pub fn resolve(self, [i, q, u, v]: Stokes) -> Stokes {
        let a = self.ca * q + self.sa * u;
        [
            i,
            self.ce * a + self.se * v,
            self.ca * u - self.sa * q,
            self.ce * v - self.se * a,
        ]
    }

    pub fn restore(self, [i, q, u, v]: Stokes) -> Stokes {
        let a = self.ce * q - self.se * v;
        [
            i,
            self.ca * a - self.sa * u,
            self.sa * a + self.ca * u,
            self.se * q + self.ce * v,
        ]
    }

    /// Irradiance transmitted by an ideal elliptical analyzer.
    pub fn analyze(self, light: Stokes) -> f64 {
        let [i, q, ..] = self.resolve(light);
        (0.5 * (i + q)).max(0.)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Both axes receive the painted complex mask.
    #[default]
    Both,
    /// Only the first eigenpolarization passes.
    Polarizer,
    /// Leave the orthogonal axis clear as a coherent reference for each point.
    Reference,
    /// Apply the mask amplitude to both. Its phase acts only on the first axis.
    Retarder,
    /// The second axis sees the complementary intensity passband.
    /// Each eigenpolarization is attenuated independently.
    Complement,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PolarMask {
    pub action: Action,
    pub axis: Axis,
    /// Added optical path of the second eigenpolarization in nanometers.
    pub delay_nm: f64,
}

impl PolarMask {
    pub fn valid(self) -> bool {
        self.axis.valid() && self.delay_nm.abs() <= 1e6
    }

    fn pair(self, mask: &Field) -> Field {
        let slow = phasor(self.delay_nm / mask.grid().nm());
        let mut b = mask.clone();
        for v in b.samples_mut() {
            *v = slow
                * match self.action {
                    Action::Both => *v,
                    Action::Polarizer => C::default(),
                    Action::Reference => C::from(1.),
                    Action::Retarder => C::from(v.norm()),
                    Action::Complement => C::from((1. - v.norm_sqr()).max(0.).sqrt()),
                };
        }
        b
    }
}

pub struct Emitter {
    grid: Grid,
    states: Vec<Stokes>,
    mean: Stokes,
}

impl Emitter {
    pub fn new(grid: Grid, states: Vec<Stokes>) -> Result<Self, String> {
        if states.len() != grid.size() {
            return Err("Emitter dimensions do not match the object grid.".into());
        }
        let mut mean = [0.; 4];
        for &[i, q, u, v] in &states {
            let polarized = q.hypot(u).hypot(v);
            if !(0.0..=1e30).contains(&i) || !polarized.is_finite() || polarized > i * (1. + 1e-5) {
                return Err("An emitter needs finite physical Stokes samples.".into());
            }
            for (sum, value) in mean.iter_mut().zip([i, q, u, v]) {
                *sum += value;
            }
        }
        Ok(Self {
            grid,
            states,
            mean: mean.map(|v| v / grid.size() as f64),
        })
    }
    pub fn grid(&self) -> Grid {
        self.grid
    }
    pub fn states(&self) -> &[Stokes] {
        &self.states
    }

    /// No cross terms survive between distinct pixels. Each sample in the
    /// ideal Fourier plane therefore has the same mean Stokes vector.
    pub fn spectrum(&self, f_mm: f64) -> Result<(Grid, Stokes), String> {
        let g = self.grid.focal(f_mm)?;
        let scale = (self.grid.pitch_mm() / g.pitch_mm()).powi(2);
        Ok((g, self.mean.map(|v| v * scale)))
    }
}

pub struct Image {
    pub detector: Vec<Stokes>,
    /// Fourier-plane irradiance immediately after the anisotropic mask.
    pub masked: Vec<f64>,
    /// Normalized unpolarized point response and throughput before analysis.
    pub response: Response,
}

// With ARM eigenvalues a and b, the diagonal entries of the coherency
// matrix see |a|² and |b|², and the lower off-diagonal sees b conj(a).
#[derive(Clone, Copy)]
enum Term {
    First,
    Second,
    Mutual,
}

impl Term {
    fn object(self, [i, q, u, v]: Stokes) -> C {
        match self {
            Self::First => C::from(0.5 * (i + q)),
            Self::Second => C::from(0.5 * (i - q)),
            Self::Mutual => C::new(u, v),
        }
    }

    fn impulse(self, a: C, b: C) -> C {
        match self {
            Self::First => C::from(a.norm_sqr()),
            Self::Second => C::from(b.norm_sqr()),
            Self::Mutual => b * a.conj(),
        }
    }
}

struct Kernels<'a> {
    source: &'a Emitter,
    basis: Basis,
    a: Field,
    b: Field,
    output: Grid,
    cancel: &'a AtomicBool,
}

impl Kernels<'_> {
    fn integrate(&self, term: Term) -> Result<Vec<C>, String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let grid = self.source.grid;
        // Unitary transform of the pupil gives N times the amplitude
        // impulse. Circular convolution with a unitary FFT needs a factor
        // N. The final Jacobian accounts for unequal focal lengths.
        let gain = (grid.pitch_mm() / self.output.pitch_mm()).powi(2) / grid.side() as f64;
        let mut kernel = self.a.clone();
        for (k, &b) in kernel.data.iter_mut().zip(&self.b.data) {
            *k = term.impulse(*k, b) * gain;
        }
        kernel.fft(false);
        let image = (0..grid.size())
            .map(|i| {
                let source = self.source.states[grid.opposite(i)];
                term.object(self.basis.resolve(source))
            })
            .collect();
        let mut image = Field::from_samples(self.output, image)?;
        image.filter(&kernel.data);
        Ok(image.data)
    }

    fn detector(&self) -> Result<Vec<Stokes>, String> {
        let a = self.integrate(Term::First)?;
        let b = self.integrate(Term::Second)?;
        let cross = self.integrate(Term::Mutual)?;
        Ok(a.into_iter()
            .zip(b)
            .zip(cross)
            .map(|((a, b), z)| {
                let (a, b) = (a.re.max(0.), b.re.max(0.));
                self.basis.restore([a + b, a - b, z.re, z.im])
            })
            .collect())
    }

    fn response(mut self, ideal_peak: f64) -> Response {
        self.a.grid = self.output;
        for (a, b) in self.a.data.iter_mut().zip(self.b.data) {
            *a = C::from(0.5 * (a.norm_sqr() + b.norm_sqr()));
        }
        Response::from_intensity(self.a, ideal_peak)
    }
}

impl Relay {
    /// Image mutually independent Stokes emitters with a common pupil
    /// eigenbasis. An ideal, isoplanatic relay is required. The mask must
    /// be fixed for all emitters. The output has the usual 4f inversion.
    pub fn image(
        &self,
        source: &Emitter,
        mask: &Field,
        element: PolarMask,
        cancel: &AtomicBool,
    ) -> Result<Image, String> {
        if !element.valid() || !self.lenses.iter().all(|l| l.valid()) {
            return Err("Invalid polarization or focal parameters.".into());
        }
        if self.model != Model::Ideal {
            return Err(
                "A convolution of independent emitters needs an ideal shift-invariant 4f relay."
                    .into(),
            );
        }
        let [f1, f2] = self.lenses.map(|l| l.focal(source.grid.nm()));
        let (pupil, mean) = source.spectrum(f1)?;
        if mask.grid() != pupil {
            return Err("The polarizing mask must coincide with the Fourier plane.".into());
        }
        let basis = element.axis.basis();
        let [i, q, ..] = basis.resolve(mean);
        let mut a = mask.clone();
        let mut b = element.pair(mask);
        let masked = a
            .data
            .iter()
            .zip(&b.data)
            .map(|(a, b)| 0.5 * ((i + q) * a.norm_sqr() + (i - q) * b.norm_sqr()).max(0.))
            .collect();
        let peak = |p: &Field| {
            (p.data.iter().map(|v| v.norm()).sum::<f64>() / pupil.side() as f64).powi(2)
        };
        let ideal = 0.5 * (peak(&a) + peak(&b));
        a.fft(false);
        b.fft(false);
        let kernel = Kernels {
            source,
            basis,
            a,
            b,
            output: pupil.focal(f2)?,
            cancel,
        };
        Ok(Image {
            detector: kernel.detector()?,
            masked,
            response: kernel.response(ideal),
        })
    }
}

#[cfg(test)]
mod tests;
