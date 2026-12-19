//! Space-variant, incoherent imaging of a planar radiance distribution.
//!
//! Like the [OpticStudio PSF grid](https://ansyshelp.ansys.com/public/views/secured/zemax/v26103/en/opticstudio_user_guide/OpticStudio_Help/topics/Image_Simulation.html),
//! this uses interpolated object-field responses. The measured position,
//! throughput and centered blur are separate. Assign each source element
//! to its four neighboring pupils **before** convolution. Interpolating
//! blurred outputs at the detector instead would change point flux.
//!
//! All coordinates here use the same transverse axes as [Pupil]. A
//! rear-view display can mirror the collected samples horizontally.
mod convolution;
mod polarization;
mod projection;
mod raster;
use super::{Grid, Pupil, Response};
use crate::check_cancelled as check;
use convolution::{Kernel, Target};
use nalgebra::Vector2;
use projection::Mesh;
use std::sync::atomic::AtomicBool;

type V = Vector2<f64>;
const MAX_AREA: usize = 16 * 1024 * 1024;
const MAX_RADIUS: usize = 256;

/// Centered detector-space response. A sampled wave PSF uses a regular
/// grid. Geometric rays and calibrated point responses may be irregular.
enum Blur {
    Regular(Grid, Vec<f32>),
    Points(Vec<[f64; 3]>),
}

/// A direct image of one object point, before detector sampling.
pub struct Spot {
    center_mm: [f64; 2],
    power: f64,
    blur: Blur,
    transfer: Option<polarization::Operators>,
}

impl Spot {
    /// Store a compact unit-sum PSF after removing the best-fit tilt.
    /// Both variants use the same actual vignetting and distortion.
    pub fn diffraction(p: &Pupil, z_mm: f64, ideal: bool) -> Result<Self, String> {
        Self::with_response(p, z_mm, ideal).map(|(spot, _)| spot)
    }

    /// Retain the complex transfer function for diagnostics on the exact
    /// same pupil, without a second propagation or an f32 round trip.
    pub fn with_response(p: &Pupil, z_mm: f64, ideal: bool) -> Result<(Self, Response), String> {
        let response = p.response(z_mm, ideal)?;
        let spot = Self::regular(p.position(z_mm), p.power(), &response);
        Ok((spot, response))
    }
    fn regular(center_mm: [f64; 2], power: f64, response: &Response) -> Self {
        let psf = &response.psf;
        let values = psf.samples().iter().map(|z| z.re as f32).collect();
        Self {
            center_mm,
            power,
            blur: Blur::Regular(psf.grid(), values),
            transfer: None,
        }
    }

    pub fn geometric(p: &Pupil, z_mm: f64) -> Self {
        let rays = p.intercepts(z_mm).map(|([x, y], w)| [x, y, w]).collect();
        Self {
            center_mm: p.position(z_mm),
            power: p.power(),
            blur: Blur::Points(rays),
            transfer: None,
        }
    }

    /// Samples are [Δx in mm, Δy in mm, relative power] measured from
    /// the supplied center. The weights are normalized as a group.
    pub fn sampled(
        center_mm: [f64; 2],
        power: f64,
        mut samples: Vec<[f64; 3]>,
    ) -> Result<Self, String> {
        let sum: f64 = samples.iter().map(|r| r[2]).sum();
        if samples
            .iter()
            .any(|[x, y, w]| !x.is_finite() || !y.is_finite() || *w < 0.)
            || !sum.is_finite()
            || sum <= 0.
        {
            return Err(
                "A PSF needs finite offsets and nonnegative samples with positive total power."
                    .into(),
            );
        }
        for sample in &mut samples {
            sample[2] /= sum;
        }
        let spot = Self {
            center_mm,
            power,
            blur: Blur::Points(samples),
            transfer: None,
        };
        spot.validate()?;
        Ok(spot)
    }

    fn validate(&self) -> Result<(), String> {
        if !self.center_mm.iter().all(|x| x.abs() <= 1e9) || !(0.0..=1e12).contains(&self.power) {
            return Err(
                "Check the projected position and radiant power of every field point.".into(),
            );
        }
        Ok(())
    }
    pub fn position(&self) -> [f64; 2] {
        self.center_mm
    }
    pub fn power(&self) -> f64 {
        self.power
    }

    /// The amount in the outermost 1/16th of a wave PSF is a warning
    /// indicator for a finite periodic diffraction window.
    pub fn edge_fraction(&self) -> f64 {
        let Blur::Regular(g, samples) = &self.blur else {
            return 0.;
        };
        let n = g.side();
        let inner = n / 16..n - n / 16;
        samples
            .iter()
            .enumerate()
            .filter(|(i, _)| !inner.contains(&(i % n)) || !inner.contains(&(i / n)))
            .map(|(_, w)| f64::from(*w))
            .sum()
    }

