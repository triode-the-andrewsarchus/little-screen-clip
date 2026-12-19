//! Evaluate a centered Fourier series over a finite window by a pair of
//! separable chirp convolutions. See the [Bluestein formulation for optical
//! propagation](https://www.nature.com/articles/s41377-020-00362-z).
use super::{C, Field, Grid, MAX_SIDE, phasor, transform::plan};
use rustfft::Fft;
use std::sync::Arc;

struct Chirp {
    kernel: Vec<C>,
    start: Vec<C>,
    finish: Vec<C>,
    forward: Arc<dyn Fft<f64>>,
    inverse: Arc<dyn Fft<f64>>,
}

impl Chirp {
    fn new(n: usize, m: usize, step: f64) -> Result<Self, String> {
        let len = Grid::fft_side(n + m - 1, 2 * MAX_SIDE).ok_or("Fourier window too large.")?;
        let forward = plan(len, false);
        let inverse = plan(len, true);
        let phase = |x: f64| phasor(0.5 * step * x * x / n as f64);
        let start = (0..n).map(|i| phase(i as f64 - (n / 2) as f64)).collect();
        let scale = 1. / (len as f64 * (n as f64).sqrt());
        let finish = (0..m)
            .map(|j| phase(j as f64 - (m / 2) as f64) * scale)
            .collect();
        // j−i spans −(n−1)..=(m−1). The signed displacement of the
        // two centered coordinates includes the different zero indices.
        let mut kernel = vec![C::default(); len];
        for k in 1 - n as isize..m as isize {
            let at = k.rem_euclid(len as isize) as usize;
            kernel[at] = phase(k as f64 + (n / 2) as f64 - (m / 2) as f64).conj();
        }
        forward.process(&mut kernel);
        Ok(Self {
            kernel,
            start,
            finish,
            forward,
            inverse,
        })
    }

    /// Transform along the contiguous dimension of the input and transpose
    /// into the next row-major buffer. The second pass restores orientation.
    fn lines(&self, input: &[C], offset: f64) -> Vec<C> {
        let n = self.start.len();
        let len = self.kernel.len();
        let rows = input.len() / n;
        let mut out = vec![C::default(); rows * self.finish.len()];
        let mut buf = vec![C::default(); len];
        let scratch = self
            .forward
            .get_inplace_scratch_len()
            .max(self.inverse.get_inplace_scratch_len());
        let mut work = vec![C::default(); scratch];
        let factors = self
            .start
            .iter()
            .enumerate()
            .map(|(k, z)| z * phasor(offset * (k as f64 - (n / 2) as f64) / n as f64))
            .collect::<Vec<_>>();
        for (i, line) in input.chunks_exact(n).enumerate() {
            for ((dst, z), factor) in buf.iter_mut().zip(line).zip(&factors) {
                *dst = z * factor;
            }
            buf[n..].fill(C::default());
            self.forward.process_with_scratch(&mut buf, &mut work);
            for (z, k) in buf.iter_mut().zip(&self.kernel) {
                *z *= k;
            }
            self.inverse.process_with_scratch(&mut buf, &mut work);
            for (j, (z, scale)) in buf.iter().zip(&self.finish).enumerate() {
                out[j * rows + i] = z * scale;
            }
        }
        out
    }
}

impl Field {
    /// Evaluate the centered transform at continuously spaced Fourier bins.
    ///
    /// Output index (j,k) represents `offset + step·([j,k] − floor(m/2))`.
    /// Normalization uses the **input** side, just like [Field::fft]. A
    /// non-unit step samples the same periodic function more or less densely,
    /// without adding bandwidth. Both signs are available. Caller is
    /// responsible for a physical pitch, carrier and area factors.
    pub fn fourier_window(
        &self,
        m: usize,
        step: f64,
        offset: [f64; 2],
        inverse: bool,
    ) -> Result<Vec<C>, String> {
        let n = self.grid.side();
        if !(1..=MAX_SIDE).contains(&m)
            || n > MAX_SIDE
            || !(1e-10..=n as f64).contains(&step)
            || !offset.iter().all(|v| v.abs() <= n as f64)
        {
            return Err(
                "Check sample count, positive bin pitch and center of the Fourier window.".into(),
            );
        }
        let sign = if inverse { 1. } else { -1. };
        let chirp = Chirp::new(n, m, sign * step)?;
        let intermediate = chirp.lines(&self.data, sign * offset[0]);
        Ok(chirp.lines(&intermediate, sign * offset[1]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn noninteger_chirp_windows_match_direct_dft_for_both_signs_and_parities() {
        let n = 16;
        let g = Grid::new(n, 0.3, 500.).unwrap();
        let f = Field::generate(g, |x, y| {
            C::new((x + y).cos() + 0.7 * x, (2. * y - x).sin())
        });
        for (m, step, offset) in [
            (9, 0.136, [1.3, -2.9]),
            (22, 0.75, [0., 0.]),
            (16, 1., [0., 0.]),
            (7, 1.4, [0.05, 1.11]),
        ] {
            for inverse in [true, false] {
                let sign = if inverse { 1. } else { -1. };
                let values = f.fourier_window(m, step, offset, inverse).unwrap();
                for (i, &value) in values.iter().enumerate() {
                    let freq =
                        |k: usize| offset[k] + step * ([i % m, i / m][k] as f64 - (m / 2) as f64);
                    let direct = f
                        .samples()
                        .iter()
                        .enumerate()
                        .map(|(j, v)| {
                            let [x, y] = g.xy(j);
                            v * phasor(sign * (x * freq(0) + y * freq(1)) / g.span_mm())
                        })
                        .sum::<C>()
                        / n as f64;
                    assert!((value - direct).norm() < 5e-12, "{i} {value} {direct}");
                }
            }
        }
    }
}
