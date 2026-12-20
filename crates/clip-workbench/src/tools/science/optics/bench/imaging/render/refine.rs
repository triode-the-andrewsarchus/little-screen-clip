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
        for pos in [V::zeros(), V::new(0.6, 0.), V::new(0., -0.6)] {
            let obj = pos * self.camera.source.half;
            let nm = single.unwrap_or(550.);
            let center = self.pilot(obj, V::zeros(), nm);
            for pupil in [V::new(0.7, 0.), V::new(0., -0.7)] {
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
        self.spatial = budget.spatial;
        self.rays *= (angle.ceil() as usize).clamp(1, budget.angular);
        // Each sample carries both a wavelength and a pupil coordinate.
        // Keep the joint sample count bounded even for highly dispersive glass.
        if dispersion > 1. {
            let wanted = 40 * budget.divisions(dispersion) + 1;
            self.rays = self.rays.max(wanted.min(64 * budget.angular));
            self.refined_bands = wanted.min(self.rays);
        }
        self
    }

    pub(super) fn subdivisions(&self, grids: &[Vec<Landing>]) -> usize {
        if self.spatial == 1 {
            return 1;
        }
        let side = self.grid + 1;
        let mut scale = 1f32;
        for grid in grids {
            for (i, p) in grid.iter().enumerate().filter(|(_, p)| p.valid > 0.) {
                if i % side != 0 {
                    scale = scale.max(stretch(p, &grid[i - 1], self.width, self.grid));
                }
                if i >= side {
                    scale = scale.max(stretch(p, &grid[i - side], self.height, self.grid));
                }
            }
        }
        // Ignore roundoff at unit magnification.
        ((scale - 0.01).ceil() as usize).clamp(1, self.spatial)
    }
}

fn stretch(a: &Landing, b: &Landing, pixels: usize, grid: usize) -> f32 {
    if b.valid == 0. {
        return 0.;
    }
    (a.x - b.x).hypot(a.y - b.y) * grid as f32 / pixels as f32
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
