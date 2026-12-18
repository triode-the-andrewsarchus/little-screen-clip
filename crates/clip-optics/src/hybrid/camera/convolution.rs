//! A compact, zero-extended intensity convolution. Short kernels scatter
//! directly. Larger ones reuse a padded FFT of the kernel for all tiles.
//! Every tile owns disjoint **input** samples and accumulates its entire
//! output halo. Cropping happens after convolution, including at edges.
use super::{Blur, Grid, MAX_RADIUS, Spot, check, raster::Patch};
use crate::{C, field::Field};
use std::sync::atomic::AtomicBool;

const TILE: usize = 512;

struct Tap {
    offset: [isize; 2],
    weight: f64,
}
pub(super) struct Kernel {
    pub radius: usize,
    pub lost: f64,
    taps: Vec<Tap>,
}

impl Kernel {
    /// A shifted, uniformly bright subpixel overlaps up to four detector
    /// subpixels. The triangular weights preserve both mass and first moment.
    pub fn new(spot: &Spot, pitch: f64) -> Result<Self, String> {
        if let Blur::Regular(grid, data) = &spot.blur
            && pitch < grid.pitch_mm() * 3.
        {
            return Self::wave(*grid, data, pitch);
        }
        let mut extent = 0f64;
        spot.visit(|[x, y], _| extent = extent.max(x.abs().max(y.abs())));
        let radius = ((extent / pitch).ceil() as usize).min(MAX_RADIUS);
        let side = 2 * radius + 1;
        let mut bins = vec![0.; side * side];
        let mut total = 0.;
        spot.visit(|q, w| {
            total += w;
            let [x, y] = q.map(|v| v / pitch + radius as f64);
            for (i, a) in super::super::project::bilinear(side, x, y) {
                bins[i] += a * w;
            }
        });
        Self::from_bins(bins, side, total)
    }

    /// Evaluate the band-limited intensity PSF at the subpixel pitch.
    /// A source subpixel is an emitting square and a receiving subpixel
    /// integrates a square. Each contributes one sinc per axis to the OTF.
    fn wave(grid: Grid, values: &[f32], pitch: f64) -> Result<Self, String> {
        let data = values.iter().map(|&v| C::from(f64::from(v))).collect();
        let mut spectrum = Field::from_samples(grid, data)?;
        spectrum.fft(false);
        for (i, h) in spectrum.data.iter_mut().enumerate() {
            let [fx, fy] = grid.frequency(i);
            *h *= crate::pupil::pixel_transfer(fx, fy, pitch).powi(2);
        }
        let half = 0.5 * grid.span_mm() / pitch;
        let radius = ((half + 0.5).floor() as usize).min(MAX_RADIUS);
        let side = 2 * radius + 1;
        let step = pitch / grid.pitch_mm();
        let response = spectrum.fourier_window(side, step, [0.; 2], true)?;
        // Retain just one physical period. When the end samples
        // coincide, each gets half weight. A truncated halo keeps
        // the true power loss, even for a normalized input response.
        let fraction = |j: usize| (half + 0.5 - j.abs_diff(radius) as f64).clamp(0., 1.);
        let bins: Vec<_> = response
            .into_iter()
            .enumerate()
            .map(|(i, z)| z.re.max(0.) * step * step * fraction(i % side) * fraction(i / side))
            .collect();
        let kept = bins.iter().sum::<f64>();
        let total = if half > radius as f64 + 0.5 {
            kept.max(1.)
        } else {
            kept
        };
        Self::from_bins(bins, side, total)
    }

    fn from_bins(bins: Vec<f64>, side: usize, total: f64) -> Result<Self, String> {
        if !(total > 0. && total.is_finite()) {
            return Err("The sampled image response has no finite power.".into());
        }
        let mut mass = 0.;
        let mut taps = Vec::new();
        let mut radius = 0;
        for (i, w) in bins.into_iter().enumerate() {
            if w > 0. {
                let offset = [i % side, i / side].map(|k| k as isize - (side / 2) as isize);
                radius = radius
                    .max(offset[0].unsigned_abs())
                    .max(offset[1].unsigned_abs());
                let weight = w / total;
                taps.push(Tap { offset, weight });
                mass += weight;
            }
        }
        Ok(Self {
            taps,
            radius,
            lost: (1. - mass).max(0.),
        })
    }

    pub fn convolve(
        self,
        patch: Patch,
        out: &mut [f64],
        width: usize,
        gain: f64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if patch.data.is_empty() || patch.total == 0. || self.taps.is_empty() {
            return Ok(());
        }
        let mut target = Target { out, width, gain };
        if self.taps.len() <= 32 || patch.data.len().saturating_mul(self.taps.len()) < 200_000 {
            target.direct(&patch, &self.taps, cancel)
        } else {
            let kernel = Transfer::new(&self, patch.size)?;
            kernel.accumulate(&patch, &mut target, cancel)
        }
    }
}

