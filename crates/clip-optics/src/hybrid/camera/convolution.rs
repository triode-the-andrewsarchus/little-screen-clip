//! A compact, zero-extended intensity convolution. Short kernels scatter
//! directly. Larger ones reuse a padded FFT of the kernel for all tiles.
//! Every tile owns disjoint **input** samples and accumulates its entire
//! output halo. Cropping happens after convolution, including at edges.
use super::{Blur, Grid, MAX_RADIUS, Spot, check, raster::Plane};
use crate::{C, field::Field};
use std::sync::atomic::AtomicBool;

const TILE: usize = 512;

struct Tap {
    offset: [isize; 2],
    weight: C,
}
pub(super) struct Kernel {
    pub radius: usize,
    pub mass: C,
    taps: Vec<Tap>,
}

/// All Mueller entries must use an identical sampling window. In
/// particular a zero-mean entry still needs the full convolution halo.
pub(super) struct Support {
    pub radius: usize,
    pub fine: Option<Grid>,
    pub truncated: bool,
}

impl Support {
    pub fn new(spot: &Spot, pitch: f64) -> Self {
        if let Blur::Regular(g, _) = &spot.blur
            && pitch < g.pitch_mm() * 3.
        {
            return Self::wave(*g, pitch);
        }
        let mut extent = 0f64;
        spot.visit(|_, [x, y], _| extent = extent.max(x.abs().max(y.abs())));
        let need = (extent / pitch).ceil() as usize;
        Self {
            radius: need.min(MAX_RADIUS),
            fine: None,
            truncated: need > MAX_RADIUS,
        }
    }

    fn wave(grid: Grid, pitch: f64) -> Self {
        let half = 0.5 * grid.span_mm() / pitch;
        let radius = ((half + 0.5).floor() as usize).min(MAX_RADIUS);
        Self {
            radius,
            fine: Some(grid),
            truncated: half > radius as f64 + 0.5,
        }
    }
}

impl Kernel {
    /// A shifted, uniformly bright subpixel overlaps up to four detector
    /// subpixels. The triangular weights preserve both mass and first moment.
    pub fn new(spot: &Spot, pitch: f64) -> Result<Self, String> {
        let support = Support::new(spot, pitch);
        if let (Some(grid), Blur::Regular(_, data)) = (support.fine, &spot.blur) {
            return Self::wave(grid, data, pitch);
        }
        let side = 2 * support.radius + 1;
        let (bins, total) = spot.deposit(side, pitch);
        Self::from_bins(bins, side, total)
    }

    fn wave(grid: Grid, values: &[f32], pitch: f64) -> Result<Self, String> {
        let data = values.iter().map(|&v| C::from(f64::from(v))).collect();
        let (side, pixels, truncated) = wave_bins(grid, data, pitch)?;
        let bins: Vec<_> = pixels.iter().map(|z| z.re.max(0.)).collect();
        let kept: f64 = bins.iter().sum();
        Self::from_bins(bins, side, if truncated { kept.max(1.) } else { kept })
    }

    fn from_bins(bins: Vec<f64>, side: usize, total: f64) -> Result<Self, String> {
        if !(total > 0. && total.is_finite()) {
            return Err("The sampled image response has no finite power.".into());
        }
        Ok(Self::packed(
            side,
            bins.into_iter().map(|v| C::from(v / total)),
        ))
    }

    /// One real source plane can feed two different output planes in a
    /// single convolution. Keep the sign and absolute weight of both taps.
    pub fn packed(side: usize, values: impl Iterator<Item = C>) -> Self {
        let mut mass = C::default();
        let mut taps = Vec::new();
        let mut radius = 0;
        for (i, weight) in values.enumerate() {
            if weight != C::default() {
                let offset = [i % side, i / side].map(|k| k as isize - (side / 2) as isize);
                radius = radius
                    .max(offset[0].unsigned_abs())
                    .max(offset[1].unsigned_abs());
                taps.push(Tap { offset, weight });
                mass += weight;
            }
        }
        Self { taps, radius, mass }
    }

    pub fn convolve(
        self,
        patch: Plane<'_>,
        mut target: Target<'_>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if self.taps.is_empty() || !patch.data.iter().any(|&v| v != 0.) {
            return Ok(());
        }
        if self.taps.len() <= 32 || patch.data.len().saturating_mul(self.taps.len()) < 200_000 {
            target.direct(&patch, &self.taps, cancel)
        } else {
            let kernel = Transfer::new(&self, patch.size)?;
            kernel.accumulate(&patch, &mut target, cancel)
        }
    }
}

