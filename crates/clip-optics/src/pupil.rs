//! Complex pupil analysis. Zernike coefficients are RMS-normalized on the
//! unit disk in micrometers of optical path, independent of wavelength.
use crate::{
    C,
    field::{Field, Grid, phasor},
};
use nalgebra::{SMatrix, SVector};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

pub const TERMS: usize = 15;
pub const LABELS: [&str; TERMS] = [
    "Piston",
    "X tilt",
    "Y tilt",
    "Defocus",
    "Oblique astigmatism",
    "Vertical astigmatism",
    "Y coma",
    "X coma",
    "Y trefoil",
    "X trefoil",
    "Primary spherical",
    "Secondary astigmatism X",
    "Secondary astigmatism Y",
    "Quadrafoil X",
    "Quadrafoil Y",
];

/// Returns the real, unit RMS Noll modes through radial order four.
pub fn zernike(x: f64, y: f64) -> [f64; TERMS] {
    let r2 = x * x + y * y;
    let a = x * x - y * y;
    let b = 2. * x * y;
    let s6 = 6f64.sqrt();
    let s8 = 8f64.sqrt();
    let s10 = 10f64.sqrt();
    [
        1.,
        2. * x,
        2. * y,
        3f64.sqrt() * (2. * r2 - 1.),
        s6 * b,
        s6 * a,
        s8 * y * (3. * r2 - 2.),
        s8 * x * (3. * r2 - 2.),
        s8 * (y * a + x * b),
        s8 * (x * a - y * b),
        5f64.sqrt() * (6. * r2 * (r2 - 1.) + 1.),
        s10 * a * (4. * r2 - 3.),
        s10 * b * (4. * r2 - 3.),
        s10 * (a * a - b * b),
        s10 * 2. * a * b,
    ]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Aberration(pub [f64; TERMS]);

impl Aberration {
    pub fn opd_um(&self, x: f64, y: f64) -> f64 {
        self.0.iter().zip(zernike(x, y)).map(|(a, b)| a * b).sum()
    }

    pub fn valid(&self) -> bool {
        self.0.iter().all(|v| v.abs() <= 1e4)
    }

    /// Fits weighted, unwrapped OPD observations. Missing or vignetted pupil
    /// samples should be omitted. Rank-deficient pupils are rejected.
    pub fn fit(observations: impl IntoIterator<Item = ([f64; 2], f64, f64)>) -> Option<Self> {
        let mut gram = SMatrix::<f64, TERMS, TERMS>::zeros();
        let mut rhs = SVector::<f64, TERMS>::zeros();
        for ([x, y], opd, w) in observations {
            if !(w > 0. && w.is_finite() && opd.is_finite()) {
                continue;
            }
            let v = SVector::from(zernike(x, y));
            gram += w * v * v.transpose();
            rhs += v * (opd * w);
        }
        let svd = gram.svd(true, true);
        let cutoff = svd.singular_values.max() * 1e-10;
        if svd.singular_values.min() <= cutoff {
            return None;
        }
        let solution = svd.solve(&rhs, cutoff).ok()?;
        Some(Self(solution.into()))
    }
}

#[derive(Clone, Debug)]
pub struct Response {
    /// A normalized intensity point spread function on a physical detector.
    pub psf: Field,
    /// Complex optical transfer function with unit DC for a nonzero pupil.
    pub otf: Vec<C>,
    /// Throughput of an isolated unit object sample.
    pub gain: f64,
    pub strehl: f64,
}

/// Presampling transfer of a square pixel with a centered sensitive area.
pub fn pixel_transfer(fx: f64, fy: f64, width_mm: f64) -> f64 {
    let sinc = |v: f64| if v.abs() < 1e-12 { 1. } else { v.sin() / v };
    sinc(PI * fx * width_mm) * sinc(PI * fy * width_mm)
}

impl Response {
    /// Forms a point response by propagating an amplitude pupil through the
    /// final Fourier lens. The Strehl reference uses the same apodization.
    pub fn new(pupil: &Field, f_mm: f64) -> Result<Self, String> {
        let n = pupil.grid().side();
        let output = pupil.grid().focal(f_mm)?;
        let mut h = pupil.clone();
        let ideal_peak = (pupil.samples().iter().map(|v| v.norm()).sum::<f64>() / n as f64).powi(2);
        h.fft(f_mm < 0.);
        h.grid = output;
        for z in &mut h.data {
            *z = C::from(z.norm_sqr());
        }
        Ok(Self::from_intensity(h, ideal_peak))
    }

    /// Unnormalized intensity from a unitary pupil transform. The sum is
    /// the pupil throughput times the number of samples on the grid.
    pub(crate) fn from_intensity(mut h: Field, ideal_peak: f64) -> Self {
        let n = h.grid.side();
        let peak = h.data.iter().map(|z| z.re).fold(0., f64::max);
        let power: f64 = h.data.iter().map(|z| z.re).sum();
        let norm = power.max(f64::MIN_POSITIVE);
        for z in &mut h.data {
            *z /= norm;
        }
        let mut otf = h.clone();
        otf.fft(false);
        for v in &mut otf.data {
            *v *= n as f64;
        }
        Self {
            psf: h,
            otf: otf.data,
            gain: power / (n * n) as f64,
            strehl: peak / ideal_peak.max(f64::MIN_POSITIVE),
        }
    }

    /// Evaluates the discrete complex OTF in cycles/mm, including a square
    /// photosite aperture. Frequencies beyond the calculation grid are absent.
    pub fn transfer(&self, fx: f64, fy: f64, pixel_mm: f64) -> Option<C> {
        let g = self.psf.grid();
        let n = g.side();
        let [x, y] = [fx, fy].map(|f| f * g.span_mm() + n as f64 * 0.5);
        if ![x, y]
            .into_iter()
            .all(|t| (0.0..=n as f64 - 1.).contains(&t))
        {
            return None;
        }
        let row = |k: usize| {
            let y = k.min(n - 1) * n;
            self.otf[y + x.floor() as usize] * (1. - x.fract())
                + self.otf[y + x.ceil() as usize] * x.fract()
        };
        let h = row(y.floor() as usize) * (1. - y.fract()) + row(y.ceil() as usize) * y.fract();
        Some(h * pixel_transfer(fx, fy, pixel_mm))
    }

    /// Returns the cumulative energy inside concentric circles centered on
    /// the optical axis. The radial step equals the detector pixel pitch.
    pub fn encircled(&self) -> Vec<f64> {
        let g = self.psf.grid();
        let mut bins = vec![0.; g.side().div_ceil(2) + 1];
        for (i, v) in self.psf.samples().iter().enumerate() {
            let [x, y] = g.xy(i);
            let j = (x.hypot(y) / g.pitch_mm()).ceil() as usize;
            if let Some(bin) = bins.get_mut(j) {
                *bin += v.re;
            }
        }
        let mut sum = 0.;
        for v in &mut bins {
            sum += *v;
            *v = sum;
        }
        bins
    }
}

/// Subcell amplitude coverage of a circular aperture. Samples away from the
/// edge are exact and only boundary pixels require numerical quadrature.
pub fn disk(x: f64, y: f64, radius: f64, pitch: f64) -> f64 {
    let r2 = x * x + y * y;
    if r2 >= (radius + pitch).powi(2) {
        return 0.;
    }
    if radius > pitch && r2 <= (radius - pitch).powi(2) {
        return 1.;
    }
    let mut count = 0;
    for iy in 0..8 {
        for ix in 0..8 {
            let dx = x + (ix as f64 - 3.5) * pitch / 8.;
            let dy = y + (iy as f64 - 3.5) * pitch / 8.;
            count += usize::from(dx * dx + dy * dy <= radius * radius);
        }
    }
    count as f64 / 64.
}

pub fn circular(grid: Grid, radius_mm: f64, aberration: Aberration) -> Field {
    Field::generate(grid, |x, y| {
        let a = disk(x, y, radius_mm, grid.pitch_mm());
        if a == 0. {
            return C::default();
        }
        let opd = aberration.opd_um(x / radius_mm, y / radius_mm);
        phasor(opd * 1000. / grid.nm()) * a
    })
}

#[cfg(test)]
mod tests;
