//! Live single-parameter sweeps. The logarithmic x-axis is centered on the circuit’s reference value.
use super::{Ui, unit};
use egui::{Align2, Pos2, Rect, Sense, Stroke, pos2, vec2};

pub(super) struct Sweep {
    pub title: &'static str,
    pub input: &'static str,
    pub output: &'static str,
    pub anchor: f64,
    pub marked: f64,
}

impl Sweep {
    pub fn show(&self, ui: &mut Ui, f: impl Fn(f64) -> f64) {
        ui.separator();
        ui.label(self.title);
        let (bounds, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 151.), Sense::hover());
        let r = Rect::from_min_max(
            bounds.left_top() + vec2(100., 11.),
            bounds.right_bottom() - vec2(52., 27.),
        );
        if !r.is_positive() {
            return;
        }
        let p = ui.painter_at(bounds);
        let ink = ui.visuals().text_color();
        let color = ui.visuals().hyperlink_color;
        let font = egui::TextStyle::Small.resolve(ui.style());
        let anchor = self.anchor;
        let span = if self.output == "A" { 1.0 } else { 2.0 };
        let value = |t: f32| anchor * 10f64.powf((t as f64 * 2. - 1.) * span);
        let label = |v: f64| {
            if self.output == "dB" {
                format!("{v:.1} dB")
            } else {
                unit(v, self.output)
            }
        };
        let sample = |i: usize| i as f32 / 192.;
        let series = (0..=192).map(|i| f(value(sample(i)))).collect::<Vec<_>>();
        let min = series.iter().copied().fold(0., f64::min);
        let max = series.iter().copied().fold(0., f64::max);
        if min >= max {
            return;
        }
        let y = |v: f64| r.bottom() - r.height() * ((v - min) / (max - min)) as f32;
        let x = |t: f32| r.left() + t * r.width();
        for v in [min, (min + max) / 2., max] {
            p.hline(r.x_range(), y(v), Stroke::new(1., ink.gamma_multiply(0.16)));
            p.text(
                pos2(r.left() - 7., y(v)),
                Align2::RIGHT_CENTER,
                label(v),
                font.clone(),
                ink,
            );
        }
        for t in [0., 0.5, 1.] {
            p.vline(x(t), r.y_range(), Stroke::new(1., ink.gamma_multiply(0.14)));
            p.text(
                pos2(x(t), r.bottom() + 16.),
                Align2::CENTER_CENTER,
                unit(value(t), self.input),
                font.clone(),
                ink,
            );
        }
        let curve = series
            .into_iter()
            .enumerate()
            .map(|(i, v)| Pos2::new(x(sample(i)), y(v)))
            .collect::<Vec<_>>();
        p.add(egui::Shape::line(curve, Stroke::new(2., color)));
        let t = ((self.marked / anchor).log10() / span + 1.) as f32 / 2.;
        if (0.0..=1.).contains(&t) {
            p.circle_filled(
                pos2(x(t), y(f(self.marked))),
                4.5,
                ui.visuals().warn_fg_color,
            );
        }
        if let Some(point) = response.hover_pos().filter(|p| r.contains(*p)) {
            let v = value((point.x - r.left()) / r.width());
            p.vline(point.x, r.y_range(), Stroke::new(1., ink));
            p.circle_filled(pos2(point.x, y(f(v))), 4., ink);
            response.on_hover_text(format!("{} → {}", unit(v, self.input), label(f(v))));
        }
    }
}
