//! Coherent and incoherent imaging through a spatially varying Jones pupil.
//!
//! For an ideal 4f system with fixed polarization eigenaxes, the four
//! Mueller point-spread convolutions reduce to two eigen-intensities and
//! one complex mutual term. Points across the object are independent.
//! The two components at ONE point retain their mutual coherence, which
//! is essential for retarders and circular polarization.
//!
//! See W. S. T. Lam, *Anisotropic Ray Trace* (2015),
//! [Fig. 1.11 and ch. 6](https://wp.optics.arizona.edu/alumni/wp-content/uploads/sites/113/2023/06/Wai-Sze-T-Lam-Dissertation.pdf).
mod coherent;
pub mod ensemble;
mod modes;
mod mueller;
mod pattern;
use super::{C, Field, Model, Relay, Response, photograph::Exposure};
use crate::field::{Grid, phasor};
pub use coherent::{JonesFrame, PolarizedOutput};
pub use modes::{Average, Launch, Modes};
use mueller::Impulse;
use pattern::Plate;
pub use pattern::{Orientation, Pattern};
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
    pub pattern: Pattern,
    /// Added optical path of the second eigenpolarization in nanometers.
    pub delay_nm: f64,
}

impl PolarMask {
    pub fn valid(self) -> bool {
        self.axis.valid() && self.pattern.valid() && self.delay_nm.abs() <= 1e6
    }

    fn partner(self, first: C, delay: C) -> C {
        delay
            * match self.action {
                Action::Both => first,
                Action::Polarizer => C::default(),
                Action::Reference => C::from(1.),
                Action::Retarder => C::from(first.norm()),
                Action::Complement => C::from((1. - first.norm_sqr()).max(0.).sqrt()),
            }
    }

    fn pair(self, mask: &Field) -> Field {
        let delay = phasor(self.delay_nm / mask.grid().nm());
        let mut b = mask.clone();
        for v in b.samples_mut() {
            *v = self.partner(*v, delay);
        }
        b
    }
}

fn validate([i, q, u, v]: Stokes) -> Result<(), String> {
    let polarized = q.hypot(u).hypot(v);
    if !(0.0..=1e30).contains(&i) || !polarized.is_finite() || polarized > i * (1. + 1e-5) {
        return Err("An emitter needs finite physical Stokes samples.".into());
    }
    Ok(())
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
            validate([i, q, u, v])?;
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

// Unitary FFT of the pupil gives N times its impulse amplitude. Take
// an inverse FFT of the source here to include 4f inversion without an
// extra image copy. The final Jacobian preserves integrated power.
pub(super) fn integrate_impulse(
    mut kernel: Field,
    mut image: Field,
    output: Grid,
    cancel: &AtomicBool,
) -> Result<Field, String> {
    let gain = (image.grid.pitch_mm() / output.pitch_mm()).powi(2) / output.side() as f64;
    kernel.fft(false);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    image.fft(true);
    for (z, h) in image.data.iter_mut().zip(kernel.data) {
        *z *= h * gain;
    }
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    image.fft(true);
    image.grid = output;
    Ok(image)
}

struct Kernels<'a> {
    a: Field,
    b: Field,
    output: Grid,
    cancel: &'a AtomicBool,
}

impl<'a> Kernels<'a> {
    fn transform(
        mut a: Field,
        mut b: Field,
        output: Grid,
        cancel: &'a AtomicBool,
    ) -> Result<Self, String> {
        for field in [&mut a, &mut b] {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            field.fft(false);
        }
        Ok(Self {
            a,
            b,
            output,
            cancel,
        })
    }

