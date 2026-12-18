//! Jones amplitude response of an isoplanatic pupil. Transform the four
//! complex entries before evaluating polarization or intensity. See
//! [McGuire and Chipman](https://doi.org/10.1364/JOSAA.7.001614).
use super::{C, Field, Grid, Response};
use crate::{check_cancelled, field::jones::Matrix};
use std::sync::atomic::AtomicBool;

pub struct Amplitude {
    entries: [Field; 4],
    ideal_peak: f64,
}

impl Amplitude {
    /// Reuse the scalar pupil allocation for one complex element. The other
    /// three channels share the same physical scale and Fourier convention.
    pub(crate) fn transform(
        mut a: Field,
        output: Grid,
        matrix: impl Fn(usize, C) -> Matrix,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        check_cancelled(cancel)?;
        let g = a.grid();
        let [mut b, mut c, mut d] = std::array::from_fn(|_| Field {
            grid: g,
            data: vec![C::default(); g.size()],
        });
        let mut ideal = 0.;
        for i in 0..g.size() {
            if i % 16384 == 0 {
                check_cancelled(cancel)?;
            }
            let entry = matrix(i, a.data[i]);
            // Flat phase and aligned polarizations, preserving the total
            // unpolarized throughput at each pupil cell.
            ideal += entry.throughput().sqrt();
            [a.data[i], b.data[i], c.data[i], d.data[i]] = entry.0;
        }
        let mut entries = [a, b, c, d];
        for f in &mut entries {
            check_cancelled(cancel)?;
            f.fft(false);
            f.grid = output;
        }
        Ok(Self {
            entries,
            ideal_peak: (ideal / g.side() as f64).powi(2),
        })
    }

    pub fn grid(&self) -> Grid {
        self.entries[0].grid()
    }

    pub(crate) fn raw(&self, index: usize) -> Matrix {
        Matrix(self.entries.each_ref().map(|e| e.data[index]))
    }

    /// A unit point source deposits one Stokes vector per detector cell.
    /// Their sum gives the transmitted power, before sensor integration.
    pub fn matrices(&self) -> impl ExactSizeIterator<Item = Matrix> + '_ {
        let scale = 1. / self.grid().side() as f64;
        (0..self.grid().size()).map(move |i| Matrix(self.raw(i).0.map(|e| e * scale)))
    }

    /// Unit unpolarized input and no analyzer. The PSF sums to one when
    /// there is light. Throughput is reported separately in `gain`.
    pub fn response(self) -> Response {
        let [mut h, b, c, d] = self.entries;
        for (i, z) in h.data.iter_mut().enumerate() {
            *z = C::from(Matrix([*z, b.data[i], c.data[i], d.data[i]]).throughput());
        }
        Response::from_intensity(h, self.ideal_peak)
    }
}
