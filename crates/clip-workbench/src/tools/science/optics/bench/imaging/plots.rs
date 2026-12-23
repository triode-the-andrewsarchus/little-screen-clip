use super::super::view;
use egui::{Align2, Color32, FontId, Rect, Shape, Ui, pos2, vec2};

pub(in super::super) const AQUA: Color32 = Color32::from_rgb(63, 200, 184);
pub(in super::super) const GOLD: Color32 = Color32::from_rgb(247, 167, 61);

/// Keep each chart wide enough for tick labels and pointer scrubbing.
/// Small workspaces show the same panels one at a time.
pub(super) fn panels(
    ui: &mut Ui,
    selected: &mut usize,
    labels: [&str; 3],
    mut show: impl FnMut(&mut Ui, usize),
) {
    if ui.available_width() >= 780. {
        ui.columns(3, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                show(col, i);
            }
        });
    } else {
        ui.horizontal_wrapped(|ui| {
            for (i, name) in labels.iter().enumerate() {
                ui.selectable_value(selected, i, *name);
            }
        });
        ui.push_id(labels[*selected], |ui| show(ui, *selected));
    }
}

pub(super) fn metric(ui: &mut Ui, name: &str, value: String) {
    let width = |text: &str, style: egui::TextStyle| {
        ui.painter()
            .layout_no_wrap(
                text.to_owned(),
                style.resolve(ui.style()),
                ui.visuals().text_color(),
            )
            .size()
            .x
    };
    let needed = width(name, egui::TextStyle::Body)
        + width(&value, egui::TextStyle::Monospace)
        + ui.spacing().item_spacing.x;
    if needed > ui.available_width() {
        ui.weak(name);
        ui.monospace(value);
    } else {
        ui.horizontal(|ui| {
            ui.weak(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.monospace(value)
            });
        });
    }
}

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

