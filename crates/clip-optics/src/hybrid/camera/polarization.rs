//! Space-varying, incoherent Mueller image formation. The PSF at one
//! field point comes from a coherent sum over its pupil. Contributions
//! from different source cells are independent and add in Stokes space.
mod kernel;
#[cfg(test)]
mod tests;
use super::{Atlas, Detector, Exposure, Flux, Source, Spot, check};
use crate::{
    C,
    field::jones::{self, Matrix},
    hybrid::vector::VectorPupil,
    pupil::Response,
};
use num_complex::Complex32;
use std::sync::atomic::AtomicBool;

/// Store the four complex values instead of sixteen real Mueller entries
/// at every sample. The projections and accumulators use double precision.
pub(super) struct Operators(Vec<[Complex32; 4]>);

impl Operators {
    fn new(transfer: impl Iterator<Item = Matrix>) -> Self {
        Self(
            transfer
                .map(|m| m.0.map(|z| Complex32::new(z.re as f32, z.im as f32)))
                .collect(),
        )
    }
    fn at(&self, index: usize) -> Matrix {
        Matrix(self.0[index].map(|z| C::new(z.re.into(), z.im.into())))
    }
}

impl Spot {
    /// Geometric point response retaining the full Jones action at
    /// each ray intercept. Phases between distinct rays do not interfere.
    pub fn polarized_geometric(p: &VectorPupil, z_mm: f64) -> Self {
        let mut spot = Self::geometric(p.geometry(), z_mm);
        spot.transfer = Some(Operators::new(p.ray_matrices()));
        spot
    }

    /// A matrix-valued response plus the unpolarized PSF and transfer
    /// function for the same field point. Setting `ideal` removes only the
    /// geometrical path differences, retaining all polarization phases.
    pub fn polarized_wave(
        p: &VectorPupil,
        z_mm: f64,
        ideal: bool,
        cancel: &AtomicBool,
    ) -> Result<(Self, Response), String> {
        let amplitude = p.focus(z_mm, ideal, cancel)?;
        let ops = Operators::new(amplitude.matrices());
        let response = amplitude.response();
        let mut spot = Self::regular(p.geometry().position(z_mm), response.gain, &response);
        spot.transfer = Some(ops);
        Ok((spot, response))
    }
}

impl Source<'_, [f32; 4]> {
    fn incident(&self, cancel: &AtomicBool) -> Result<f64, String> {
        self.check_shape()?;
        let mut incident = 0.;
        for row in self.irradiance.chunks(self.size[0]) {
            check(cancel)?;
            for &light in row {
                jones::validate(light.map(f64::from))?;
                if light[0] > 1e18 {
                    return Err("Source irradiance exceeds the camera range.".into());
                }
                incident += f64::from(light[0]);
            }
        }
        Ok(incident * self.area())
    }
}

impl Atlas {
    /// Form a signed, field-dependent Stokes exposure. The input and output
    /// samples are `[I, Q, U, V]`, in the launch and detector frames. Physical
    /// widths, pixel fill, inversion, flux and cropping follow [Atlas::expose].
    /// Every visible knot must retain the corresponding Jones operators.
    pub fn expose_stokes(
        &self,
        source: Source<'_, [f32; 4]>,
        detector: Detector,
        cancel: &AtomicBool,
    ) -> Result<Exposure<[f32; 4]>, String> {
        check(cancel)?;
        let size = detector.checked_size()?;
        // Limit the four detector planes and the clipped source patch
        // separately from the retained table of compact Jones operators.
        if size[0] * size[1] > super::MAX_AREA / 4 {
            return Err("Reduce the output size or subdivisions. Four Stokes planes support up to 4 megapixels of detector subcells.".into());
        }
        let incident = source.incident(cancel)?;
        let pitch = detector.subpitch_mm();
        let area = source.area();
        let mut screen = kernel::Screen::new(size, area, pitch, incident);
        let mesh = self.mapping.on_sensor(detector, size);
        for (i, spot) in self.spots.iter().enumerate() {
            check(cancel)?;
            let Some(spot) = spot else { continue };
            let operators = spot
                .transfer
                .as_ref()
                .ok_or("Use Jones pupils for a Stokes exposure.")?;
            if spot.power == 0. {
                continue;
            }
            let support = super::convolution::Support::new(spot, pitch);
            let patch = mesh.project(i, source, size, support.radius, cancel)?;
            screen.expose(spot, operators, patch, &support, cancel)?;
        }
        screen.finish(detector, cancel)
    }
}