    /// Quick, centered preview in detector coordinates at a common
    /// physical scale. A missing halo stays dark. Display interpolation
    /// at fine pitches is linear. Use [Atlas::expose] for radiometry.
    pub fn thumbnail(&self, side: usize, pitch_mm: f64) -> Result<Vec<f64>, String> {
        if !(1..=513).contains(&side)
            || side.is_multiple_of(2)
            || !(1e-10..=1e6).contains(&pitch_mm)
        {
            return Err("Use an odd preview side up to 513 pixels and a positive pitch.".into());
        }
        if let Blur::Regular(g, data) = &self.blur
            && pitch_mm < g.pitch_mm()
        {
            let size = [g.side(); 2];
            let step = pitch_mm / g.pitch_mm();
            let sample = |i: usize| {
                let [x, y] = [i % side, i / side]
                    .map(|j| (j as f64 - (side / 2) as f64) * step + (g.side() / 2) as f64);
                crate::sampling::bilinear(size, x, y)
                    .map(|(k, w)| f64::from(data[k]) * w)
                    .sum::<f64>()
                    * step
                    * step
            };
            return Ok((0..side * side).map(sample).collect());
        }
        Ok(self.deposit(side, pitch_mm).0)
    }

    /// Triangle weights preserve both mass and first moment. Count power
    /// outside the window too, so a cropped kernel keeps its loss.
    fn deposit(&self, side: usize, pitch: f64) -> (Vec<f64>, f64) {
        let mut bins = vec![0.; side * side];
        let mut total = 0.;
        self.visit(|_, q, w| {
            total += w;
            let [x, y] = q.map(|v| v / pitch + (side / 2) as f64);
            for (i, a) in crate::sampling::bilinear([side; 2], x, y) {
                bins[i] += a * w;
            }
        });
        (bins, total)
    }

    fn visit(&self, mut add: impl FnMut(usize, [f64; 2], f64)) {
        match &self.blur {
            Blur::Regular(g, samples) => {
                for (i, &w) in samples.iter().enumerate() {
                    add(i, g.xy(i), f64::from(w));
                }
            }
            Blur::Points(v) => {
                for (i, &[x, y, w]) in v.iter().enumerate() {
                    add(i, [x, y], w);
                }
            }
        }
    }
}

/// Equal-area source pixels, constant within each pixel, in linear units.
#[derive(Clone, Copy)]
pub struct Source<'a, T = f32> {
    pub size: [usize; 2],
    pub span_mm: [f64; 2],
    pub irradiance: &'a [T],
}
impl<T> Source<'_, T> {
    fn area(&self) -> f64 {
        self.span_mm[0] * self.span_mm[1] / self.irradiance.len() as f64
    }
    fn check_shape(&self) -> Result<(), String> {
        let [w, h] = self.size;
        if w.max(h) > 32768
            || w.checked_mul(h) != Some(self.irradiance.len())
            || self.irradiance.is_empty()
            || self.irradiance.len() > 64 * 1024 * 1024
            || !self.span_mm.iter().all(|v| (1e-8..=1e6).contains(v))
        {
            return Err(
                "Supply a nonempty source up to 32768 per axis and 64 megapixels with positive physical dimensions."
                    .into(),
            );
        }
        Ok(())
    }
}

impl<'a> Source<'a> {
    fn mono(self) -> Result<Source<'a, [f32; 1]>, String> {
        self.check_shape()?;
        if self.irradiance.iter().any(|v| !(0.0..=1e18).contains(v)) {
            return Err("Source irradiance must be finite and nonnegative.".into());
        }
        Ok(Source {
            size: self.size,
            span_mm: self.span_mm,
            irradiance: self.irradiance.as_chunks::<1>().0,
        })
    }
}

/// The physical plate samples square pixels centered around `center_mm`.
/// `fill` is sensitive area divided by pixel area. Intensities include its
/// loss. A subgrid refines both the geometric warp and pixel integration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detector {
    pub size: [usize; 2],
    pub center_mm: [f64; 2],
    pub pitch_mm: f64,
    pub fill: f64,
    pub subsamples: usize,
}

impl Detector {
    fn checked_size(self) -> Result<[usize; 2], String> {
        let [w, h] = self.size;
        let n = self.subsamples;
        if !(1e-8..=1e6).contains(&self.pitch_mm)
            || !(0.0..=1.).contains(&self.fill)
            || !self.center_mm.iter().all(|x| x.abs() <= 1e9)
            || !(1..=8).contains(&n)
        {
            return Err("Check detector pitch, center, fill and subdivisions.".into());
        }
        if self.size.contains(&0) || w.max(h) > 32768 || w * h > MAX_AREA / (n * n) {
            return Err("Use a smaller sensor or fewer subdivisions. The integration grid is limited to 16 megapixels.".into());
        }
        Ok([w * n, h * n])
    }

    pub fn subpitch_mm(self) -> f64 {
        self.pitch_mm / self.subsamples as f64
    }

