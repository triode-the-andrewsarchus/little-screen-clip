use egui::{Color32, Rect, StrokeKind, Ui, vec2};
const MODES: [&str; 5] = [
    "Thirds",
    "Golden ratio",
    "Diagonals",
    "Center",
    "Safe areas",
];
#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Guides {
    mode: usize,
    aspect: usize,
}
impl Guides {
    pub(super) fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in MODES.iter().enumerate() {
                ui.selectable_value(&mut self.mode, i, *name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Frame");
            for (i, name) in ["Full", "1:1", "3:2", "4:3", "16:9", "9:16", "2.39:1"]
                .iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.aspect, i, *name);
            }
        });
    }
    pub(super) fn preview(&mut self, ui: &mut Ui) {
        self.controls(ui);
        ui.weak("On screen, drag to reframe. Double-click to reset. Escape closes the overlay.");
        let (r, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
        ui.painter()
            .rect_filled(r, 5., Color32::from_rgb(44, 57, 70));
        self.paint(ui, r);
    }
    pub(super) fn paint(&self, ui: &Ui, outer: Rect) {
        let ratio = [
            outer.aspect_ratio(),
            1.,
            1.5,
            4. / 3.,
            16. / 9.,
            9. / 16.,
            2.39,
        ][self.aspect];
        let h = outer.height().min(outer.width() / ratio);
        let r = Rect::from_center_size(outer.center(), vec2(h * ratio, h)).shrink(1.);
        let p = ui.painter().with_clip_rect(outer);
        for (width, color) in [(3., Color32::from_black_alpha(160)), (1., Color32::WHITE)] {
            let stroke = (width, color);
            p.rect_stroke(r, 0., stroke, StrokeKind::Inside);
            if self.mode == 2 {
                p.line_segment([r.left_top(), r.right_bottom()], stroke);
                p.line_segment([r.left_bottom(), r.right_top()], stroke);
                continue;
            }
            let ratios: &[f32] = match self.mode {
                0 => &[1. / 3., 2. / 3.],
                1 => &[0.381966, 0.618034],
                3 => &[0.5],
                _ => &[0.05, 0.1],
            };
            for &t in ratios {
                if self.mode == 4 {
                    p.rect_stroke(r.shrink2(r.size() * t), 0., stroke, StrokeKind::Inside);
                } else {
                    p.vline(r.left() + t * r.width(), r.y_range(), stroke);
                    p.hline(r.x_range(), r.top() + t * r.height(), stroke);
                }
            }
        }
    }
}