pub(in super::super) struct Chart<'a> {
    pub title: &'a str,
    pub x: &'a str,
    pub range: [f64; 2],
    pub cursor: Option<f64>,
    pub lines: Vec<(Color32, &'a str, Vec<f64>)>,
}
impl Chart<'_> {
    pub fn draw(&self, ui: &mut Ui, height: f32) -> Option<f64> {
        self.draw_inner(ui, height, false, &[])
    }

    pub fn draw_scrub(&self, ui: &mut Ui, height: f32) -> Option<f64> {
        self.draw_inner(ui, height, true, &[])
    }

    /// Draw lower and upper limits at uniformly spaced abscissas. The
    /// band shares the axes and pointer transform with the response curve.
    pub fn draw_scrub_band(&self, ui: &mut Ui, height: f32, band: &[[f64; 2]]) -> Option<f64> {
        self.draw_inner(ui, height, true, band)
    }

    fn header(&self, ui: &Ui, p: &egui::Painter, rect: Rect) -> f32 {
        let ink = ui.visuals().text_color();
        let width = (rect.width() - 20.).max(1.);
        let title = p.layout(self.title.to_owned(), FontId::proportional(15.), ink, width);
        let right = rect.right() - 10.;
        let start = rect.left() + 10.;
        let mut x = start + title.size().x + 14.;
        let mut bottom = rect.top() + 8. + title.size().y;
        p.galley(rect.min + vec2(10., 8.), title, ink);
        let mut y = rect.top() + 10.;
        for &(color, name, _) in &self.lines {
            if name.is_empty() {
                continue;
            }
            let text = p.layout(
                name.to_owned(),
                FontId::proportional(11.5),
                ink,
                (width - 16.).max(1.),
            );
            if x + text.size().x + 16. > right {
                x = start;
                y = bottom + 3.;
            }
            p.hline(x..=x + 12., y + 7., (2., view::trace_color(ui, color)));
            x += 16.;
            bottom = bottom.max(y + text.size().y);
            let size = text.size();
            p.galley(pos2(x, y), text, ink);
            x += size.x + 10.;
        }
        bottom + 13.
    }

    fn plot_series(
        &self,
        ui: &Ui,
        p: &egui::Painter,
        graph: Rect,
        x: impl Fn(f64) -> f32,
        band: &[[f64; 2]],
    ) {
        let (lo, hi) = self
            .lines
            .iter()
            .flat_map(|l| &l.2)
            .chain(band.iter().flatten())
            .filter(|n| n.is_finite())
            .fold((0_f64, 0_f64), |(a, b), &v| (a.min(v), b.max(v)));
        let hi = if hi - lo < 1e-9 { lo + 1. } else { hi };
        let span = hi - lo;
        let y = |v: f64| graph.bottom() - graph.height() * ((v - lo) / span) as f32;
        for i in 0..=4 {
            let t = i as f64 / 4.;
            let v = lo + t * span;
            p.hline(graph.x_range(), y(v), (1., view::plot_grid(ui)));
            p.text(
                pos2(graph.left() - 7., y(v)),
                Align2::RIGHT_CENTER,
                format_tick(v, span),
                FontId::proportional(13.),
                ui.visuals().weak_text_color(),
            );
        }
        if band.len() >= 2 {
            let mut mesh = egui::Mesh::default();
            let color = view::trace_color(ui, AQUA).gamma_multiply(0.28);
            let mut linked = false;
            for (i, &[low, high]) in band.iter().enumerate() {
                if !low.is_finite() || !high.is_finite() {
                    linked = false;
                    continue;
                }
                let t = x(i as f64 / (band.len() - 1) as f64);
                let k = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(t, y(low)), color);
                mesh.colored_vertex(pos2(t, y(high)), color);
                if linked {
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k + 1, k);
                }
                linked = true;
            }
            p.add(mesh);
        }
        self.curves(ui, p, x, y);
    }

    fn curves(&self, ui: &Ui, p: &egui::Painter, x: impl Fn(f64) -> f32, y: impl Fn(f64) -> f32) {
        for (color, _, data) in &self.lines {
            let stroke = (1.8, view::trace_color(ui, *color));
            let mut path = Vec::new();
            let flush = |path: &mut Vec<egui::Pos2>| match path.as_slice() {
                [] => (),
                [point] => {
                    p.circle_filled(*point, 2.5, stroke.1);
                    path.clear();
                }
                _ => {
                    p.add(Shape::line(std::mem::take(path), stroke));
                }
            };
            for (i, &v) in data.iter().enumerate() {
                if v.is_finite() {
                    let t = if data.len() == 1 {
                        0.5
                    } else {
                        i as f64 / (data.len() - 1) as f64
                    };
                    path.push(pos2(x(t), y(v)));
                } else {
                    flush(&mut path);
                }
            }
            flush(&mut path);
        }
    }

    fn draw_inner(
        &self,
        ui: &mut Ui,
        height: f32,
        scrub_drag: bool,
        band: &[[f64; 2]],
    ) -> Option<f64> {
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
        let top = self.header(ui, &p, rect);
        let graph = Rect::from_min_max(pos2(rect.left() + 66., top), rect.max - vec2(16., 34.));
        if !graph.is_positive() {
            return None;
        }
        let x = |t: f64| graph.left() + graph.width() * t as f32;
        self.plot_series(ui, &p, graph, x, band);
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
        if let Some(value) = self.cursor
            && value.is_finite()
            && dx != 0.
        {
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
            for (c, name, data) in &self.lines {
                let idx = (t * data.len().saturating_sub(1) as f64).round() as usize;
                if let Some(&v) = data.get(idx).filter(|v| v.is_finite()) {
                    let separator = if name.is_empty() { "" } else { ": " };
                    ui.colored_label(
                        view::trace_color(ui, *c),
                        format!("{name}{separator}{v:.4}"),
                    );
                }
            }
        });
        click.then_some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_single_point_charts_keep_a_finite_plot_under_the_legend() {
        let chart = Chart {
            title: "Quality by field angle",
            x: "mm",
            range: [0., 0.],
            cursor: Some(0.),
            lines: vec![(AQUA, "Tangential", vec![]), (GOLD, "Sagittal", vec![2.])],
        };
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.set_width(210.);
            let r = egui::Rect::from_min_size(ui.cursor().min, vec2(210., 160.));
            assert!(chart.header(ui, ui.painter(), r) > r.top() + 42.);
            chart.draw(ui, 160.);
        });
        out.textures_delta.clear();
    }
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
