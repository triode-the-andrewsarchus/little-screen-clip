use super::super::view;
use egui::{Align2, Color32, FontId, Rect, Shape, Ui, pos2, vec2};

pub(super) const AQUA: Color32 = Color32::from_rgb(63, 200, 184);
pub(super) const GOLD: Color32 = Color32::from_rgb(247, 167, 61);

pub(super) struct Chart<'a> {
    pub title: &'a str,
    pub x: &'a str,
    pub range: [f64; 2],
    pub cursor: Option<f64>,
    pub lines: Vec<(Color32, Vec<f64>)>,
}
impl Chart<'_> {
    pub fn draw(&self, ui: &mut Ui, height: f32) -> Option<f64> {
        self.draw_inner(ui, height, false)
    }

    pub fn draw_scrub(&self, ui: &mut Ui, height: f32) -> Option<f64> {
        self.draw_inner(ui, height, true)
    }

    fn draw_inner(&self, ui: &mut Ui, height: f32, scrub_drag: bool) -> Option<f64> {
        let (rect, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height),
            egui::Sense::click_and_drag(),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 5., view::plot_bg(ui));
        let ink = ui.visuals().text_color();
        let faint = ui.visuals().weak_text_color();
        let font = FontId::proportional(13.);
        let label = |q, a, s: String| p.text(q, a, s, font.clone(), faint);
        let graph = Rect::from_min_max(rect.min + vec2(62., 38.), rect.max - vec2(16., 34.));
        p.text(
            rect.min + vec2(10., 8.),
            Align2::LEFT_TOP,
            self.title,
            FontId::proportional(15.),
            ink,
        );
        let (lo, hi) = self
            .lines
            .iter()
            .flat_map(|l| &l.1)
            .filter(|n| n.is_finite())
            .fold((0_f64, 0_f64), |(a, b), &v| (a.min(v), b.max(v)));
        let hi = if hi - lo < 1e-6 { lo + 1. } else { hi };
        let y = |v: f64| graph.bottom() - graph.height() * ((v - lo) / (hi - lo)) as f32;
        let x = |t: f64| graph.left() + graph.width() * t as f32;
        for i in 0..=4 {
            let t = i as f64 / 4.;
            let v = lo + t * (hi - lo);
            p.hline(graph.x_range(), y(v), (1., view::plot_grid(ui)));
            label(
                pos2(graph.left() - 7., y(v)),
                Align2::RIGHT_CENTER,
                format!("{v:.2}"),
            );
        }
        for (color, data) in &self.lines {
            let mut path = vec![];
            let stroke = (1.8, view::trace_color(ui, *color));
            for (i, &v) in data.iter().enumerate() {
                if v.is_finite() {
                    path.push(pos2(x(i as f64 / (data.len() - 1) as f64), y(v)));
                } else if !path.is_empty() {
                    p.add(Shape::line(std::mem::take(&mut path), stroke));
                }
            }
            if !path.is_empty() {
                p.add(Shape::line(path, stroke));
            }
        }
        let [start, end] = self.range;
        let dx = end - start;
        let base = graph.bottom() + 8.;
        for (t, a, v) in [(0., Align2::LEFT_TOP, start), (1., Align2::RIGHT_TOP, end)] {
            label(pos2(x(t), base), a, format!("{v:.2}"));
        }
        label(
            pos2(graph.center().x, base),
            Align2::CENTER_TOP,
            self.x.to_owned(),
        );
        if let Some(value) = self.cursor {
            p.vline(x((value - start) / dx), graph.y_range(), (1., faint));
        }
        let mouse = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos())?;
        let t = ((mouse.x - graph.left()) / graph.width()).clamp(0., 1.) as f64;
        let value = start + t * dx;
        p.vline(x(t), graph.y_range(), (1., ink));
        let click = if scrub_drag {
            response.clicked() || response.dragged()
        } else {
            response.clicked() || response.drag_stopped()
        };
        response.on_hover_ui(|ui| {
            ui.label(format!("{value:.3} {}", self.x));
            for (c, d) in &self.lines {
                let idx = (t * (d.len() - 1) as f64).round() as usize;
                ui.colored_label(view::trace_color(ui, *c), format!("{:.4}", d[idx]));
            }
        });
        click.then_some(value)
    }
}