    fn integrate(
        &self,
        term: Term,
        source: Grid,
        basis: Basis,
        sample: impl Fn(usize) -> Stokes,
    ) -> Result<Vec<C>, String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let mut kernel = self.a.clone();
        for (k, &b) in kernel.data.iter_mut().zip(&self.b.data) {
            *k = term.impulse(*k, b);
        }
        let image = (0..source.size())
            .map(|i| term.object(basis.resolve(sample(i))))
            .collect();
        let image = Field::from_samples(source, image)?;
        Ok(integrate_impulse(kernel, image, self.output, self.cancel)?.data)
    }

    fn detector(&self, source: &Emitter, basis: Basis) -> Result<Vec<Stokes>, String> {
        let term = |kind| self.integrate(kind, source.grid, basis, |i| source.states[i]);
        let a = term(Term::First)?;
        let b = term(Term::Second)?;
        let cross = term(Term::Mutual)?;
        Ok(a.into_iter()
            .zip(b)
            .zip(cross)
            .map(|((a, b), z)| {
                let (a, b) = (a.re.max(0.), b.re.max(0.));
                basis.restore([a + b, a - b, z.re, z.im])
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

fn unpolarized_peak(a: &Field, b: &Field) -> f64 {
    let peak =
        |p: &Field| (p.data.iter().map(|v| v.norm()).sum::<f64>() / p.grid.side() as f64).powi(2);
    0.5 * (peak(a) + peak(b))
}

impl Relay {
    fn emitter_planes(
        &self,
        source: &Emitter,
        mask: &Field,
        element: PolarMask,
    ) -> Result<(Grid, Stokes), String> {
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
        Ok((pupil.focal(f2)?, mean))
    }

    /// A spatial selector follows both axes of the Jones pupil. In
    /// particular a reference axis bypasses the mask but not this selector.
    pub(super) fn selected_image(
        &self,
        source: &Emitter,
        mask: &Field,
        element: PolarMask,
        selector: impl Fn(usize) -> C,
        cancel: &AtomicBool,
    ) -> Result<Vec<Stokes>, String> {
        let (output, _) = self.emitter_planes(source, mask, element)?;
        if element.pattern.varies() {
            let h = Impulse::new(mask.clone(), element, output, selector, cancel)?;
            return Ok(h.integrate(source.grid, |i| source.states[i])?.states());
        }
        let mut a = mask.clone();
        let mut b = element.pair(mask);
        for (i, (za, zb)) in a.data.iter_mut().zip(&mut b.data).enumerate() {
            let h = selector(i);
            *za *= h;
            *zb *= h;
        }
        Kernels::transform(a, b, output, cancel)?.detector(source, element.axis.basis())
    }

    /// Image mutually independent Stokes emitters with a Jones pupil.
    /// An ideal, isoplanatic relay is required. The mask must
    /// be fixed for all emitters. The output has the usual 4f inversion.
    pub fn image(
        &self,
        source: &Emitter,
        mask: &Field,
        element: PolarMask,
        cancel: &AtomicBool,
    ) -> Result<Image, String> {
        let (output, mean) = self.emitter_planes(source, mask, element)?;
        if element.pattern.varies() {
            return mueller::image(source, mask, element, output, mean, cancel);
        }
        let basis = element.axis.basis();
        let [i, q, ..] = basis.resolve(mean);
        let a = mask.clone();
        let b = element.pair(mask);
        let masked = a
            .data
            .iter()
            .zip(&b.data)
            .map(|(a, b)| 0.5 * ((i + q) * a.norm_sqr() + (i - q) * b.norm_sqr()).max(0.))
            .collect();
        let ideal = unpolarized_peak(&a, &b);
        let kernel = Kernels::transform(a, b, output, cancel)?;
        Ok(Image {
            detector: kernel.detector(source, basis)?,
            masked,
            response: kernel.response(ideal),
        })
    }
}

impl Exposure<'_> {
    /// Convolve one Mueller term at a time. Crop on the common detector
    /// grid before admitting the next term so padded full-frame results
    /// and four-component source arrays never accumulate across channels.
    pub fn stokes(
        &self,
        element: PolarMask,
        sample: impl Fn(usize) -> Stokes,
    ) -> Result<Vec<[f32; 4]>, String> {
        if !element.valid() {
            return Err("Invalid polarization pupil.".into());
        }
        for i in 0..self.layout.pixels() {
            if i % 16384 == 0 && self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            validate(sample(i))?;
        }
        let (a, output) = self.fixed()?;
        if element.pattern.varies() {
            let h = Impulse::new(a, element, output, |_| C::from(1.), self.cancel)?;
            let signal = h.integrate(self.grid, |i| {
                self.layout.source(i).map_or([0.; 4], &sample)
            })?;
            return self.crop_states(output, |i| signal.at(i));
        }
        let b = element.pair(&a);
        let basis = element.axis.basis();
        let kernel = Kernels::transform(a, b, output, self.cancel)?;
        kernel.photograph(self, basis, sample)
    }
}
impl Kernels<'_> {
    fn photograph(
        &self,
        exposure: &Exposure<'_>,
        basis: Basis,
        sample: impl Fn(usize) -> Stokes,
    ) -> Result<Vec<[f32; 4]>, String> {
        let mut pixels = vec![[0f32; 4]; exposure.layout.pixels()];
        let ratio = exposure.ratio();
        for term in [Term::First, Term::Second, Term::Mutual] {
            let signal = self.integrate(term, exposure.grid, basis, |i| {
                exposure.layout.source(i).map_or([0.; 4], &sample)
            })?;
            for (i, pixel) in pixels.iter_mut().enumerate() {
                if i % 16384 == 0 && self.cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let at = exposure.layout.detector(i, exposure.upright);
                let real = self.output.interpolate(at, ratio, |k| signal[k].re);
                match term {
                    Term::First => pixel[0] = real.max(0.) as f32,
                    Term::Second => pixel[1] = real.max(0.) as f32,
                    Term::Mutual => {
                        let (a, b) = (f64::from(pixel[0]), f64::from(pixel[1]));
                        let im = self.output.interpolate(at, ratio, |k| signal[k].im);
                        *pixel = basis.restore([a + b, a - b, real, im]).map(|v| v as f32);
                    }
                }
            }
        }
        Ok(pixels)
    }
}

#[cfg(test)]
mod tests;