    fn integrate(
        self,
        image: &[f64],
        signed: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<f32>, String> {
        let n = self.subsamples;
        let [w, h] = self.size;
        let margin = (1. - self.fill.sqrt()) * 0.5 * n as f64;
        let edge = |j: usize| (j as f64 - margin).clamp(0., n as f64 - 2. * margin) / n as f64;
        let overlap: Vec<_> = (0..n).map(|i| edge(i + 1) - edge(i)).collect();
        let mut out = vec![0.; w * h];
        for (y, row) in out.chunks_exact_mut(w).enumerate() {
            check(cancel)?;
            for (j, &dy) in overlap.iter().enumerate() {
                let start = (y * n + j) * w * n;
                for (dst, src) in row.iter_mut().zip(image[start..].chunks_exact(n)) {
                    let value: f64 = src.iter().zip(&overlap).map(|(a, b)| a * b).sum();
                    *dst += (dy * if signed { value } else { value.max(0.) }) as f32;
                }
            }
        }
        if !out.iter().all(|v| v.is_finite()) {
            return Err("Exposure exceeds the finite detector range.".into());
        }
        Ok(out)
    }
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Flux {
    /// Integral over the source, in input units times mm².
    pub incident: f64,
    /// After throughput, including light that will miss the sensor.
    pub transmitted: f64,
    /// Loss from the bounded convolution support, without renormalization.
    pub truncated: f64,
    /// Residual of finite-period integration and roundoff before cropping.
    /// Positive when the sampled PSF contains more flux than its integral.
    pub integration_error: f64,
    /// Integrated excess polarized power projected onto the physical
    /// Stokes ball after sampling. Normally negligible.
    pub polarization_adjustment: f64,
    /// Physical light inside the plate before applying the fill factor.
    pub landed: f64,
    pub collected: f64,
}

pub struct Exposure<T = f32> {
    pub samples: Vec<T>,
    pub flux: Flux,
}

/// A regular rectangular field mesh spanning the edges of the source.
/// Blocked nodes carry zero power. Only their projected coordinates are
/// continued using the affine trend of the visible field.
pub struct Atlas {
    side: usize,
    spots: Vec<Option<Spot>>,
    mapping: Mesh,
}

impl Atlas {
    pub fn new(side: usize, spots: Vec<Option<Spot>>) -> Result<Self, String> {
        if !(2..=33).contains(&side) || spots.len() != side * side {
            return Err("Use a square array of 2 to 33 field points per axis.".into());
        }
        for spot in spots.iter().flatten() {
            spot.validate()?;
        }
        let mapping = Mesh::new(side, &spots)?;
        Ok(Self {
            side,
            spots,
            mapping,
        })
    }
    pub fn side(&self) -> usize {
        self.side
    }
    pub fn spots(&self) -> &[Option<Spot>] {
        &self.spots
    }

    /// Project a point specified in normalized object coordinates [0,1]².
    pub fn position(&self, uv: [f64; 2]) -> Option<[f64; 2]> {
        self.mapping.position(uv)
    }

    /// Invert the interpolated distortion to locate a detector probe
    /// on the object. This follows the central image of the source point.
    /// A blurred pixel may also collect light from other positions.
    pub fn object_at(&self, position_mm: [f64; 2]) -> Option<[f64; 2]> {
        self.mapping.object_at(position_mm)
    }

    /// Linear convolution with cropped overlap-add. Scene content outside
    /// the sensor is retained out to the actual support of each blur.
    pub fn expose(
        &self,
        source: Source<'_>,
        detector: Detector,
        cancel: &AtomicBool,
    ) -> Result<Exposure, String> {
        check(cancel)?;
        let mono = source.mono()?;
        let [w, h] = detector.checked_size()?;
        let pitch = detector.subpitch_mm();
        let mut screen = vec![0.; w * h];
        let mut flux = Flux {
            incident: source.irradiance.iter().map(|&v| f64::from(v)).sum::<f64>() * source.area(),
            ..Default::default()
        };
        let mesh = self.mapping.on_sensor(detector, [w, h]);
        for (i, spot) in self.spots.iter().enumerate() {
            check(cancel)?;
            let Some(spot) = spot else {
                continue;
            };
            if spot.power == 0. {
                continue;
            }
            let blur = Kernel::new(spot, pitch)?;
            let patch = mesh.project(i, mono, [w, h], blur.radius, cancel)?;
            let passed = patch.total[0] * spot.power * source.area();
            flux.transmitted += passed;
            flux.truncated += passed * (1. - blur.mass.re).max(0.);
            let gain = spot.power * source.area() / pitch.powi(2);
            let target = Target {
                real: &mut screen,
                imag: None,
                width: w,
                gain,
            };
            blur.convolve(patch.plane(0), target, cancel)?;
        }
        flux.landed = screen.iter().sum::<f64>() * pitch.powi(2);
        let samples = detector.integrate(&screen, false, cancel)?;
        flux.collected =
            samples.iter().map(|&v| f64::from(v)).sum::<f64>() * detector.pitch_mm.powi(2);
        Ok(Exposure { samples, flux })
    }
}

#[cfg(test)]
mod tests;
