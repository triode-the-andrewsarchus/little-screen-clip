//! Keep the geometric path metric separate from contrast measured through
//! a polarization analyzer. The latter can be undefined at extinction.
use super::super::super::train::wavefront::{Polarized, Sampler};
use super::{Objective, Probe, Train};
use clip_optics::hybrid::Correlation;
use std::sync::atomic::AtomicBool;

impl Probe {
    pub(super) fn evaluate(
        self,
        kind: Objective,
        train: &Train,
        side: usize,
        cancel: &AtomicBool,
    ) -> Result<(f64, Option<f64>), String> {
        let s = self.conditions;
        let at = self.field * train.source.half;
        let pitch = train.settings.camera.pitch;
        if let Some(pol) = s.polarization {
            let p = Polarized::new(train)?.sample(at, s.nm, side, cancel)?;
            let stats = p.geometry().statistics(s.z_mm);
            if kind == Objective::Wavefront {
                return Ok((stats.rms_um * 1000., None));
            }
            if p.sampling_risk(stats, false) {
                return Err(format!(
                    "Jones pupil is undersampled at {side}². Increase the grid or reduce the phase gradient."
                ));
            }
            let response = p.correlation(s.z_mm, pol.incident(), pol.analyzer, cancel)?;
            self.contrast(response, pitch, pol.minimum)
        } else {
            let p = Sampler::new(train)?.sample(at, s.nm, side, cancel)?;
            let stats = p.statistics(s.z_mm);
            if kind == Objective::Wavefront {
                return Ok((stats.rms_um * 1000., None));
            }
            if stats.aliased() {
                return Err(format!(
                    "phase is undersampled at {side}². Refocus, increase the grid or minimize RMS wavefront error first."
                ));
            }
            self.contrast(p.correlation(s.z_mm, cancel)?, pitch, 0.)
        }
    }

    fn contrast<const N: usize>(
        self,
        response: Correlation<N>,
        pitch_um: f64,
        minimum: f64,
    ) -> Result<(f64, Option<f64>), String> {
        let gain = response.gain();
        if gain <= 1e-14 {
            return Err("No transmitted signal. MTF is undefined at extinction.".into());
        }
        if gain + 1e-12 < minimum {
            return Err(format!(
                "Transmission {:.5}% is below the required {:.5}%.",
                gain * 100.,
                minimum * 100.
            ));
        }
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let pixel = self.conditions.pixel.width(pitch_um);
        let z = response
            .transfer(self.frequency * cos, self.frequency * sin, pixel)
            .unwrap_or_default();
        Ok((100. * z.norm().min(1.), Some(gain)))
    }
}
