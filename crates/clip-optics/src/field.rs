//! Centered square grids and paraxial scalar propagation.
//!
//! A grid of side N has its origin at sample (N/2,N/2) and frequencies
//! (j−N/2)/(N Δx). The FFT is unitary in both directions. Physical power
//! integrals additionally include the pixel area.
pub mod accelerator;
pub mod jones;
mod sampling;
mod zoom;
pub use sampling::PhaseCheck;
pub(crate) use sampling::ThinLens;
mod transform;
use crate::C;
use std::f64::consts::{PI, TAU};

pub const MAX_SIDE: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    side: usize,
    pitch_mm: f64,
    nm: f64,
}
impl Grid {
    /// Smallest even FFT length above the lower bound (inclusive)
    /// using only radices 2, 3 and 5. Shared by padded photographs and
    /// overlap-add convolution tiles.
    pub(crate) fn fft_side(need: usize, limit: usize) -> Option<usize> {
        fn efficient(mut n: usize) -> bool {
            if !n.is_multiple_of(2) {
                return false;
            }
            for radix in [2, 3, 5] {
                while n.is_multiple_of(radix) {
                    n /= radix;
                }
            }
            n == 1
        }

        (need.max(8)..=limit).find(|&n| efficient(n))
    }

    /// Creates a physical grid with a bounded radix-two FFT size.
    pub fn new(side: usize, pitch_mm: f64, nm: f64) -> Result<Self, String> {
        if !side.is_power_of_two() || !(8..=MAX_SIDE).contains(&side) {
            return Err(format!(
                "Choose a power of two from 8 to {MAX_SIDE} samples per side."
            ));
        }
        Self::sampled(side, pitch_mm, nm)
    }

    // The native-photo layout also admits bounded, smooth, even FFT sizes.
    pub(crate) fn sampled(side: usize, pitch_mm: f64, nm: f64) -> Result<Self, String> {
        if !(1e-10..=1e6).contains(&pitch_mm) || !(1.0..=1e7).contains(&nm) {
            return Err(
                "The wavelength or sample pitch is outside the physical grid range.".into(),
            );
        }
        Ok(Self { side, pitch_mm, nm })
    }

    pub fn side(self) -> usize {
        self.side
    }
    pub fn pitch_mm(self) -> f64 {
        self.pitch_mm
    }
    pub fn nm(self) -> f64 {
        self.nm
    }
    pub fn wavelength_mm(self) -> f64 {
        self.nm * 1e-6
    }
    pub fn span_mm(self) -> f64 {
        self.side as f64 * self.pitch_mm
    }
    pub fn size(self) -> usize {
        self.side * self.side
    }

    pub fn xy(self, index: usize) -> [f64; 2] {
        let center = (self.side / 2) as f64;
        [index % self.side, index / self.side].map(|i| (i as f64 - center) * self.pitch_mm)
    }

    pub fn frequency(self, index: usize) -> [f64; 2] {
        let scale = 1. / (self.pitch_mm * self.span_mm());
        self.xy(index).map(|v| v * scale)
    }

    /// Maps a point to the centered, periodically inverted DFT index.
    pub fn opposite(self, i: usize) -> usize {
        let n = self.side;
        ((n - i / n) % n) * n + (n - i % n) % n
    }

    /// Sample linear quantities at common detector coordinates when
    /// the reference pitch is `ratio` times this grid's band pitch.
    pub fn interpolate(self, i: usize, ratio: f64, at: impl Fn(usize) -> f64) -> f64 {
        if (ratio - 1.).abs() < 1e-12 {
            return at(i);
        }
        let n = self.side();
        let [x, y] = self
            .xy(i)
            .map(|x| x * ratio / self.pitch_mm() + n as f64 * 0.5);
        if x < 0. || y < 0. || x > n as f64 - 1. || y > n as f64 - 1. {
            return 0.;
        }
        let (a, b) = (x as usize, y as usize);
        let row = |j: usize| {
            let left = at(j * n + a);
            let right = at(j * n + (a + 1).min(n - 1));
            left + x.fract() * (right - left)
        };
        let low = row(b);
        low + y.fract() * (row((b + 1).min(n - 1)) - low)
    }

    pub fn focal(self, f_mm: f64) -> Result<Self, String> {
        Self::sampled(
            self.side,
            self.wavelength_mm() * f_mm.abs() / self.span_mm(),
            self.nm,
        )
    }

    pub fn sampling_distance(self) -> f64 {
        self.span_mm() * self.pitch_mm / self.wavelength_mm()
    }

    /// On-axis cutoff from the local transfer-function phase gradient.
    /// The width here includes any zero padding (frequency step 1/width).
    pub fn angular_cutoff(self, distance: f64) -> f64 {
        1. / (self.wavelength_mm() * (2. * distance / self.span_mm()).hypot(1.))
    }

