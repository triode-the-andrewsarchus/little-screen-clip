//! Sample the pupil more densely if changing pupil coordinates moves the
//! image. Estimate projected pixel size separately for each landing grid.
use super::super::super::plate::Budget;
use super::*;

impl Target<'_> {
    fn pilot(&self, obj: V, pupil: V, nm: f64) -> Vec<Landing> {
        if self.general {
            self.pilot_routes(obj, pupil, nm)
        } else {
            self.point(obj, pupil, 0., nm).into_iter().collect()
        }
    }

    pub(super) fn refine(mut self, budget: Budget, single: Option<f64>) -> Self {
        let mut angle = 0f64;
        let mut dispersion = 0f64;
        let broadband =
            single.is_none() && (self.spectral || self.camera.settings.spectrum.bands > 3);
        for pos in [
            V::zeros(),
            V::new(0.75, 0.),
            V::new(0., -0.75),
            V::new(0.75, 0.75),
            V::new(-0.75, 0.75),
        ] {
            let obj = pos * self.camera.source.half;
            let nm = single.unwrap_or(550.);
            let center = self.pilot(obj, V::zeros(), nm);
            for pupil in [V::new(0.8, 0.), V::new(0., -0.8)] {
                angle = angle.max(motion(&center, &self.pilot(obj, pupil, nm)));
            }
            if broadband {
                for wave in [440., 550., 640.] {
                    dispersion = dispersion.max(motion(
                        &self.pilot(obj, V::zeros(), wave),
                        &self.pilot(obj, V::zeros(), wave + 10.),
                    ));
                }
            }
        }
        self.rays *= (angle.ceil() as usize).clamp(1, budget.angular);
        // Each sample carries both a wavelength and a pupil coordinate.
        // Keep the joint sample count bounded even for highly dispersive glass.
        if dispersion > 1. {
            let wanted = 40 * budget.divisions(dispersion) + 1;
            self.rays = self.rays.max(wanted.min(128 * budget.angular));
            self.refined_bands = wanted.min(self.rays);
        }
        self
    }
}

fn motion(a: &[Landing], b: &[Landing]) -> f64 {
    if a.len() != b.len() {
        return 4.;
    }
    a.iter()
        .zip(b)
        .map(|(a, b)| (a.x - b.x).hypot(a.y - b.y) as f64)
        .fold(0., f64::max)
}