/// Integrate a band-limited pair of PSFs at the detector subpixel pitch.
/// The emitting and receiving squares each contribute one sinc per axis.
/// Both real and imaginary channels may represent signed Mueller entries.
pub(super) fn wave_bins(
    grid: Grid,
    data: Vec<C>,
    pitch: f64,
) -> Result<(usize, Vec<C>, bool), String> {
    let mut spectrum = Field::from_samples(grid, data)?;
    spectrum.fft(false);
    for (i, h) in spectrum.data.iter_mut().enumerate() {
        let [fx, fy] = grid.frequency(i);
        *h *= crate::pupil::pixel_transfer(fx, fy, pitch).powi(2);
    }
    let half = 0.5 * grid.span_mm() / pitch;
    let support = Support::wave(grid, pitch);
    let radius = support.radius;
    let side = 2 * radius + 1;
    let step = pitch / grid.pitch_mm();
    let response = spectrum.fourier_window(side, step, [0.; 2], true)?;
    // Retain just one physical period. When the end samples
    // coincide, each gets half weight. A truncated halo keeps
    // the true power loss, even for a normalized input response.
    let fraction = |j: usize| (half + 0.5 - j.abs_diff(radius) as f64).clamp(0., 1.);
    let bins = response
        .into_iter()
        .enumerate()
        .map(|(i, z)| z * (step * step * fraction(i % side) * fraction(i / side)))
        .collect();
    Ok((side, bins, support.truncated))
}

pub(super) struct Target<'a> {
    pub real: &'a mut [f64],
    pub imag: Option<&'a mut [f64]>,
    pub width: usize,
    pub gain: f64,
}
impl<'a> Target<'a> {
    pub fn pair([real, imag]: &'a mut [Vec<f64>; 2], width: usize, gain: f64) -> Self {
        Self {
            real,
            imag: Some(imag),
            width,
            gain,
        }
    }

    fn add(&mut self, row: usize, origin: isize, values: impl Iterator<Item = C>) {
        if row >= self.real.len() / self.width || origin >= self.width as isize {
            return;
        }
        let left = origin.max(0) as usize;
        let range = row * self.width + left..(row + 1) * self.width;
        let dst = &mut self.real[range.clone()];
        let values = values.skip((-origin).max(0) as usize);
        if let Some(imag) = &mut self.imag {
            for ((r, i), z) in dst.iter_mut().zip(&mut imag[range]).zip(values) {
                *r += self.gain * z.re;
                *i += self.gain * z.im;
            }
        } else {
            for (r, z) in dst.iter_mut().zip(values) {
                *r += self.gain * z.re;
            }
        }
    }

    fn direct(
        &mut self,
        patch: &Plane<'_>,
        taps: &[Tap],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let [x, y] = patch.origin;
        for (j, row) in patch.data.chunks_exact(patch.size[0]).enumerate() {
            check(cancel)?;
            for tap in taps {
                let [dx, dy] = tap.offset;
                self.add(
                    (y + j as isize + dy) as usize,
                    x + dx,
                    row.iter().map(|v| tap.weight * v),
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
            h.data[y * n + x] = tap.weight * n as f64;
        }
        h.fft(false);
        Ok(Self { h, radius })
    }

    fn accumulate(
        &self,
        patch: &Plane<'_>,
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
                        row[..tw + 2 * r].iter().copied(),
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
    fn direct_and_tiled_pairs_preserve_signed_detail_when_both_spatial_sums_are_zero() {
        let [w, h] = [557, 14];
        let input: Vec<_> = (0..w * h)
            .map(|k| if k % 2 == 0 { 1. } else { -1. })
            .collect();
        let plane = Plane {
            size: [w, h],
            origin: [-2, 0],
            data: &input,
        };
        let kernel = Kernel::packed(
            9,
            (0..81).map(|k| C::new((k % 9) as f64 - 4., (k / 9) as f64 - 4.)),
        );
        assert_eq!(kernel.mass, C::default());
        let mut direct = [vec![0.; w * h], vec![0.; w * h]];
        let mut fft = direct.clone();
        let cancel = AtomicBool::new(false);
        Target::pair(&mut direct, w, 0.25)
            .direct(&plane, &kernel.taps, &cancel)
            .unwrap();
        kernel
            .convolve(plane, Target::pair(&mut fft, w, 0.25), &cancel)
            .unwrap();
        for (reference, observed) in direct.into_iter().zip(fft) {
            assert!(reference.iter().any(|v| v.abs() > 0.01));
            for (r, f) in reference.iter().zip(observed) {
                assert!((r - f).abs() < 1e-10);
            }
        }
    }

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
                    (tap.weight - expected).norm() < 3e-9,
                    "{pitch} {x} {y} {} ≠ {expected}",
                    tap.weight
                );
                energy += tap.weight.re;
            }
            assert!((energy - 1.).abs() < 1e-11);
        }
    }
}
