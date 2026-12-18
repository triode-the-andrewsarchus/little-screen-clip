//! Direct evaluation of a few OTF samples for design studies. With the
//! negative Fourier sign used here the OTF at shift d is proportional to
//! Σ H(x) conj(H(x+d)). Sum over independent mode and detector indices.
//! This avoids transforming four Jones grids and the intensity image for
//! every trial of a single-frequency objective.
use super::{C, Grid, Pupil, vector::VectorPupil};
use crate::{
    check_cancelled,
    field::jones::{self, Axis, Matrix, Stokes},
    pupil::sample_transfer,
};
use std::sync::atomic::AtomicBool;

/// A scalar pupil has one amplitude per cell. A Jones pupil has four
/// amplitudes, two independent input modes in two output axes.
pub struct Correlation<const N: usize> {
    focal: Grid,
    data: Vec<[C; N]>,
    power: f64,
}

impl<const N: usize> Correlation<N> {
    fn new(
        g: Grid,
        samples: impl ExactSizeIterator<Item = [C; N]>,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let n = g.side();
        // The angular projection spans at most n/2−2 steps. Its triangular
        // deposit can reach the adjacent cell at each end. All remaining
        // cells are padding, which also precludes wraparound in the OTF.
        let extent = n / 4..=3 * n / 4;
        let mut data = Vec::with_capacity((n / 2 + 1).pow(2));
        let mut power = 0.;
        for (i, h) in samples.enumerate() {
            if i % n == 0 {
                check_cancelled(cancel)?;
            }
            if extent.contains(&(i / n)) && extent.contains(&(i % n)) {
                power += h.iter().map(C::norm_sqr).sum::<f64>();
                data.push(h);
            }
        }
        if !power.is_finite() {
            return Err("Nonfinite transmitted power in the pupil.".into());
        }
        Ok(Self {
            focal: g.focal(1.)?,
            data,
            power,
        })
    }

    /// Total transmitted power after the optional analyzer.
    pub fn gain(&self) -> f64 {
        self.power
    }

    /// Complex normalized transfer, including pixel area. A dark response
    /// has no defined contrast. Return None there and outside the OTF grid.
    pub fn transfer(&self, fx: f64, fy: f64, pixel_mm: f64) -> Option<C> {
        if self.power <= 0. {
            return None;
        }
        sample_transfer(self.focal, [fx, fy], pixel_mm, |index| {
            self.overlap(index) / self.power
        })
    }

    fn overlap(&self, index: usize) -> C {
        let n = self.focal.side();
        let width = n / 2 + 1;
        let [x, y] = [index % n, index / n].map(|j| j as isize - (n / 2) as isize);
        let start = |dx: isize, dy: isize| dy.max(0) as usize * width + dx.max(0) as usize;
        let left = start(-x, -y);
        let right = start(x, y);
        let cols = width - x.unsigned_abs();
        let mut sum = C::default();
        for row in 0..width - y.unsigned_abs() {
            let offset = row * width;
            let a = &self.data[offset + left..][..cols];
            let b = &self.data[offset + right..][..cols];
            for (u, v) in a.iter().zip(b) {
                for j in 0..N {
                    sum += u[j] * v[j].conj();
                }
            }
        }
        sum
    }
}

impl Pupil {
    /// Scalar pupil autocorrelation for design targets at a few frequencies.
    pub fn correlation(&self, z_mm: f64, cancel: &AtomicBool) -> Result<Correlation<1>, String> {
        Correlation::new(
            self.grid(),
            self.amplitudes(z_mm, false).map(|z| [z]),
            cancel,
        )
    }
}

impl VectorPupil {
    /// Apply the same analyzer to both independent source modes. Columns of
    /// J times the modal matrix remain mutually incoherent at every shift.
    pub fn correlation(
        &self,
        z_mm: f64,
        input: Stokes,
        analyzer: Option<Axis>,
        cancel: &AtomicBool,
    ) -> Result<Correlation<4>, String> {
        jones::validate(input)?;
        let modes = Matrix::modes(input);
        let detector = if let Some(a) = analyzer {
            if !a.valid() {
                return Err("Use a finite physical analyzer axis and ellipticity.".into());
            }
            let [s, p] = jones::vector(a.angle_deg, a.ellipticity_deg);
            Some(Matrix([s.conj(), p.conj(), C::default(), C::default()]))
        } else {
            None
        };
        let samples = self.matrices(z_mm, false).map(|m| {
            let h = modes.then(m);
            detector.map_or(h, |d| h.then(d)).0
        });
        Correlation::new(self.grid(), samples, cancel)
    }
}
