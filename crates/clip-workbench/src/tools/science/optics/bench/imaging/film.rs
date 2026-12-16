//! Lossless dielectric stacks. Tangential electric-field convention for
//! characteristic admittance, with power-normalized transmitted amplitudes.
use super::{
    super::{controls::reset_field, light::Stokes},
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
                .on_hover_text("Copy this coating stack to every refractive element")
                .clicked()
            {
                apply_all = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label("Layers from air");
            ui.add(egui::DragValue::new(&mut self.count).range(0..=6));
        });
        for (i, l) in self.layers[..self.count].iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("{}   n", i + 1));
                ui.add(
                    egui::DragValue::new(&mut l[0])
                        .speed(0.001)
                        .range(1.0..=4.)
                        .fixed_decimals(3),
                );
                ui.add(
                    egui::DragValue::new(&mut l[1])
                        .speed(0.25)
                        .range(0.0..=5000.)
                        .suffix(" nm"),
                );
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
        ui.weak("Flat witness at the primary glass index. Full field coats both exterior faces.");
        apply_all
    }
    pub fn coeffs(&self, a: f64, b: f64, cos: f64, nm: f64, reflect: bool) -> [C; 2] {
        let transverse = a * a * (1. - cos * cos);
        let cosine = |n: f64| C::new(1. - transverse / (n * n), 0.).sqrt();
        let mut product = [(C::new(1., 0.), C::default(), C::default(), C::new(1., 0.)); 2];
        for i in 0..self.count {
            let [n, d] = self.layers[if a > 1. { self.count - 1 - i } else { i }];
            let c = cosine(n);
            let phase = c * (TAU * n * d / nm);
            let (x, y) = (phase.cos(), C::i() * phase.sin());
            for (m, eta) in product.iter_mut().zip([c * n, n / c]) {
                let (u, v, w, z) = *m;
                *m = (
                    u * x + v * y * eta,
                    u * y / eta + v * x,
                    w * x + z * y * eta,
                    w * y / eta + z * x,
                );
            }
        }
        let ct = cosine(b);
        std::array::from_fn(|i| {
            let (ya, yb) = if i == 0 {
                (a * cos, b * ct)
            } else {
                (a / cos, b / ct)
            };
            let (u, v, w, z) = product[i];
            let left = ya * (u + v * yb);
            let right = w + z * yb;
            if reflect {
                (left - right) / (left + right)
            } else {
                2. * (ya * yb.re).sqrt() / (left + right)
            }
        })
    }
}
pub(super) fn apply(light: &mut Stokes, amplitude: [C; 2]) {
    let [s, p] = amplitude;
    light.diattenuate(s.norm_sqr(), p.norm_sqr(), (p * s.conj()).arg());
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
