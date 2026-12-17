//! Inspect one signed mode at a time. A plate's two formerly degenerate
//! axes need not be rotations of one another after cutting and stamping.
use super::*;
use surface::construction::{RINGS, SPOKES};

#[derive(Default)]
pub(super) struct Lens {
    mode: usize,
    axis: usize,
}

const PLUS: Color32 = Color32::from_rgb(68, 222, 210);
const MINUS: Color32 = Color32::from_rgb(255, 158, 77);

impl Lens {
    pub fn strip(&mut self, ui: &mut Ui, s: Option<&Solution>, bottom: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Displacement");
            let Some(s) = s else {
                ui.weak("Recalculating…");
                return;
            };
            let stride = 1 + usize::from(s.bottom.is_some());
            let n = s.families.len() / stride;
            self.mode = self.mode.min(n - 1);
            let mut mode = self.mode + 1;
            ui.add(
                egui::DragValue::new(&mut mode)
                    .range(1..=n)
                    .prefix("Mode  "),
            );
            self.mode = mode - 1;
            let family = s.families[self.mode * stride + usize::from(bottom)];
            let [a, b] = family.frequencies();
            ui.selectable_value(&mut self.axis, 0, format!("A   {a:.2} Hz"));
            if family.order > 0 {
                ui.selectable_value(&mut self.axis, 1, format!("B   {b:.2} Hz"));
                ui.weak(format!("Δ {:.2} Hz", (a - b).abs()));
            } else {
                self.axis = 0;
            }
        });
        ui.separator();
    }

    pub fn controls(&mut self, ui: &mut Ui, solution: Option<&Solution>, bottom: bool) {
        let Some(s) = solution else {
            ui.weak("Waiting for the new surface…");
            return;
        };
        let stride = if s.bottom.is_some() { 2 } else { 1 };
        let skin = s.skin(bottom);
        self.mode = self.mode.min(s.families.len() / stride - 1);
        let k = self.mode * stride + usize::from(bottom);
        let [a, b] = s.families[k].frequencies();
        let single = s.families[k].order == 0;
        if single {
            self.axis = 0;
        }
        panel(ui, "Displacement", AQUA, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.axis, 0, format!("A   {a:.2} Hz"));
                if !single {
                    ui.selectable_value(&mut self.axis, 1, format!("B   {b:.2} Hz"));
                }
            });
            if !single {
                let gap = (b - a).abs();
                let hint = if gap < 0.005 {
                    "Degenerate pair".into()
                } else if gap < 1. {
                    format!("{gap:.3} Hz apart  ·  {:.1} s beat period", 1. / gap)
                } else {
                    format!("{gap:.2} Hz apart  ·  {:.1} ms beat period", 1000. / gap)
                };
                ui.label(hint);
            }
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(trace_color(ui, PLUS), "Positive");
                ui.weak("Node");
                ui.colored_label(trace_color(ui, MINUS), "Negative");
            });
            ui.weak("A tap near a node barely excites this mode. Strike plays the entire plate.");
        });
        if skin.homogenized {
            ui.weak("Fine holes use effective stiffness and density.");
        }
        if skin.stress < 0.999 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Stress limited to {:.0}% for stability", skin.stress * 100.),
            );
        }
        let sym = match skin.sheet.symmetry {
            0 => "Rotational symmetry".into(),
            1 => "Asymmetric".into(),
            n => format!("{n}-fold symmetry"),
        };
        ui.weak(sym).on_hover_text(format!(
            "{} independent systems in the shell solve",
            skin.blocks
        ));
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Modes");
            ui.weak("Frequency (Hz)    ·    Split (Hz)");
        });
        for (i, m) in s
            .families
            .iter()
            .skip(usize::from(bottom))
            .step_by(stride)
            .enumerate()
        {
            let [a, b] = m.frequencies();
            let caption = if m.order == 0 {
                format!("{:>2}   {:>8.2}   single", i + 1, a)
            } else {
                format!("{:>2}   {:>8.2}   {:>8.2}", i + 1, m.hz, (b - a).abs())
            };
            let r = ui.add_sized(
                [ui.available_width(), 25.],
                egui::Button::selectable(i == self.mode, RichText::new(caption).monospace()),
            );
            if r.clicked() {
                self.mode = i;
                if m.order == 0 {
                    self.axis = 0;
                }
            }
        }
    }

    pub fn paint(&self, p: &egui::Painter, rect: Rect, s: &Solution, bottom: bool) {
        let stride = if s.bottom.is_some() { 2 } else { 1 };
        let k = self.mode.min(s.families.len() / stride - 1) * stride + usize::from(bottom);
        let sheet = &s.skin(bottom).sheet;
        let height = |i: usize| s.grid[i][k][self.axis];
        let scale = (0..s.grid.len())
            .map(|i| height(i).abs())
            .fold(1e-6f32, f32::max);
        let mut mesh = egui::Mesh::default();
        for spoke in 0..SPOKES {
            let a = std::f32::consts::TAU * spoke as f32 / SPOKES as f32;
            let rim = sheet.outline.radius(a);
            let step = Vec2::angled(a) * rect.width() * 0.5 / RINGS as f32;
            for ring in 0..=RINGS {
                let r = ring as f32 * rim;
                let j = (r as usize).min(RINGS - 1);
                let u = j * SPOKES + spoke;
                let value = egui::lerp(height(u)..=height(u + SPOKES), r - j as f32) / scale;
                let hue = if value > 0. { PLUS } else { MINUS };
                let color = Color32::from_gray(25).lerp_to_gamma(hue, value.abs().sqrt().min(1.));
                mesh.colored_vertex(rect.center() + step * r, color.gamma_multiply(0.89));
                if ring > 0 {
                    let a = (spoke * (RINGS + 1) + ring) as u32;
                    let b = (((spoke + 1) % SPOKES) * (RINGS + 1) + ring) as u32;
                    mesh.add_triangle(a - 1, a, b);
                    mesh.add_triangle(a - 1, b, b - 1);
                }
            }
        }
        p.add(mesh);
    }
}
