use super::super::view;
use egui::{Align2, Color32, FontId, Rect, Shape, Ui, pos2, vec2};

pub(super) const AQUA: Color32 = Color32::from_rgb(63, 200, 184);
pub(super) const GOLD: Color32 = Color32::from_rgb(247, 167, 61);

pub(super) fn format_tick(v: f64, span: f64) -> String {
    if v.abs() < 1e-12 || (span > 0. && v.abs() < span * 1e-6) {
        return "0".to_owned();
    }
    let scale = span.abs().max(v.abs());
    if scale >= 100. {
        format!("{v:.0}")
    } else if scale >= 10. {
        format!("{v:.1}")
    } else if scale >= 0.1 {
        format!("{v:.2}")
    } else if scale >= 0.001 {
        format!("{v:.4}")
    } else {
        format!("{v:.2e}")
    }
}

pub(super) struct Chart<'a> {
    pub title: &'a str,
    pub x: &'a str,
    pub range: [f64; 2],
    pub cursor: Option<f64>,
    pub lines: Vec<(Color32, &'a str, Vec<f64>)>,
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
        let graph = Rect::from_min_max(rect.min + vec2(66., 38.), rect.max - vec2(16., 34.));
        p.text(
            rect.min + vec2(10., 8.),
            Align2::LEFT_TOP,
            self.title,
            FontId::proportional(15.),
            ink,
        );
        if self.lines.len() > 1 || self.lines.iter().any(|(_, n, _)| !n.is_empty()) {
            let mut right_x = rect.right() - 10.;
            let legend_y = rect.top() + 15.;
            for &(color, name, _) in self.lines.iter().rev() {
                if name.is_empty() {
                    continue;
                }
                let galley = p.layout_no_wrap(name.to_owned(), FontId::proportional(11.5), ink);
                let text_w = galley.size().x;
                p.galley(
                    pos2(right_x - text_w, legend_y - galley.size().y * 0.5),
                    galley,
                    ink,
                );
                let line_right = right_x - text_w - 4.;
                let line_left = line_right - 12.;
                p.line_segment(
                    [pos2(line_left, legend_y), pos2(line_right, legend_y)],
                    (2., view::trace_color(ui, color)),
                );
                right_x = line_left - 10.;
            }
        }
        let (lo, hi) = self
            .lines
            .iter()
            .flat_map(|l| &l.2)
            .filter(|n| n.is_finite())
            .fold((0_f64, 0_f64), |(a, b), &v| (a.min(v), b.max(v)));
        let hi = if hi - lo < 1e-9 { lo + 1. } else { hi };
        let span = hi - lo;
        let y = |v: f64| graph.bottom() - graph.height() * ((v - lo) / span) as f32;
        let x = |t: f64| graph.left() + graph.width() * t as f32;
        for i in 0..=4 {
            let t = i as f64 / 4.;
            let v = lo + t * span;
            p.hline(graph.x_range(), y(v), (1., view::plot_grid(ui)));
            label(
                pos2(graph.left() - 7., y(v)),
                Align2::RIGHT_CENTER,
                format_tick(v, span),
            );
        }
        for (color, _, data) in &self.lines {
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
            label(pos2(x(t), base), a, format_tick(v, dx.abs()));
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
            response.clicked()
        };
        response.on_hover_ui(|ui| {
            ui.label(format!("{value:.3} {}", self.x));
            for (c, name, d) in &self.lines {
                let idx = (t * (d.len() - 1) as f64).round() as usize;
                let prefix = if name.is_empty() {
                    String::new()
                } else {
                    format!("{name}: ")
                };
                ui.colored_label(view::trace_color(ui, *c), format!("{prefix}{:.4}", d[idx]));
            }
        });
        click.then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_y_tick_formatter_handles_tiny_unit_and_large_spans() {
        assert_eq!(format_tick(0., 1.), "0");
        assert_eq!(format_tick(0.00025, 0.0005), "2.50e-4");
        assert_eq!(format_tick(0.0125, 0.05), "0.0125");
        assert_eq!(format_tick(1.25, 5.), "1.25");
        assert_eq!(format_tick(25.4, 50.), "25.4");
        assert_eq!(format_tick(250.2, 500.), "250");
    }
}
