//! Estimate detector motion before allocating wavelength and angular samples.
//! The same pilot rays are used during detector replay.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in super::super) struct Budget {
    /// Maximum subdivisions of a 10 nm interval.
    pub spectral: usize,
    pub spatial: usize,
    pub angular: usize,
}

impl Budget {
    pub const FAST: Self = Self {
        spectral: 4,
        spatial: 1,
        angular: 1,
    };
    pub const HIGH: Self = Self {
        spectral: 20,
        spatial: 2,
        angular: 2,
    };
    pub const REFERENCE: Self = Self {
        spectral: 40,
        spatial: 4,
        angular: 4,
    };

    pub fn divisions(self, motion: f64) -> usize {
        [1, 2, 4, 10, 20, 40]
            .into_iter()
            .find(|&n| n as f64 >= motion || n >= self.spectral)
            .unwrap_or(40)
    }
}

impl Quality {
    pub(in super::super) fn sampling(self) -> Option<Budget> {
        match self {
            Self::Render(_, budget) => Some(budget),
            _ => None,
        }
    }
}

fn hits(setup: Setup<'_>, row: f64, angle: f64, nm: f64) -> Vec<f64> {
    let part = setup.source;
    let ray = match part.emission {
        Emission::Photo => part.photo_ray(row, angle * part.photo_slope()),
        Emission::Point => part.launch(angle),
        _ => part.launch(row),
    };
    let mut path = Path::launch(part, ray, row, nm);
    path.mode = part.limits.image;
    let mut positions = Vec::new();
    propagate(
        setup.scene,
        path,
        nm,
        |_, _, _| {},
        |end, _| {
            if let End::Plate(y) = end {
                positions.push(y);
            }
        },
    );
    positions.sort_by(f64::total_cmp);
    positions
}

fn shift(a: &[f64], b: &[f64]) -> f64 {
    if a.len() != b.len() {
        return 2.;
    }
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0., f64::max)
}

impl Setup<'_> {
    pub(super) fn refine(mut self, quality: Quality, height: usize) -> Self {
        let Some(budget) = quality.sampling() else {
            return self;
        };
        let px = height as f64 * 0.5;
        let mut dispersion = 0f64;
        let mut spread = 0f64;
        let nm = self.single.unwrap_or(550.);
        for row in [-0.85, -0.45, 0., 0.45, 0.85] {
            let mid = hits(self, row, 0., nm);
            for a in [-0.75, -0.35, 0.35, 0.75] {
                spread = spread.max(shift(&mid, &hits(self, row, a, nm)) * px);
            }
            if self.spectral && self.single.is_none() {
                for wave in [420., 480., 550., 620., 680.] {
                    let lo = hits(self, row, 0., wave);
                    let hi = hits(self, row, 0., wave + 10.);
                    dispersion = dispersion.max(px * shift(&lo, &hi));
                }
            }
        }
        let old = self.samples;
        self.divisions = budget.divisions(dispersion);
        self.strata = 8 * budget.spatial;
        match self.source.emission {
            Emission::Photo | Emission::Point => {
                let factor = (spread.ceil() as usize).clamp(1, budget.angular);
                self.samples = (old * factor).max(self.strata);
            }
            Emission::Collimated => self.samples = old.max(budget.spatial),
            Emission::SingleRay => {}
        }
        if self.source.is_photo_source() {
            // Round up to a complete cycle of both grids, including custom
            // three-way spatial sampling (24 rows per cycle).
            let mut cycle = self.strata;
            while !cycle.is_multiple_of(self.divisions) {
                cycle += self.strata;
            }
            self.samples = self.samples.div_ceil(cycle) * cycle;
        }
        self.gain *= old as f32 / self.samples as f32;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{presets, spectrum};
    use super::*;

    #[test]
    fn refined_response_preserves_flat_white_and_luminance() {
        for n in [1, 2, 4, 10, 20, 40] {
            let bands = spectrum::resolved_bands(n);
            for c in 0..3 {
                assert!((bands.iter().map(|b| f64::from(b.rgb[c])).sum::<f64>() - 1.).abs() < 1e-6);
            }
            assert!((bands.iter().map(|b| b.lum).sum::<f64>() - 3.).abs() < 1e-9);
        }
    }

    #[test]
    fn rain_lamp_converges_to_quarter_nm_reference() {
        let project = presets::make(presets::IMAGE_FX, 0);
        let scene = &project.scene;
        let lamp = scene
            .iter()
            .find(|p| p.kind == Kind::Source && p.light.spectral)
            .unwrap();
        let progress = Progress::default();
        let mut setup = Setup {
            scene,
            source: lamp,
            offset: 0,
            qmc_base: None,
            samples: 4,
            gain: 1.,
            spectral: true,
            single: None,
            progress: &progress,
            divisions: 1,
            strata: 8,
        };
        let photo = scene.iter().find(|p| p.is_photo_source()).unwrap();
        let custom = Budget {
            spatial: 3,
            ..Budget::HIGH
        };
        let mixed = Setup {
            source: photo,
            samples: 256,
            ..setup
        };
        let adaptive = mixed.refine(Quality::Render(384, custom), 384);
        assert_eq!(adaptive.samples % 24, 0);
        assert_eq!(adaptive.samples % adaptive.divisions, 0);
        assert!((adaptive.samples as f32 * adaptive.gain - 256.).abs() < 1e-4);
        let height = 384;
        setup = setup.refine(Quality::Render(384, Budget::HIGH), height);
        assert!(setup.divisions >= 4);
        let render = |divisions| {
            let mut film = Film::new_white(height);
            film.project(Setup { divisions, ..setup }, &false.into())
                .unwrap();
            film.out
        };
        let reference = render(40);
        let error = |frame: Vec<Energy>| {
            frame
                .iter()
                .zip(&reference)
                .flat_map(|(a, b)| (0..3).map(move |c| (a[c] - b[c]).powi(2)))
                .sum::<f32>()
                .sqrt()
        };
        let coarse = error(render(1));
        let refined = error(render(setup.divisions));
        eprintln!(
            "Rain lamp L2 error {coarse} -> {refined} at {} subdivisions",
            setup.divisions
        );
        assert!(coarse > 0. && refined < coarse * 0.25);
    }
}
