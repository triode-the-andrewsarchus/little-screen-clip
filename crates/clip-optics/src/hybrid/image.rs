//! Image-space comparison of geometric and incoherent diffraction models.
//! Frequencies are cycles/mm on the detector. The pixel aperture precedes
//! sampling. Aliasing is possible whenever energy lies above Nyquist.
use super::Pupil;
use crate::sampling::bilinear;
use crate::{
    C,
    field::{Field, Grid},
    pupil::{Response, pixel_transfer},
};

/// An irradiance image PSF on the same physical grid as a wave response.
/// Rays outside the grid are counted as lost instead of wrapping around.
pub struct Geometric {
    pub psf: Field,
    pub contained: f64,
}

impl Pupil {
    pub fn geometric(&self, z_mm: f64, grid: Grid) -> Geometric {
        let n = grid.side();
        let mut psf = Field::generate(grid, |_, _| C::default());
        let mut contained = 0.;
        let at = |v: f64| v / grid.pitch_mm() + (n / 2) as f64;
        for ([x, y], energy) in self.intercepts(z_mm) {
            for (i, w) in bilinear([n; 2], at(x), at(y)) {
                psf.data[i].re += w * energy;
                contained += w * energy;
            }
        }
        Geometric { psf, contained }
    }
}

/// An incoherent intensity transfer sampled at the spatial frequencies
/// of an arbitrary image grid. Normalization preserves the mean irradiance.
pub struct Kernel {
    grid: Grid,
    transfer: Vec<C>,
}

impl Kernel {
    pub fn diffraction(grid: Grid, response: &Response, pixel_mm: f64) -> Self {
        let transfer = (0..grid.size())
            .map(|i| {
                let [x, y] = grid.frequency(i);
                response.transfer(x, y, pixel_mm).unwrap_or_default()
            })
            .collect();
        Self { grid, transfer }
    }

    pub fn geometric(psf: &Geometric, pixel_mm: f64) -> Result<Self, String> {
        if psf.contained <= 1e-12 {
            return Err("Geometric spot falls outside the image window.".into());
        }
        let mut field = psf.psf.clone();
        let grid = field.grid;
        field.fft(false);
        let norm = grid.side() as f64 / psf.contained;
        for (i, h) in field.data.iter_mut().enumerate() {
            let [fx, fy] = grid.frequency(i);
            *h *= norm * pixel_transfer(fx, fy, pixel_mm);
        }
        Ok(Self {
            grid,
            transfer: field.data,
        })
    }

    /// Circular convolution. Supply a padded image and retain its center
    /// when neighboring periods must not affect the useful region.
    pub fn apply(&self, intensity: &mut Field) -> Result<(), String> {
        if intensity.grid != self.grid {
            return Err("The image grid must match its transfer function.".into());
        }
        intensity.filter(&self.transfer);
        Ok(())
    }
}