    pub fn sampling_warning(self, distance: f64, model: Propagation) -> Option<String> {
        if distance == 0. {
            return None;
        }
        let limit = self.sampling_distance();
        let ratio = self.wavelength_mm() / (2. * self.pitch_mm);
        let z = distance.abs();
        let evanescent = 2. * ratio * ratio > 1.;
        let angular_limit = limit * (1. - 2. * ratio * ratio).max(0.).sqrt();
        match model {
            Propagation::Fresnel if z>limit => Some(format!(
                "Fresnel transfer phase undersampled above {limit:.3} mm. Add padding or reduce the step."
            )),
            Propagation::Angular if evanescent => Some(
                "The grid includes evanescent frequencies. Forward steps attenuate them and reverse steps discard them.".into()
            ),
            Propagation::Angular if z>angular_limit => Some(
                "Angular spectrum phase changes by more than π per bin near Nyquist. Add padding or limit bandwidth.".into()
            ),
            Propagation::BandLimited if z>angular_limit => Some(format!(
                "Angular spectrum bandwidth limited to {:.2} lp/mm on axis. High frequencies and evanescent waves may be lost.",self.angular_cutoff(distance)
            )),
            Propagation::FarField if z<limit => Some(
                "Far-field output phase may be undersampled. Check the Fresnel number of the illuminated area.".into()
            ),
            _=>None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Propagation {
    #[default]
    Fresnel,
    Angular,
    /// Retain propagating bins whose transfer phase satisfies the local
    /// Nyquist test in both directions (Matsushima & Shimobaba, 2009).
    BandLimited,
    FarField,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub(crate) grid: Grid,
    pub(crate) data: Vec<C>,
}

/// Forms a unit phasor with the argument in cycles, reducing large piston
/// terms before conversion to radians.
pub fn phasor(cycles: f64) -> C {
    let (s, c) = (TAU * cycles.fract()).sin_cos();
    C::new(c, s)
}

impl Field {
    pub fn from_samples(grid: Grid, data: Vec<C>) -> Result<Self, String> {
        if data.len() != grid.size() || !data.iter().all(|z| z.is_finite()) {
            return Err("Invalid field dimensions or non-finite complex amplitude.".into());
        }
        Ok(Self { grid, data })
    }

    pub fn generate(grid: Grid, mut sample: impl FnMut(f64, f64) -> C) -> Self {
        let data = (0..grid.size())
            .map(|i| {
                let [x, y] = grid.xy(i);
                sample(x, y)
            })
            .collect();
        Self { grid, data }
    }

    pub fn grid(&self) -> Grid {
        self.grid
    }
    pub fn samples(&self) -> &[C] {
        &self.data
    }
    pub fn samples_mut(&mut self) -> &mut [C] {
        &mut self.data
    }
    pub fn power(&self) -> f64 {
        // Accumulate rows separately so faint diffraction tails do not
        // disappear into the running sum after a strong central peak.
        self.data
            .chunks_exact(self.grid.side)
            .map(|row| row.iter().map(C::norm_sqr).sum::<f64>())
            .sum::<f64>()
            * self.grid.pitch_mm.powi(2)
    }

    /// Returns the power fraction in the outermost 5% of the array.
    pub fn edge_fraction(&self) -> f64 {
        let n = self.grid.side;
        let rim = (n / 20).max(1);
        let mut total = 0.;
        let mut outer = 0.;
        for (i, z) in self.data.iter().enumerate() {
            let v = z.norm_sqr();
            total += v;
            if !(rim..n - rim).contains(&(i % n)) || !(rim..n - rim).contains(&(i / n)) {
                outer += v;
            }
        }
        outer / total.max(f64::MIN_POSITIVE)
    }

    /// Center-crops or zero-extends without changing the pitch or origin.
    pub fn resize_window(&self, side: usize) -> Result<Self, String> {
        let old = self.grid.side;
        let grid = Grid::new(side, self.grid.pitch_mm, self.grid.nm)?;
        let mut data = vec![C::default(); grid.size()];
        let n = old.min(side);
        let a = (old - n) / 2;
        let b = (side - n) / 2;
        for y in 0..n {
            let source = (y + a) * old + a;
            let target = (y + b) * side + b;
            data[target..target + n].copy_from_slice(&self.data[source..source + n]);
        }
        Ok(Self { grid, data })
    }

    pub fn multiply(&mut self, mut transmission: impl FnMut(f64, f64) -> C) {
        for (i, v) in self.data.iter_mut().enumerate() {
            let [x, y] = self.grid.xy(i);
            *v *= transmission(x, y);
        }
    }

    pub fn fft(&mut self, inverse: bool) {
        transform::centered(&mut self.data, self.grid.side, inverse);
    }

    /// Apply a centered transfer function with the same sample grid.
    pub(crate) fn filter(&mut self, transfer: &[C]) {
        debug_assert_eq!(self.data.len(), transfer.len());
        self.fft(false);
        for (z, h) in self.data.iter_mut().zip(transfer) {
            *z *= h;
        }
        self.fft(true);
    }

    /// Propagates from a front focal plane to the back focal plane of an
    /// infinite paraxial lens, including piston phase and the area Jacobian.
    pub fn focal_transform(&mut self, f_mm: f64) -> Result<(), String> {
        let out = self.grid.focal(f_mm)?;
        self.fft(f_mm < 0.);
        let scale = -C::i()
            * f_mm.signum()
            * phasor(2. * f_mm / self.grid.wavelength_mm())
            * (self.grid.pitch_mm / out.pitch_mm);
        for v in &mut self.data {
            *v *= scale;
        }
        self.grid = out;
        Ok(())
    }

    /// Apply a thin lens and optional circular clear aperture. Returns
    /// true if neighboring transmitted samples exceed a half-wave step.
    pub fn lens(
        &mut self,
        f_mm: f64,
        center: [f64; 2],
        radius_mm: Option<f64>,
    ) -> Result<bool, String> {
        let mut lens = ThinLens::new(self.grid, f_mm, center, radius_mm)?;
        self.multiply(|x, y| lens.transmission(x, y, |_, _| 0.));
        Ok(lens.undersampled())
    }

    /// Propagates an isolated angular spectrum or quadratic Fresnel envelope.
    /// Both transfer-function methods retain the input pitch and are periodic.
    pub fn propagate(&mut self, z_mm: f64, model: Propagation) -> Result<(), String> {
        if !z_mm.is_finite() {
            return Err("Propagation distance must be finite.".into());
        }
        if z_mm == 0. {
            return Ok(());
        }
        if model == Propagation::FarField {
            return self.far_field(z_mm);
        }
        let g = self.grid;
        let lambda = g.wavelength_mm();
        let piston = phasor(z_mm / lambda);
        self.fft(false);
        // |dφ/dfx| Δfx ≤ π, and similarly for fy. Test the intersection
        // of the two ellipses rather than keeping a rectangular passband.
        let width_ratio = 2. * z_mm.abs() * lambda / g.span_mm();
        for (i, z) in self.data.iter_mut().enumerate() {
            let [fx, fy] = g.frequency(i);
            let f2 = fx * fx + fy * fy;
            let s2 = lambda * lambda * f2;
            let h = if model == Propagation::Fresnel {
                piston * phasor(-0.5 * z_mm * lambda * f2)
            } else if model == Propagation::BandLimited
                && (width_ratio * fx.abs().max(fy.abs())).powi(2) > 1. - s2
            {
                C::default()
            } else if s2 <= 1. {
                // Rationalize sqrt(1-s²)-1 to avoid cancellation at small angles.
                piston * phasor(-z_mm * lambda * f2 / (1. + (1. - s2).sqrt()))
            } else if z_mm > 0. {
                C::from((-TAU * z_mm / lambda * (s2 - 1.).sqrt()).exp())
            } else {
                C::default()
            };
            *z *= h;
        }
        self.fft(true);
        Ok(())
    }

    fn far_field(&mut self, z_mm: f64) -> Result<(), String> {
        let g = self.grid;
        let out = g.focal(z_mm)?;
        self.fft(z_mm < 0.);
        self.grid = out;
        let k = 0.5 / (g.wavelength_mm() * z_mm);
        let scale = -C::i()
            * z_mm.signum()
            * phasor(z_mm / g.wavelength_mm())
            * (g.pitch_mm / out.pitch_mm);
        self.multiply(|x, y| scale * phasor((x * x + y * y) * k));
        Ok(())
    }

    /// Unwraps a one-dimensional phase cut. Zeros reset the phase reference.
    pub fn phase_cut(&self, row: usize, unwrap: bool) -> Vec<f64> {
        let n = self.grid.side;
        if row >= n {
            return Vec::new();
        }
        self.phase_profile(row * n..(row + 1) * n, unwrap)
    }

    /// Samples phase along a path of pixel indices. A dark or missing
    /// sample breaks the path. Unwrapping assumes less than half a wave
    /// of change between adjacent samples and never bridges these gaps.
    pub fn phase_profile(
        &self,
        indices: impl IntoIterator<Item = usize>,
        unwrap: bool,
    ) -> Vec<f64> {
        let mut last: Option<f64> = None;
        indices
            .into_iter()
            .map(|i| {
                let Some(v) = self.data.get(i).filter(|v| v.norm_sqr() >= 1e-24) else {
                    last = None;
                    return f64::NAN;
                };
                let mut phase = v.arg();
                if unwrap && let Some(previous) = last {
                    phase = previous + (phase - previous + PI).rem_euclid(TAU) - PI;
                }
                last = Some(phase);
                phase
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
