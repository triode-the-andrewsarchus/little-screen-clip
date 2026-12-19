//! Isotropic single-scattering GGX. Sample a visible facet (Heitz, 2018)
//! and apply the outgoing Smith masking term. Missing multiple scattering
//! is a loss. The section projects the visible slopes onto its drawing plane.
mod dispersion;
mod editor;
pub(super) use clip_optics::fresnel::dispersion::Medium;
pub(super) use dispersion::Spectra;
pub(super) use editor::constants;
mod scatter;
use super::{Part, branch::random, fresnel::Coefficients, lens::Vec3};
use num_complex::Complex64 as C;
pub(super) use scatter::Distribution;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Finish {
    pub roughness: f64,
    pub project_splitter: bool,
    pub distribution: Distribution,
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
            project_splitter: false,
            distribution: Distribution::Fan,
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
            ui.weak("S follows projected bench Z at the entrance.");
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
    }
    pub fn bands(&mut self, ui: &mut egui::Ui) {
        if self.metal {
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

    pub fn facet(self, dir: Vec3, normal: Vec3, sample: f64, depth: usize, section: bool) -> Vec3 {
        if self.roughness == 0. {
            return normal;
        }
        let u = [1, 2].map(|dimension| random(sample, depth, dimension));
        let mut m = clip_optics::microfacet::Ggx(self.roughness).visible(dir, normal, u);
        if section {
            m.z = 0.;
            return m.try_normalize(1e-12).unwrap_or(normal);
        }
        m
    }
}
