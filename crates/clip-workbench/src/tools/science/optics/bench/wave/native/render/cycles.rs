//! Full-resolution independent-pixel sampling shares the spectrum mask,
//! crop and source plane with the deterministic angular calculation.
use super::*;
use clip_optics::relay::polarized::{Stokes, ensemble::Estimate};

pub(super) struct ExposurePlan<'a> {
    pub beam: &'a Exposure<'a>,
    pub s: &'a Settings,
    pub progress: &'a Progress,
    pub band: Option<usize>,
}

impl ExposurePlan<'_> {
    pub fn render(
        &self,
        target: &mut Detector,
        independent: impl Fn(usize) -> Stokes + Sync,
        field: impl Fn(usize) -> C + Sync + Send,
    ) -> Result<(), String> {
        let beam = self.beam;
        let mask = beam
            .mask
            .fixed(beam.pupil()?, beam.image_mask, beam.cancel)?;
        let mut light = self.s.ensemble(&mask, None, beam.cancel).photograph(
            beam.grid,
            beam.layout,
            beam.upright,
            independent,
            || self.progress.advance(),
        )?;
        drop(mask);
        if self.s.coherence() > 0. {
            self.add_directions(&mut light, field)?;
        }
        target.noise.push((beam.grid.nm(), light.relative_error()));
        for (rgb, &sigma) in target.sigma.iter_mut().zip(&light.error) {
            store(rgb, self.band, sigma as f32);
        }
        let output = light.into_output()?;
        target.warnings.extend(output.warnings);
        if !target.pixels.is_empty() {
            target.record(self.s.polarized, self.band, output.states);
        } else {
            let gain = if self.s.input == Input::Emitter && self.s.polarized.analyze {
                0.5
            } else {
                1.
            };
            for (rgb, state) in target.rgb.iter_mut().zip(output.states) {
                store(rgb, self.band, gain * state[0]);
            }
        }
        Ok(())
    }

    fn add_directions(
        &self,
        light: &mut Estimate,
        field: impl Fn(usize) -> C + Sync + Send,
    ) -> Result<(), String> {
        let s = self.s;
        let share = s.coherence();
        light.scale(1. - share);
        let advance = || self.progress.advance();
        if s.jones_relay() {
            let mut launch = s.launch();
            launch.share = 1.;
            let angular = self.beam.jones_modes(
                s.illumination,
                launch,
                s.polarized.pupil,
                s.patch,
                field,
                advance,
            )?;
            light.warnings.extend(angular.warnings);
            for (dst, pixel) in light.detector.iter_mut().zip(angular.states) {
                for (v, x) in dst.iter_mut().zip(pixel) {
                    *v += share * f64::from(x);
                }
            }
        } else {
            let angular = self
                .beam
                .illuminated(s.illumination, 1., s.patch, field, advance)?;
            light.warnings.extend(angular.warnings);
            for (dst, pixel) in light.detector.iter_mut().zip(angular.values) {
                dst[0] += share * f64::from(pixel);
            }
        }
        Ok(())
    }
}
