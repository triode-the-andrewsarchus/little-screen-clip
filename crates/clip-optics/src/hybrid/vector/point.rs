//! Factor the expensive pupil and focal transforms from inexpensive
//! changes of the illuminating Stokes state and the analyzer.
use super::VectorPupil;
use crate::{
    C, check_cancelled,
    field::{
        Field,
        jones::{self, Axis, Matrix, Stokes},
    },
    pupil::{Amplitude, Response},
};
use std::sync::{Arc, atomic::AtomicBool};

pub struct Focus {
    pub pupil: Arc<VectorPupil>,
    pub amplitude: Amplitude,
    pub z_mm: f64,
    pub ideal: bool,
}

pub struct Measurement {
    /// Flux per cell before the analyzer, including wavelength-specific loss.
    pub states: Vec<Stokes>,
    /// Normalized PSF, transfer, relative peak and total transmitted power
    /// after the optional analyzer.
    pub response: Response,
}

impl Focus {
    pub fn new(
        pupil: Arc<VectorPupil>,
        z_mm: f64,
        ideal: bool,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let amplitude = pupil.focus(z_mm, ideal, cancel)?;
        Ok(Self {
            pupil,
            amplitude,
            z_mm,
            ideal,
        })
    }

    pub fn at(&self, pupil: bool, index: usize) -> Option<Matrix> {
        if pupil {
            self.pupil.matrices(self.z_mm, self.ideal).nth(index)
        } else {
            self.amplitude.matrices().nth(index)
        }
    }

    /// The upper peak reference aligns the polarization and phase of the
    /// local transmitted modes after analysis. This bounds the sampled
    /// peak while retaining the exact apodization of the measured pupil.
    pub fn measure(
        &self,
        input: Stokes,
        analyzer: Option<Axis>,
        cancel: &AtomicBool,
    ) -> Result<Measurement, String> {
        jones::validate(input)?;
        if analyzer.is_some_and(|a| !a.valid()) {
            return Err("Use a finite analyzer axis and ellipticity within ±45°.".into());
        }
        check_cancelled(cancel)?;
        let basis = analyzer.map(Axis::basis);
        let power = |v: Stokes| basis.map_or(v[0].max(0.), |b| b.analyze(v));
        let grid = self.amplitude.grid();
        let mut intensity = Vec::with_capacity(grid.size());
        let mut states = Vec::with_capacity(grid.size());
        let mut peak = 0.;
        let pupil = self.pupil.matrices(self.z_mm, self.ideal);
        for (i, (op, h)) in pupil.zip(self.amplitude.matrices()).enumerate() {
            if i % 16384 == 0 {
                check_cancelled(cancel)?;
            }
            peak += power(op.transfer(input)).sqrt();
            let light = h.transfer(input);
            states.push(light);
            intensity.push(C::from(power(light) * grid.size() as f64));
        }
        let response = Response::from_intensity(Field::from_samples(grid, intensity)?, peak * peak);
        Ok(Measurement { states, response })
    }
}
