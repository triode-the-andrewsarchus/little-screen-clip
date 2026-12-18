//! Lossless dielectric stacks. Tangential electric-field convention for
//! characteristic admittance, with power-normalized transmitted amplitudes.
use super::{
    super::{
        controls::{reset_drag, reset_field},
        fresnel::Coefficients,
    },
    plots::{AQUA, Chart, GOLD},
};
use egui::Ui;
use num_complex::Complex64 as C;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(in super::super) struct Stack {
    count: usize,
    layers: [[f64; 2]; 6],
}
impl Default for Stack {
    fn default() -> Self {
        Self {
            count: 0,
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
impl Stack {
    pub(super) fn coated(&self) -> bool {
        self.count > 0
    }
    pub fn valid(&self) -> bool {
        self.count <= 6
            && self
                .layers
                .iter()
                .all(|[n, d]| (1.0..=4.).contains(n) && (0.0..=5000.).contains(d))
    }
    pub fn controls(&mut self, ui: &mut Ui, n: f64) -> bool {
        let mut apply_all = false;
        let def = Self::default();
        ui.strong("Exterior coatings");
        ui.horizontal_wrapped(|ui| {
            for (count, name) in [(0, "Bare"), (1, "MgF₂"), (2, "Two layers")] {
                let active_preset =
                    self.count == count && self.layers[..count] == def.layers[..count];
                if ui.selectable_label(active_preset, name).clicked() {
                    *self = Self { count, ..def };
                }
            }
            if ui
                .button("Apply to all glass")
                .on_hover_text(
                    "Copy this stack to all isotropic glass surfaces, including gradient glass",
                )
                .clicked()
            {
                apply_all = true;
            }
        });
        ui.horizontal(|ui| {
            reset_drag(ui, "Layers from air", &mut self.count, def.count, |v| {
                v.range(0..=6)
            });
        });
        for (i, l) in self.layers[..self.count].iter_mut().enumerate() {
            ui.horizontal(|ui| {
                reset_drag(
                    ui,
                    &format!("{}   n", i + 1),
                    &mut l[0],
                    def.layers[i][0],
                    |v| v.speed(0.001).range(1.0..=4.).fixed_decimals(3),
                );
                reset_drag(ui, "d", &mut l[1], def.layers[i][1], |v| {
                    v.speed(0.25).range(0.0..=5000.).suffix(" nm")
                });
            });
        }
        let id = ui.make_persistent_id("film-angle");
        let mut deg = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(0.);
        reset_field(ui, "Incidence", &mut deg, 0., 0.0..=85., "°", 0.5);
        ui.data_mut(|d| d.insert_temp(id, deg));
        let spectrum: Vec<_> = (0..=80)
            .map(|i| self.coeffs(1., n, deg.to_radians().cos(), 380. + 5. * i as f64, true))
            .collect();
        let line = |i: usize| spectrum.iter().map(|v| 100. * v[i].norm_sqr()).collect();
        let _ = Chart {
            title: "Reflection % · s / p",
            x: "nm",
            range: [380., 780.],
            cursor: None,
            lines: vec![(AQUA, "s-pol", line(0)), (GOLD, "p-pol", line(1))],
        }
        .draw(ui, 156.);
        ui.weak("Flat witness at the primary glass index. Section and full field coat both exterior faces.");
        apply_all
    }
    pub fn coeffs(&self, a: f64, b: f64, cos: f64, nm: f64, reflect: bool) -> [C; 2] {
        let c = self.amplitudes([a, b], cos, nm);
        if reflect { c.r } else { c.t }
    }

    pub fn amplitudes(&self, [a, b]: [f64; 2], cos: f64, nm: f64) -> Coefficients {
        let bare = Coefficients::bare([a, b], cos);
        if self.count == 0 || cos <= 1e-12 {
            return bare;
        }
        let transverse = a * a * (1. - cos * cos);
        let cosine = |n: f64| C::new(1. - transverse / (n * n), 0.).sqrt();
        let mut product = [(C::from(1.), C::default(), C::default(), C::from(1.)); 2];
        for i in 0..self.count {
            let [n, d] = self.layers[if a > 1. { self.count - 1 - i } else { i }];
            let c = cosine(n);
            let k = TAU * n * d / nm;
            let phase = c * k;
            let x = phase.cos();
            // Keep sin(k cos θ) / cos θ finite at the layer's critical angle.
            let y = -C::i()
                * if c.norm_sqr() < 1e-24 {
                    C::from(k)
                } else {
                    phase.sin() / c
                };
            for (m, (lo, hi)) in product
                .iter_mut()
                .zip([(y / n, y * c * c * n), (y * c * c / n, y * n)])
            {
                let (u, v, w, z) = *m;
                *m = (
                    u * x + v * hi,
                    u * lo + v * x,
                    w * x + z * hi,
                    w * lo + z * x,
                );
            }
        }
        let ct = cosine(b);
        let flux = 2. * (a * b * cos * ct.re).sqrt();
        let mut result = bare;
        // Clear admittance denominators analytically, including at ct = 0.
        for (i, (u, v, w, z)) in product.into_iter().enumerate() {
            let (left, right) = if i == 0 {
                (a * cos * (u + v * b * ct), w + z * b * ct)
            } else {
                (a * (u * ct + v * b), cos * (w * ct + z * b))
            };
            let den = left + right;
            result.r[i] = (left - right) / den * if i == 0 { 1. } else { -1. };
            result.t[i] = if bare.cos_t.is_some() {
                flux / den
            } else {
                C::default()
            };
        }
        result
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
