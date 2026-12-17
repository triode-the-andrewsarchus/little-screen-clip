use super::{PI, Pt, TAU, noise, unit};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hammer {
    pub diameter_mm: f32,
    pub depth_mm: f32,
    /// Approximate peak in-plane compressive stress at a single impression.
    /// This is an independent estimate, not a material hardness measurement.
    pub stress_mpa: f32,
    /// Nominal hits per 100 square centimetres of the working annulus.
    pub density: f32,
    pub regularity: f32,
    pub clustering: f32,
    pub inner: f32,
    pub outer: f32,
    pub bias: f32,
    pub seed: u32,
}

impl Default for Hammer {
    fn default() -> Self {
        Self {
            diameter_mm: 12.,
            depth_mm: 0.12,
            stress_mpa: 32.,
            density: 0.,
            regularity: 0.45,
            clustering: 0.,
            inner: 0.28,
            outer: 0.96,
            bias: 0.,
            seed: 8943,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Impression {
    pub center: [f32; 2],
    pub diameter_mm: f32,
    pub depth_mm: f32,
    pub stress_mpa: f32,
}

fn reasonable(diam: f32, depth: f32, stress: f32) -> bool {
    (2.0..=48.).contains(&diam) && (0.0..=0.8).contains(&depth) && (0.0..=200.).contains(&stress)
}

impl Impression {
    pub(super) fn valid(self) -> bool {
        reasonable(self.diameter_mm, self.depth_mm, self.stress_mpa)
            && Pt::from(self.center).norm_squared() <= 1.00001
    }
}

impl Hammer {
    pub(super) fn valid(self) -> bool {
        reasonable(self.diameter_mm, self.depth_mm, self.stress_mpa)
            && (0.0..=120.).contains(&self.density)
            && [self.regularity, self.clustering, self.inner, self.outer]
                .iter()
                .all(|x| (0.0..=1.).contains(x))
            && self.outer >= self.inner
            && (-1.0..=1.).contains(&self.bias)
    }

    pub fn strike(self, center: Pt) -> Impression {
        Impression {
            center: center.into(),
            diameter_mm: self.diameter_mm,
            depth_mm: self.depth_mm,
            stress_mpa: self.stress_mpa,
        }
    }

    fn center(self, i: u16, n: u16) -> Pt {
        // Equal-area sunburst. Scatter coordinates in polar space so even
        // fully irregular work stays in the selected annulus.
        let k = 1. - self.regularity;
        let random = |j| 0.5 + 0.5 * noise(self.seed, i, j);
        let f = (f32::from(i) + 0.5) / f32::from(n);
        let u = (f + k * (random(0) - f)).powf(3_f32.powf(-self.bias));
        let radius = (self.inner.powi(2) + u * (self.outer.powi(2) - self.inner.powi(2))).sqrt();
        let angle = f32::from(i) * 2.3999631 + k * TAU * random(1);
        radius * unit(angle)
    }

    pub(super) fn marks(self, radius_mm: f32) -> impl Iterator<Item = Impression> {
        let area = PI * radius_mm.powi(2) * (self.outer.powi(2) - self.inner.powi(2));
        let n = (self.density * area / 10_000.).round().clamp(0., 3072.) as u16;
        (0..n).map(move |i| {
            let mut center = self.center(i, n);
            if noise(self.seed, i, 2) + 1. < 2. * self.clustering {
                let anchor = self.center(i / 7, n.div_ceil(7));
                let spread = self.diameter_mm / radius_mm;
                let local = anchor
                    + spread
                        * unit(f32::from(i % 7) * 2.3999631)
                        * (0.24 * f32::from(i % 7)).sqrt();
                center = local.try_normalize(1e-6).unwrap_or_else(Pt::x)
                    * local.norm().clamp(self.inner, self.outer);
            }
            let mut mark = self.strike(center);
            let strength = 1. + 0.32 * noise(self.seed, i, 3) * (1. - self.regularity);
            mark.depth_mm *= strength;
            mark.stress_mpa *= strength;
            mark
        })
    }
}