struct Target<'a> {
    out: &'a mut [f64],
    width: usize,
    gain: f64,
}
impl Target<'_> {
    fn add(&mut self, row: usize, origin: isize, values: impl Iterator<Item = f64>, weight: f64) {
        if row >= self.out.len() / self.width || origin >= self.width as isize {
            return;
        }
        let left = origin.max(0) as usize;
        let dst = &mut self.out[row * self.width + left..(row + 1) * self.width];
        let scale = weight * self.gain;
        for (v, a) in dst.iter_mut().zip(values.skip((-origin).max(0) as usize)) {
            *v += scale * a;
        }
    }

    fn direct(&mut self, patch: &Patch, taps: &[Tap], cancel: &AtomicBool) -> Result<(), String> {
        let [x, y] = patch.origin;
        for (j, row) in patch.data.chunks_exact(patch.size[0]).enumerate() {
            check(cancel)?;
            for tap in taps {
                let [dx, dy] = tap.offset;
                self.add(
                    (y + j as isize + dy) as usize,
                    x + dx,
                    row.iter().copied(),
                    tap.weight,
                );
            }
        }
        Ok(())
    }
}

struct Transfer {
    h: Field,
    radius: usize,
}

impl Transfer {
    fn new(kernel: &Kernel, size: [usize; 2]) -> Result<Self, String> {
        let radius = kernel.radius;
        let need = TILE.min(size[0].max(size[1])) + 2 * radius;
        let n = Grid::fft_side(need, 1024)
            .ok_or("The padded convolution tile exceeds 1024 samples.")?;
        // These transforms are entirely in sample coordinates.
        let grid = Grid::sampled(n, 1., 1.)?;
        let mut h = Field {
            grid,
            data: vec![C::default(); n * n],
        };
        for tap in &kernel.taps {
            let [x, y] = tap.offset.map(|d| (n / 2).wrapping_add_signed(d));
            h.data[y * n + x] = C::from(tap.weight * n as f64);
        }
        h.fft(false);
        Ok(Self { h, radius })
    }

    fn accumulate(
        &self,
        patch: &Patch,
        target: &mut Target<'_>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let g = self.h.grid();
        let n = g.side();
        let r = self.radius;
        let [w, h] = patch.size;
        let mut tile = Field {
            grid: g,
            data: vec![C::default(); n * n],
        };
        for v in (0..h).step_by(TILE) {
            for u in (0..w).step_by(TILE) {
                check(cancel)?;
                let (tw, th) = ((w - u).min(TILE), (h - v).min(TILE));
                tile.data.fill(C::default());
                for j in 0..th {
                    let data = &patch.data[(v + j) * w + u..][..tw];
                    let dst = &mut tile.data[(j + r) * n + r..][..tw];
                    for (z, &x) in dst.iter_mut().zip(data) {
                        z.re = x;
                    }
                }
                tile.filter(&self.h.data);
                let x = patch.origin[0] + u as isize - r as isize;
                let y = patch.origin[1] + v as isize - r as isize;
                for (j, row) in tile.data.chunks_exact(n).take(th + 2 * r).enumerate() {
                    target.add(
                        (y + j as isize) as usize,
                        x,
                        row[..tw + 2 * r].iter().map(|z| z.re),
                        1.,
                    );
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;
    #[test]
    fn arbitrary_psf_sampling_matches_the_exact_double_box_integral() {
        let g = Grid::new(32, 0.1, 580.).unwrap();
        let density = |x: f64, y: f64, contrast: f64| {
            1. + 0.7 * contrast * (TAU * (5. * x - 3. * y) / g.span_mm() + 0.4).cos()
        };
        let samples: Vec<_> = (0..g.size())
            .map(|i| {
                let [x, y] = g.xy(i);
                (density(x, y, 1.) / g.size() as f64) as f32
            })
            .collect();
        for pitch in [g.span_mm() / 79., 0.025, 0.1, g.span_mm() / 17.] {
            let kernel = Kernel::wave(g, &samples, pitch).unwrap();
            let contrast =
                crate::pupil::pixel_transfer(5. / g.span_mm(), -3. / g.span_mm(), pitch).powi(2);
            let half = 0.5 * g.span_mm() / pitch;
            let fraction = |x: f64| (half + 0.5 - (x / pitch).abs()).clamp(0., 1.);
            let mut energy = 0.;
            for tap in kernel.taps {
                let [x, y] = tap.offset.map(|q| q as f64 * pitch);
                let expected = density(x, y, contrast)
                    * (pitch / g.span_mm()).powi(2)
                    * fraction(x)
                    * fraction(y);
                assert!(
                    (tap.weight - expected).abs() < 3e-9,
                    "{pitch} {x} {y} {} ≠ {expected}",
                    tap.weight
                );
                energy += tap.weight;
            }
            assert!((energy - 1.).abs() < 1e-11);
        }
    }
}
