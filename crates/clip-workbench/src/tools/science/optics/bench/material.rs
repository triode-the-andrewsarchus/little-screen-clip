//! Isotropic single-scattering GGX. Sample a visible facet (Heitz, 2018)
//! and apply the outgoing Smith masking term. Missing multiple scattering
//! is a loss. The section projects the visible slopes onto its drawing plane.
use super::{Part, branch::random, fresnel::Coefficients, lens::Vec3};
use num_complex::Complex64 as C;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Finish {
    pub roughness: f64,
    pub metal: bool,
    pub nk: [[f64; 2]; 3],
    pub depolarize: f64,
    pub diffuse_s: f64,
    pub diffuse_p: f64,
}

impl Default for Finish {
    fn default() -> Self {
        Self {
            roughness: 0.,
            metal: false,
            nk: [[1.4, 1.9], [0.55, 2.3], [0.2, 3.8]],
            depolarize: 0.75,
            diffuse_s: 1.,
            diffuse_p: 1.,
        }
    }
}
impl Finish {
    pub fn valid(self) -> bool {
        [
            self.roughness,
            self.depolarize,
            self.diffuse_s,
            self.diffuse_p,
        ]
        .into_iter()
        .all(|v| (0.0..=1.).contains(&v))
            && self
                .nk
                .iter()
                .all(|[n, k]| (0.01..=10.).contains(n) && (0.01..=20.).contains(k))
    }

    pub fn controls(&mut self, ui: &mut egui::Ui, mirror: bool, diffuser: bool) {
        if diffuser {
            ui.add(egui::Slider::new(&mut self.depolarize, 0.0..=1.).text("Depolarization"));
            ui.add(egui::Slider::new(&mut self.diffuse_s, 0.0..=1.).text("S throughput"));
            ui.add(egui::Slider::new(&mut self.diffuse_p, 0.0..=1.).text("P throughput"));
            return;
        }
        ui.add(egui::Slider::new(&mut self.roughness, 0.0..=1.).text("GGX roughness"));
        if self.roughness > 0. {
            ui.weak("One visible facet per sample. Masked rays are lost. Use more rays for rough surfaces.");
        }
        if mirror {
            ui.checkbox(&mut self.metal, "Conductor · complex index");
        }
        if mirror && self.metal {
            ui.weak("Opaque metal in air. Edit illustrative n + iκ values for your material.");
            for (nm, [n, k]) in [450, 550, 650].into_iter().zip(&mut self.nk) {
                ui.horizontal(|ui| {
                    ui.label(format!("{nm} nm"));
                    ui.add(
                        egui::DragValue::new(n)
                            .range(0.01..=10.)
                            .speed(0.01)
                            .prefix("n "),
                    );
                    ui.add(
                        egui::DragValue::new(k)
                            .range(0.01..=20.)
                            .speed(0.01)
                            .prefix("κ "),
                    );
                });
            }
        }
    }

    pub fn index(self, nm: f64) -> C {
        let x = ((nm - 450.) / 100.).clamp(0., 2.);
        let i = (x as usize).min(1);
        let sample = |[n, k]: [f64; 2]| C::new(n, k);
        sample(self.nk[i]) * (1. + i as f64 - x) + sample(self.nk[i + 1]) * (x - i as f64)
    }

    pub fn mirror(self, nm: f64, cos: f64) -> [C; 2] {
        if self.metal {
            Coefficients::conductor(self.index(nm), cos)
        } else {
            [C::from(-1.), C::from(1.)]
        }
    }

    pub fn masking(self, cos: f64) -> f64 {
        if cos <= 0. {
            return 0.;
        }
        2. * cos
            / (cos
                + (cos * cos + self.roughness.powi(2) * (1. - cos * cos))
                    .max(0.)
                    .sqrt())
    }

    pub fn facet(self, dir: Vec3, normal: Vec3, sample: f64, depth: usize, section: bool) -> Vec3 {
        let n = normal * dir.dot(&normal).signum();
        let alpha = self.roughness;
        if alpha == 0. {
            return n;
        }
        let c = dir.dot(&n);
        let x = (dir - n * c).try_normalize(1e-10).unwrap_or_else(|| {
            let anchor = if n.z.abs() < 0.9 {
                Vec3::z()
            } else {
                Vec3::y()
            };
            n.cross(&anchor).normalize()
        });
        let v = (x * (alpha * (1. - c * c).max(0.).sqrt()) + n * c).normalize();
        let t1 = n.cross(&x);
        let t2 = v.cross(&t1);
        let radius = random(sample, depth, 1).sqrt();
        let (sin, cos) = (std::f64::consts::TAU * random(sample, depth, 2)).sin_cos();
        let u = radius * cos;
        let s = 0.5 * (1. + v.dot(&n));
        let w = (1. - s) * (1. - u * u).sqrt() + s * radius * sin;
        let h = t1 * u + t2 * w + v * (1. - u * u - w * w).max(0.).sqrt();
        let mut m = h * alpha + n * ((1. - alpha) * h.dot(&n).max(0.));
        if section {
            m.z = 0.;
        }
        m.try_normalize(1e-12).unwrap_or(n)
    }
}

impl Part {
    pub fn diffuse_light(&self, light: &mut super::light::Stokes) {
        light.diattenuate(self.finish.diffuse_s, self.finish.diffuse_p, 0.);
        light.depolarize_partial(self.finish.depolarize);
        light.scale(self.diffuser_transmission);
    }
}
