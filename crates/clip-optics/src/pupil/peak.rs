//! Localize a spot between FFT samples without zero-padding a second field.
//! Complex pupil moments give both derivatives of the continuous intensity.
use super::{C, Field, Response, phasor};
use nalgebra::{Matrix2, Vector2};
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy)]
pub struct Peak {
    /// Spot displacement from the reference axis in the principal FFT period.
    pub offset_mm: [f64; 2],
    /// Local peak intensity divided by the on-axis, flat-phase peak.
    pub strehl: f64,
}

struct Spot {
    position: Vector2<f64>,
    power: f64,
    gradient: Vector2<f64>,
    curvature: Matrix2<f64>,
}

impl Spot {
    /// Position is in signed FFT bins. The gradient and negative Hessian
    /// share a factor of 1/2, which cancels in the Newton step.
    fn evaluate(pupil: &Field, position: Vector2<f64>) -> Self {
        let n = pupil.grid().side();
        let axis = (0..n).map(|i| i as f64 / n as f64 - 0.5);
        let kernel: Vec<_> = axis
            .clone()
            .map(|u| (TAU * u, phasor(-u * position.x)))
            .collect();
        let [mut a, mut x, mut y, mut xx, mut xy, mut yy] = [C::default(); 6];
        for (v, row) in axis.zip(pupil.samples().chunks_exact(n)) {
            let mut sums = [C::default(); 3];
            for (&value, &(kx, weight)) in row.iter().zip(&kernel) {
                let term = value * weight;
                sums[0] += term;
                sums[1] += term * kx;
                sums[2] += term * (kx * kx);
            }
            let ky = TAU * v;
            let phase = phasor(-v * position.y);
            let [r, rx, rxx] = sums.map(|s| s * phase);
            a += r;
            x += rx;
            y += r * ky;
            xx += rxx;
            xy += rx * ky;
            yy += r * (ky * ky);
        }
        let diagonal = |d: C, dd: C| (a.conj() * dd).re - d.norm_sqr();
        let cross = (a.conj() * xy - x.conj() * y).re;
        Self {
            position,
            power: a.norm_sqr(),
            gradient: Vector2::new((a.conj() * x).im, (a.conj() * y).im),
            curvature: Matrix2::new(diagonal(x, xx), cross, cross, diagonal(y, yy)),
        }
    }

    fn refine(mut self, pupil: &Field) -> Self {
        // A half-pixel shift of a broad pupil can start beyond the
        // inflection point. Use ascent until the peak is locally concave.
        let mut radius: f64 = 0.5;
        for _ in 0..16 {
            if self.gradient.norm() <= 1e-13 * self.power {
                break;
            }
            let direction = self.curvature.cholesky().map_or_else(
                || self.gradient.normalize() * radius,
                |m| m.solve(&self.gradient),
            );
            let step = direction * (radius / direction.norm()).min(1.);
            let candidate = Self::evaluate(pupil, self.position + step);
            if candidate.power >= self.power {
                self = candidate;
                radius = 0.5;
            } else {
                radius = step.norm() * 0.5;
            }
        }
        self
    }
}

impl Response {
    /// As [Self::new], with an additional local search near the brightest
    /// sampled pixel. Refinement evaluates the discrete pupil Fourier sum.
    /// It cannot recover missing pupil detail or guarantee that a brighter
    /// unresolved peak elsewhere was not missed. A dark pupil has no peak.
    pub fn with_peak(pupil: &Field, f_mm: f64) -> Result<(Self, Peak), String> {
        let response = Self::new(pupil, f_mm)?;
        let ideal = pupil
            .samples()
            .iter()
            .map(|v| v.norm())
            .sum::<f64>()
            .powi(2);
        if ideal == 0. || !ideal.is_finite() {
            return Err("Peak localization requires a finite, illuminated pupil.".into());
        }
        let grid = response.psf.grid();
        let index = response
            .psf
            .samples()
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.re.total_cmp(&b.re))
            .map(|(i, _)| i)
            .unwrap_or_default();
        let pitch = grid.pitch_mm() * f_mm.signum();
        let initial = Vector2::from(grid.xy(index)) / pitch;
        let spot = Spot::evaluate(pupil, initial).refine(pupil);
        let n = grid.side() as f64;
        let offset = spot
            .position
            .map(|x| ((x * pitch.signum() + 0.5 * n).rem_euclid(n) - 0.5 * n) * pitch.abs());
        let peak = Peak {
            offset_mm: offset.into(),
            strehl: (spot.power / ideal).min(1.),
        };
        Ok((response, peak))
    }
}
