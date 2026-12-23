//! Physical layers in air-to-substrate order. Older projects have only
//! thickness and real index. Missing extinction means lossless layers.
mod witness;
use super::{
    super::{
        Part,
        controls::{reset_drag, reset_field},
        fresnel::Coefficients,
    },
    plots::{AQUA, Chart, GOLD},
};
use clip_optics::fresnel::layers::{self, Layer, Response};
use egui::Ui;
use num_complex::Complex64 as C;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(in super::super) struct Stack {
    count: usize,
    layers: [[f64; 2]; 6],
    #[serde(default, skip_serializing_if = "transparent")]
    extinction: [f64; 6],
}
fn transparent(k: &[f64; 6]) -> bool {
    *k == [0.; 6]
}

impl Default for Stack {
    fn default() -> Self {
        Self {
            count: 0,
            extinction: [0.; 6],
            layers: [
                [1.38, 99.64],
                [1.7, 80.88],
                [1.44, 95.5],
                [2.05, 67.07],
                [1.44, 95.5],
                [2.05, 67.07],
            ],
        }
    }
}
impl Part {
    pub fn film_at(&self, nm: f64) -> Stack {
        self.film.at(self, nm)
    }
}

impl Stack {
    fn at(mut self, part: &Part, nm: f64) -> Self {
        for (i, curve) in part.spectra.layers[..self.count].iter().enumerate() {
            if let Some(curve) = curve {
                let z = curve.at(nm);
                self.layers[i][0] = z.re;
                self.extinction[i] = z.im;
            }
        }
        self
    }

    pub(in super::super) fn coated(&self) -> bool {
        self.count > 0
    }
    pub(in super::super) fn to_layers(&self) -> [Layer; 6] {
        std::array::from_fn(|i| {
            if i < self.count {
                let [n, thickness_nm] = self.layers[i];
                Layer {
                    index: C::new(n, self.extinction[i]),
                    thickness_nm,
                }
            } else {
                Layer::default()
            }
        })
    }
    pub fn valid(&self) -> bool {
        self.count <= 6
            && self.extinction.iter().all(|k| (0.0..=20.).contains(k))
            && self
                .layers
                .iter()
                .all(|[n, d]| (0.01..=10.).contains(n) && (0.0..=5000.).contains(d))
    }
    fn presets(&mut self, ui: &mut Ui, part: &mut Part, nm: f64) -> bool {
        let mut apply_all = false;
        let substrate = (!part.reflector()).then(|| {
            part.crystal
                .and_then(|c| c.mean_index(nm))
                .unwrap_or_else(|| part.ior(nm))
        });
        let curves = &mut part.spectra.layers;
        let def = Self::default();
        ui.horizontal_wrapped(|ui| {
            for (count, name) in [(0, "Bare"), (1, "MgF₂"), (2, "Two layers")] {
                let selected = curves[..count].iter().all(Option::is_none)
                    && self.count == count
                    && self.layers[..count] == def.layers[..count]
                    && self.extinction[..count] == def.extinction[..count];
                if ui.selectable_label(selected, name).clicked() {
                    *curves = Default::default();
                    *self = Self { count, ..def };
                }
            }
            if ui
                .button("Lossy film")
                .on_hover_text("Illustrative 19 nm film with n = 0.43 and κ = 3.2.")
                .clicked()
            {
                *curves = Default::default();
                *self = Self { count: 1, ..def };
                self.layers[0] = [0.43, 19.];
                self.extinction[0] = 3.2;
            }
            if let Some(n) = substrate {
                if ui
                    .button("Match λ/4")
                    .on_hover_text(format!(
                        "Cancel normal reflection at {nm:.1} nm on the primary glass."
                    ))
                    .clicked()
                {
                    *curves = Default::default();
                    *self = Self { count: 1, ..def };
                    self.layers[0] = [n.sqrt(), nm / (4. * n.sqrt())];
                }
                apply_all = ui
                    .button("Apply to all glass")
                    .on_hover_text(
                        "Copy this stack to all refractive surfaces, including gradient glass and crystals",
                    )
                    .clicked();
            }
        });
        apply_all
    }

