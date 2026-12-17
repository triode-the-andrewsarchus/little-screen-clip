//! Broad estimates for unresolved vibration. The actual removed metal,
//! deformation and prestress already appear in the two energy forms.
//! None of these coefficients can split or retune an explicit oscillator.
use super::{Family, Sheet, blank::Trial};

const CENTERS: [f64; 4] = [2500., 4500., 7500., 11500.];

/// Count *partners*, not just families, in overlapping log-frequency
/// bands. These are estimates of modal occupancy before the Ritz update,
/// not extra resonators. The unrepresented fraction scales wash power.
pub(super) fn population(trials: &[Trial]) -> [f64; 4] {
    CENTERS.map(|center| {
        trials
            .iter()
            .map(|m| {
                let distance = (m.hz() / center).log2() / 0.49;
                let count = if m.order == 0 { 1. } else { 2. };
                count / (1. + distance.powi(4))
            })
            .sum()
    })
}

pub struct Finish {
    /// Relative to an effects crash with ~10% of its surface open.
    pub vents: f32,
    /// Dense fields of small holes also vent short waves. One or two
    /// large slots with the same area do not have that effect.
    pub fine: f32,
    /// Likelihood of meeting an interior free edge across a typical
    /// broad bending-wave path. Bounded, even for a few thousand holes.
    pub scatter: f32,
    /// Strength of the local free-edge reflections, excluding fine bores.
    pub coarse: f32,
    pub work: f32,
    pub speed: f32,
    remainder: [f32; 4],
}

impl Finish {
    pub(super) fn new(
        sheet: &Sheet,
        all: [f64; 4],
        kept: &[Trial],
        families: impl Iterator<Item = Family>,
    ) -> Self {
        let radius = sheet.radius_mm;
        let area = sheet.outline.area();
        let holes = sheet.open();
        let perimeter = sheet.cuts.iter().map(|c| c.bore.perimeter()).sum::<f32>();
        // A random path of length L crosses on average 2LP/(pi A)
        // boundaries. L ~ 1.1 R is a characteristic chord, not a
        // prediction of a particular ray. Count only the cut edges.
        let scatter = 1. - (-2.2 * perimeter / (std::f32::consts::PI * area)).exp();
        let fine_area: f32 = sheet
            .cuts
            .iter()
            .map(|c| {
                let fraction = (2. - c.bore.extent() / 0.018).clamp(0., 1.);
                fraction * c.bore.area()
            })
            .sum();
        let large_area = (sheet.removed - fine_area).max(0.) / area;
        let coarse = (1.8 * large_area / (0.08 + large_area)).min(1.);
        let fine = (fine_area / (0.27 * area)).min(1.);
        let vents = (1.8 * holes / (0.08 + holes)) * (1. - fine) + 2.5 * fine;
        // Nominal worked area weighted by relief. Overlapping blows
        // saturate rather than making a single painted spot dominate.
        let worked: f32 = sheet
            .marks
            .iter()
            .map(|m| std::f32::consts::PI * (m.diameter_mm / (2. * radius)).powi(2) * m.depth_mm)
            .sum();
        let work = 1. - (-worked / (0.1 * area)).exp();
        let playing = population(kept);
        let remainder = std::array::from_fn(|i| {
            (1. - playing[i] / all[i].max(1e-12)).clamp(0., 1.).sqrt() as f32
        });
        // The group velocity of flexural waves scales as the square
        // root of the flexural frequency scale. Use the mean log shift
        // of the actual bow modes, not another count-based pitch offset.
        let mut sum = 0.;
        let mut n = 0;
        for (f, t) in families.zip(kept) {
            if (600. ..10_000.).contains(&t.hz()) {
                sum += (f64::from(f.hz) / t.hz()).ln();
                n += 1;
            }
        }
        let speed = (0.5 * sum / f64::from(n.max(1))).exp().clamp(0.5, 1.5) as f32;
        Self {
            vents,
            fine,
            scatter,
            coarse,
            work,
            speed,
            remainder,
        }
    }

    pub fn unresolved(&self, hz: f32) -> f32 {
        let hz = f64::from(hz);
        for i in 1..CENTERS.len() {
            if hz < CENTERS[i] {
                let t =
                    ((hz - CENTERS[i - 1]) / (CENTERS[i] - CENTERS[i - 1])).clamp(0., 1.) as f32;
                return self.remainder[i - 1] * (1. - t) + self.remainder[i] * t;
            }
        }
        self.remainder[3]
    }
}
