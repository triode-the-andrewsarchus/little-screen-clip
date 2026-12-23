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
            ui.horizontal(|ui| {
                let [r, g, b] = cct_swatch(self.kelvin);
                let (swatch, _) = ui.allocate_exact_size(vec2(18., 18.), Sense::hover());
                ui.painter()
                    .rect_filled(swatch, 3., Color32::from_rgb(r, g, b));
                reset_field(
                    ui,
                    "Blackbody",
                    &mut self.kelvin,
                    6500.,
                    1500.0..=15000.,
                    " K",
                    10.,
                );
            });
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

    pub fn sample_at(
        self,
        c: usize,
        single: Option<f64>,
        u: f64,
        effective_bands: usize,
    ) -> (f64, f64) {
        if single.is_some() || effective_bands <= 3 {
            let nm = single.unwrap_or(RGB[c]);
            return (nm, self.lamp(nm));
        }
        let (center, width) = [(610., 46.), (542., 35.), (460., 29.)][c];
        let bands = effective_bands.max(4);
        let weights: Vec<(f64, f64)> = (0..bands)
            .map(|i| {
                let nm = 380. + 400. * i as f64 / (bands - 1) as f64;
                let w = (-0.5 * ((nm - center) / width).powi(2)).exp();
                (nm, w)
            })
            .collect();
        let sum: f64 = weights.iter().map(|b| b.1).sum();
        let mut target = u.clamp(0., 1. - 1e-12) * sum;
        for &(nm, w) in &weights {
            target -= w;
            if target <= 0. {
                return (nm, self.lamp(nm));
            }
        }
        let last = weights.last().unwrap().0;
        (last, self.lamp(last))
    }

    pub fn samples(self, c: usize, single: Option<f64>, budget: usize) -> Vec<(f64, f64)> {
        if single.is_some() || self.bands == 3 {
            let nm = single.unwrap_or(RGB[c]);
            return vec![(nm, self.lamp(nm)); budget];
        }
        let (center, width) = [(610., 46.), (542., 35.), (460., 29.)][c];
        if budget == 0 {
            return Vec::new();
        }
        let bands = self.bands.min(budget);
        let n = budget;
        let mut weights: Vec<_> = (0..bands)
            .map(|i| {
                let t = if budget < self.bands {
                    (i as f64 + 0.5) / bands as f64
                } else {
                    i as f64 / (bands - 1) as f64
                };
                let nm = 380. + 400. * t;
                let w = (-0.5 * ((nm - center) / width).powi(2)).exp();
                (nm, w)
            })
            .collect();
        let sum = weights.iter().map(|b| b.1).sum::<f64>();
        let mut counts = vec![1; bands];

        for _ in bands..n {
            let i = (0..bands)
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
pub(super) fn interpolate_bins(
    bins: &mut [f64; 9],
    prev: Option<(usize, f64)>,
    curr: (usize, f64),
) {
    let (ci, cv) = (curr.0.min(8), curr.1.clamp(0., 1.));
    let Some((pi, pv)) = prev else {
        bins[ci] = cv;
        return;
    };
    let (pi, pv) = (pi.min(8), pv.clamp(0., 1.));
    if pi == ci {
        bins[ci] = cv;
        return;
    }
    let span = pi.abs_diff(ci) as f64;
    let lo = pi.min(ci);
    let hi = pi.max(ci);
    for (k, slot) in bins.iter_mut().enumerate().take(hi + 1).skip(lo) {
        let t = k.abs_diff(pi) as f64 / span;
        *slot = pv + t * (cv - pv);
    }
}

fn cct_swatch(kelvin: f64) -> [u8; 3] {
    let t = (kelvin / 100.).clamp(15., 150.);
    let r = if t <= 66. {
        255.
    } else {
        329.698727446 * (t - 60.).powf(-0.1332047592)
    };
    let g = if t <= 66. {
        99.4708025861 * t.ln() - 161.1195681661
    } else {
        288.1221695283 * (t - 60.).powf(-0.0755148492)
    };
    let b = if t >= 66. {
        255.
    } else if t <= 19. {
        0.
    } else {
        138.5177312231 * (t - 10.).ln() - 305.0447927307
    };
    [
        r.clamp(0., 255.) as u8,
        g.clamp(0., 255.) as u8,
        b.clamp(0., 255.) as u8,
    ]
}

const CURVE_PRESETS: &[(&str, [f64; 9])] = &[
    ("Flat", [1.0; 9]),
    ("Warm", [0.2, 0.3, 0.45, 0.65, 0.8, 0.92, 1.0, 1.0, 1.0]),
    ("Cool", [1.0, 1.0, 0.95, 0.85, 0.7, 0.5, 0.35, 0.25, 0.2]),
    (
        "Bandpass 550",
        [0.05, 0.1, 0.3, 0.85, 1.0, 0.7, 0.2, 0.05, 0.05],
    ),
    ("IR cut", [1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.85, 0.25, 0.05]),
];

impl Curve {
    pub fn at(&self, nm: f64) -> f64 {
        let t = ((nm - 380.) / 50.).clamp(0., 8.);
        let k = (t as usize).min(7);
        self.0[k] + (t - k as f64) * (self.0[k + 1] - self.0[k])
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Transmission");
            if ui.button("Clear").clicked() {
                *self = Self::default();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for &(name, bins) in CURVE_PRESETS {
                if ui.selectable_label(self.0 == bins, name).clicked() {
                    self.0 = bins;
                }
            }
        });
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 144.), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 5., view::plot_bg(ui));
        let graph = Rect::from_min_max(r.min + vec2(30., 10.), r.max - vec2(10., 22.));
        let drag_id = ui.make_persistent_id("spectral_drag_prev");
        let prev = if response.dragged() {
            ui.data(|d| d.get_temp::<(usize, f64)>(drag_id))
        } else {
            None
        };
        if let Some(pt) = response.interact_pointer_pos() {
            let i = (((pt.x - graph.left()) / graph.width()).clamp(0., 1.) * 8.).round() as usize;
            let val = ((graph.bottom() - pt.y) / graph.height()).clamp(0., 1.) as f64;
            interpolate_bins(&mut self.0, prev, (i, val));
            if response.dragged() || response.clicked() {
                ui.data_mut(|d| d.insert_temp(drag_id, (i, val)));
            }
        } else {
            ui.data_mut(|d| d.remove::<(usize, f64)>(drag_id));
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
        let grid = view::plot_grid(ui);
        let tick_color = ui.visuals().weak_text_color();
        for (frac, label) in [(0., "0"), (0.5, "50"), (1., "100")] {
            let y = graph.bottom() - graph.height() * frac;
            p.hline(graph.x_range(), y, (1., grid));
            p.text(
                egui::pos2(graph.left() - 4., y),
                egui::Align2::RIGHT_CENTER,
                label,
                egui::FontId::monospace(9.5),
                tick_color,
            );
        }
        for nm in [380, 500, 600, 700, 780] {
            let x = graph.left() + graph.width() * (nm - 380) as f32 / 400.;
            p.vline(x, graph.y_range(), (1., grid));
            p.text(
                egui::pos2(x, graph.bottom() + 4.),
                egui::Align2::CENTER_TOP,
                format!("{nm}"),
                egui::FontId::monospace(9.5),
                tick_color,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolate_bins_fills_skipped_intermediate_bins() {
        let mut bins = [1.0; 9];
        interpolate_bins(&mut bins, Some((1, 0.0)), (5, 1.0));
        assert!((bins[1] - 0.0).abs() < 1e-12);
        assert!((bins[2] - 0.25).abs() < 1e-12);
        assert!((bins[3] - 0.5).abs() < 1e-12);
        assert!((bins[4] - 0.75).abs() < 1e-12);
        assert!((bins[5] - 1.0).abs() < 1e-12);
        assert_eq!(bins[0], 1.0);

        interpolate_bins(&mut bins, Some((6, 0.8)), (4, 0.2));
        assert!((bins[4] - 0.2).abs() < 1e-12);
        assert!((bins[5] - 0.5).abs() < 1e-12);
        assert!((bins[6] - 0.8).abs() < 1e-12);
    }

    #[test]
    fn sample_at_converges_neutrals_to_unity_and_weights_cct() {
        let mut s = Spectrum {
            bands: 31,
            kelvin: 0.,
        };
        for c in 0..3 {
            let mean: f64 = (0..128)
                .map(|i| s.sample_at(c, None, (i as f64 + 0.5) / 128., 31).1)
                .sum::<f64>()
                / 128.;
            assert!((mean - 1.).abs() < 1e-12);
        }
        s.kelvin = 2856.;
        let mean_c = |c| {
            (0..256)
                .map(|i| s.sample_at(c, None, (i as f64 + 0.5) / 256., 31).1)
                .sum::<f64>()
                / 256.
        };
        assert!(mean_c(0) > mean_c(1) && mean_c(1) > mean_c(2));
    }
}