    pub fn controls(&mut self, ui: &mut Ui, part: &mut Part, nm: f64) -> (bool, Option<f64>) {
        ui.strong("Exterior coatings");
        let apply = self.presets(ui, part, nm);
        let def = Self::default();
        ui.horizontal(|ui| {
            reset_drag(ui, "Layers from air", &mut self.count, 0, |v| {
                v.range(0..=6)
            });
        });
        if self.coated() {
            ui.weak("Real index n, extinction κ and thickness d. Zero κ is lossless.");
        }
        for (i, layer) in self.layers[..self.count].iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                use super::super::material::{Medium, constants};
                constants(ui, Medium::Film, &mut part.spectra.layers[i], nm);
                ui.horizontal_wrapped(|ui| {
                    if part.spectra.layers[i].is_some() {
                        ui.label(format!("Layer {}", i + 1));
                    } else {
                        reset_drag(
                            ui,
                            &format!("{}   n", i + 1),
                            &mut layer[0],
                            def.layers[i][0],
                            |v| v.speed(0.001).range(0.01..=10.).fixed_decimals(3),
                        );
                        reset_drag(ui, "κ", &mut self.extinction[i], 0., |v| {
                            v.speed(0.001).range(0.0..=20.).max_decimals(6)
                        });
                    }
                    reset_drag(ui, "d", &mut layer[1], def.layers[i][1], |v| {
                        v.speed(0.25).range(0.0..=5000.).suffix(" nm")
                    });
                })
            });
        }
        (apply, self.witness(ui, part, nm))
    }

    pub fn coeffs(&self, a: f64, b: f64, cos: f64, nm: f64, reflect: bool) -> [C; 2] {
        let c = self.amplitudes([a, b], cos, nm);
        if reflect { c.r } else { c.t }
    }

    pub fn amplitudes(&self, media: [f64; 2], cos: f64, nm: f64) -> Coefficients {
        if self.count == 0 {
            return Coefficients::bare(media, cos);
        }
        let [a, b] = media;
        self.response(a, C::from(b), cos, nm).ports
    }

    pub fn response(&self, a: f64, b: C, cos: f64, nm: f64) -> Response<6> {
        let layers = std::array::from_fn(|i| {
            let Some(j) = self.layer_index(i, a) else {
                return Layer::default();
            };
            let [n, thickness_nm] = self.layers[j];
            Layer {
                index: C::new(n, self.extinction[j]),
                thickness_nm,
            }
        });
        layers::solve(a, b, layers, cos, nm)
    }

    /// Incidence from glass sees the same physical films in reverse.
    pub fn layer_index(&self, i: usize, incident: f64) -> Option<usize> {
        if i >= self.count {
            return None;
        }
        Some(if incident > 1. { self.count - 1 - i } else { i })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quarter_wave_match_and_oblique_power_conservation() {
        let mut film = Stack::default();
        let bare = film.coeffs(1., 1.5, 1., 550., true);
        assert!((bare[0].norm_sqr() - 0.04).abs() < 1e-10);
        film.count = 1;
        let n = 1.5_f64.sqrt();
        film.layers[0] = [n, 550. / (4. * n)];
        assert!(film.coeffs(1., 1.5, 1., 550., true)[0].norm() < 1e-12);
        film.count = 5;
        for c in [0.1, 0.5, 0.9, 1.] {
            let r = film.coeffs(1., 1.5, c, 436., true);
            let t = film.coeffs(1., 1.5, c, 436., false);
            for i in 0..2 {
                assert!((r[i].norm_sqr() + t[i].norm_sqr() - 1.).abs() < 1e-8);
            }
        }
    }
}

#[cfg(test)]
mod gradient_tests {
    use super::super::super::{
        Kind::*,
        Part, V,
        branch::Mode,
        light::Stokes,
        trace::{self, End},
    };
    use super::super::{Settings, train::Train};
    use crate::tools::science::optics::bench::lens::Vec3;

    #[test]
    fn uniform_grin_matches_coated_slab_with_repeated_reflections_in_both_engines() {
        let mut scene = [
            Part::new(Source, 0.),
            Part::new(Slab, 35.),
            Part::new(Plate, 70.),
        ];
        let s = &mut scene[0];
        s.limits.threshold = 1e-10;
        s.limits.image = Mode::Enumerate;
        s.light.degree = 0.8;
        s.light.axis = 35.;
        s.light.ellipticity = 20.;
        let pane = &mut scene[1];
        pane.film.count = 2;
        pane.grin_delta = 0.;
        pane.thick = 8.;
        pane.angle = -8.;
        pane.light.tint = [224; 3];
        let run = |parts: &[Part]| {
            let nm = 540.;
            let (mut section, mut skew) = (Vec::new(), Vec::new());
            let source = &parts[0];
            let path = trace::Path::launch(source, source.launch(0.), 0., nm);
            trace::propagate(
                parts,
                path,
                nm,
                |_, _, _| {},
                |end, p| {
                    if matches!(end, End::Plate(_)) {
                        section.push((p.ray.p.y, p.light));
                    }
                },
            );
            let settings = Settings::default();
            let t = Train::open(parts, source, &parts[2], &settings);
            let mut ray = t.emit(V::zeros(), V::zeros(), 0.).unwrap();
            ray.direction = Vec3::new(1., 0.02, 0.05).normalize();
            t.arrivals(ray, nm, Stokes::emit(source, 0., nm), |a| skew.push(a.hit));
            (section, skew)
        };
        let (a, b) = run(&scene);
        scene[1].kind = Grin;
        let (c, d) = run(&scene);
        assert!(a.len() >= 2 && b.len() >= 2);
        assert_eq!((a.len(), b.len()), (c.len(), d.len()));
        for ((y, s), (z, t)) in a.into_iter().zip(c) {
            assert!((y - z).abs() < 1e-7);
            assert!(
                (s.i - t.i).abs() + (s.q - t.q).abs() + (s.u - t.u).abs() + (s.v - t.v).abs()
                    < 1e-8
            );
        }
        for (u, v) in b.into_iter().zip(d) {
            assert!((u.light.i - v.light.i).abs() < 1e-8 && (u.point - v.point).norm() < 1e-7);
        }
    }
}

#[cfg(test)]
mod absorbing;
