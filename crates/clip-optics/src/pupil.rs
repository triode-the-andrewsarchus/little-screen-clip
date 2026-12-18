//! Complex pupil analysis. Zernike coefficients are RMS-normalized on the
//! unit disk in micrometers of optical path, independent of wavelength.
use crate::{
    C,
    field::{Field, Grid, phasor},
};
use nalgebra::{SMatrix, SVector};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

mod amplitude;
pub use amplitude::Amplitude;
mod peak;
pub use peak::Peak;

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
    /// Highest sampled intensity relative to the flat-phase peak.
    /// Use [Self::with_peak] to measure between samples.
    pub strehl: f64,
}

/// Presampling transfer of a square pixel with a centered sensitive area.
pub fn pixel_transfer(fx: f64, fy: f64, width_mm: f64) -> f64 {
    let sinc = |v: f64| if v.abs() < 1e-12 { 1. } else { v.sin() / v };
    sinc(PI * fx * width_mm) * sinc(PI * fy * width_mm)
}

/// Interpolate the *complex* OTF at the requested physical frequency.
/// Full-frame and direct pupil correlation share the sampling convention.
pub(crate) fn sample_transfer(
    grid: Grid,
    [fx, fy]: [f64; 2],
    pixel_mm: f64,
    tap: impl Fn(usize) -> C,
) -> Option<C> {
    let n = grid.side();
    let [x, y] = [fx, fy].map(|f| f * grid.span_mm() + n as f64 * 0.5);
    if ![x, y]
        .into_iter()
        .all(|t| (0.0..=n as f64 - 1.).contains(&t))
    {
        return None;
    }
    let h = crate::sampling::bilinear([n; 2], x, y)
        .map(|(i, w)| tap(i) * w)
        .sum::<C>();
    Some(h * pixel_transfer(fx, fy, pixel_mm))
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
        sample_transfer(self.psf.grid(), [fx, fy], pixel_mm, |i| self.otf[i])
    }

    /// Returns the cumulative energy inside concentric circles centered on
    /// the optical axis. The radial step equals the detector pixel pitch.
    pub fn encircled(&self) -> Vec<f64> {
        let g = self.psf.grid();
        let n = g.side();
        let mut bins = vec![0.; n.div_ceil(2) + 1];
        for (i, v) in self.psf.samples().iter().enumerate() {
            // Bin in exact sample coordinates. Multiplying by pitch in mm
            // and dividing again can place a boundary point one bin late.
            let dx = (i % n).abs_diff(n / 2);
            let dy = (i / n).abs_diff(n / 2);
            let r2 = dx * dx + dy * dy;
            let floor = r2.isqrt();
            let j = floor + usize::from(floor * floor != r2);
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

/// Area of a circular segment bounded by a chord subtending `angle`.
/// Avoid subtracting nearly equal angles for large pupils.
fn segment(radius: f64, angle: f64) -> f64 {
    let difference = if angle < 0.1 {
        let t = angle * angle;
        angle * t / 6. * (1. - t / 20. * (1. - t / 42. * (1. - t / 72.)))
    } else {
        angle - angle.sin()
    };
    0.5 * radius * radius * difference
}

/// Integrate a decreasing quarter-circle above the bottom of a rectangle.
/// The cut portion is a trapezoid plus the segment above its chord.
fn quadrant([a, b]: [f64; 2], [c, d]: [f64; 2], r: f64) -> f64 {
    let chord = |t: f64| ((r - t).max(0.) * (r + t)).sqrt();
    let left = chord(d).clamp(a, b);
    let right = chord(c).clamp(left, b);
    let full = (left - a) * (d - c);
    if right <= left {
        return full;
    }
    let (top, bottom) = (chord(left), chord(right));
    let dx = right - left;
    let angle = 2. * ((0.5 / r) * dx.hypot(top - bottom)).asin();
    full + 0.5 * dx * ((top - c) + (bottom - c)) + segment(r, angle)
}

/// Mean field transmission through a hard circular pupil over a square
/// pixel. Integration is geometric, with no subpixel sampling threshold.
/// The field and any additional lens phase are constant within that pixel.
pub fn disk(x: f64, y: f64, radius: f64, pitch: f64) -> f64 {
    let r2 = x * x + y * y;
    if radius <= 0. || pitch <= 0. || r2 >= (radius + pitch).powi(2) {
        return 0.;
    }
    if radius > pitch && r2 <= (radius - pitch).powi(2) {
        return 1.;
    }
    // Use pixel units and integrate along the axis where the circle has
    // the smaller slope. Split any piece crossing an axis by reflection.
    let axis = |center: f64| {
        let z = center / pitch;
        let first = [(z - 0.5).max(0.), z + 0.5];
        std::iter::once(first).chain((z < 0.5).then_some([0., 0.5 - z]))
    };
    let mut area = 0.;
    for u in axis(x.abs().min(y.abs())) {
        for v in axis(x.abs().max(y.abs())) {
            area += quadrant(u, v, radius / pitch);
        }
    }
    area.clamp(0., 1.)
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
