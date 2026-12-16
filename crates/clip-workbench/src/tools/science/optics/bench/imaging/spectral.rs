//! Broad-band RGB reconstruction. Each input channel is a separate band
//! with its own normalized response, so a clear path preserves linear RGB.
use super::super::{controls::reset_field, plate::RGB, view};
use egui::{Color32, Rect, Sense, Shape, Ui, vec2};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(in super::super) struct Spectrum {
    pub bands: usize,
    pub kelvin: f64,
}
impl Default for Spectrum {
    fn default() -> Self {
        Self {
            bands: 3,
            kelvin: 0.,
        }
    }
}
impl Spectrum {
    pub fn valid(self) -> bool {
        matches!(self.bands, 3 | 9 | 31 | 81)
            && (self.kelvin == 0. || (1500.0..=15000.).contains(&self.kelvin))
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.strong("Wavelengths");
        ui.horizontal(|ui| {
            for n in [3, 9, 31, 81] {
                ui.selectable_value(&mut self.bands, n, n.to_string());
            }
        });
        ui.weak("3 uses RGB lines. Wider sets sample 380–780 nm.");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.kelvin, 0., "As shot");
            ui.selectable_value(&mut self.kelvin, 2856., "Tungsten");
            ui.selectable_value(&mut self.kelvin, 6500., "Daylight");
        });
        if self.kelvin > 0. {
            reset_field(
                ui,
                "Blackbody",
                &mut self.kelvin,
                6500.,
                1500.0..=15000.,
                " K",
                10.,
            );
        }
        ui.weak("RGB is an estimate of the original spectrum. Illumination is relative to 6500 K.");
        ui.separator();
    }
    fn lamp(self, nm: f64) -> f64 {
        if self.kelvin == 0. {
            return 1.;
        }
        let ratio = |x: f64| {
            (1.4387769e7 / (x * 6500.)).exp_m1() / (1.4387769e7 / (x * self.kelvin)).exp_m1()
        };
        ratio(nm) / ratio(550.)
    }
    pub fn samples(self, c: usize, single: Option<f64>, budget: usize) -> Vec<(f64, f64)> {
        if single.is_some() || self.bands == 3 {
            let nm = single.unwrap_or(RGB[c]);
            return vec![(nm, self.lamp(nm)); budget];
        }
        let (center, width) = [(610., 46.), (542., 35.), (460., 29.)][c];
        let mut weights: Vec<_> = (0..self.bands)
            .map(|i| {
                let nm = 380. + 400. * i as f64 / (self.bands - 1) as f64;
                let w = (-0.5 * ((nm - center) / width).powi(2)).exp();
                (nm, w)
            })
            .collect();
        let sum = weights.iter().map(|b| b.1).sum::<f64>();
        let mut counts = vec![1; self.bands];
        let n = budget.max(self.bands);
        for _ in self.bands..n {
            let i = (0..self.bands)
                .max_by(|&a, &b| {
                    (weights[a].1 / counts[a] as f64).total_cmp(&(weights[b].1 / counts[b] as f64))
                })
                .unwrap();
            counts[i] += 1;
        }
        let mut rays = Vec::with_capacity(n);
        for ((nm, w), count) in weights.drain(..).zip(counts) {
            let gain = w * n as f64 * self.lamp(nm) / (sum * count as f64);
            rays.extend(std::iter::repeat_n((nm, gain), count));
        }
        // Break the link between wavelength, pupil radius and azimuth.
        use rand::{SeedableRng, rngs::StdRng, seq::SliceRandom};
        rays.shuffle(&mut StdRng::seed_from_u64(42));
        rays
    }
}
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub(in super::super) struct Curve(pub [f64; 9]);
impl Default for Curve {
    fn default() -> Self {
        Self([1.; 9])
    }
}
impl Curve {
    pub fn at(&self, nm: f64) -> f64 {
        let t = ((nm - 380.) / 50.).clamp(0., 8.);
        let k = (t as usize).min(7);
        self.0[k] + (t - k as f64) * (self.0[k + 1] - self.0[k])
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Transmission");
            if ui.button("Clear").clicked() {
                *self = Self::default();
            }
        });
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 132.), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 5., view::plot_bg(ui));
        let graph = r.shrink(10.);
        if let Some(pt) = response.interact_pointer_pos() {
            let i = (((pt.x - graph.left()) / graph.width()).clamp(0., 1.) * 8.).round() as usize;
            self.0[i] = ((graph.bottom() - pt.y) / graph.height()).clamp(0., 1.) as f64;
        }
        for i in 0..80 {
            let t = i as f32 / 80.;
            let a = graph.left() + t * graph.width();
            let color: Color32 =
                egui::ecolor::Hsva::new(0.77 * (1. - t * 1.35).max(0.), 0.8, 0.85, 0.28).into();
            p.rect_filled(
                Rect::from_min_size(
                    egui::pos2(a, graph.top()),
                    vec2(graph.width() / 80. + 0.5, graph.height()),
                ),
                0.,
                color,
            );
        }
        let mut pts = vec![];
        for (i, v) in self.0.iter().enumerate() {
            let pt = graph.left_bottom()
                + vec2(graph.width() * i as f32 / 8., -graph.height() * *v as f32);
            pts.push(pt);
            p.circle_filled(pt, 3.5, ui.visuals().text_color());
        }
        p.add(Shape::line(pts, (1.5, ui.visuals().text_color())));
        if let Some(q) = response.hover_pos() {
            let i = (((q.x - graph.left()) / graph.width()).clamp(0., 1.) * 8.).round() as usize;
            response.on_hover_text(format!("{} nm   {:.1}%", 380 + i * 50, 100. * self.0[i]));
        }
        ui.weak("380 → 780 nm   ·   Drag points from 0 to 100%");
    }
}
