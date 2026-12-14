use super::Instant;
use egui::{Align2, Color32, FontId, Stroke, Ui, pos2, vec2};
use std::collections::VecDeque;

pub const BLUE: Color32 = Color32::from_rgb(64, 164, 241);
pub const GREEN: Color32 = Color32::from_rgb(35, 187, 135);
pub const ORANGE: Color32 = Color32::from_rgb(233, 155, 50);
const RED: Color32 = Color32::from_rgb(238, 78, 85);
pub type Series = VecDeque<(Instant, Option<f32>)>;
pub type Trace<'a> = (&'a str, Color32, &'a Series);
#[derive(PartialEq, Clone, Copy)]
pub enum Style {
    Line,
    Dots,
    Bars,
    Traffic,
    Signal,
}

pub struct Chart {
    pub end: Instant,
    pub seconds: f32,
    pub height: f32,
    pub style: Style,
    pub ceiling: f32,
}
impl Chart {
    fn label(&self, v: f32) -> f32 {
        if self.style == Style::Signal {
            v - 100.
        } else {
            v
        }
    }
    pub fn draw(&self, ui: &mut Ui, unit: &str, lines: &[Trace<'_>]) {
        self.render(ui, unit, lines, "Enter a host or IP and press Start");
    }
    pub fn waiting(&self, ui: &mut Ui, unit: &str, message: &str) {
        self.render(ui, unit, &[], message);
    }
    fn render(&self, ui: &mut Ui, unit: &str, lines: &[Trace<'_>], message: &str) {
        // A stopped monitor shares the sampler with live interface views.
        // Ignore later traffic when drawing the frozen time window.
        let visible: Vec<_> = lines
            .iter()
            .map(|&(name, color, series)| {
                let samples = series
                    .iter()
                    .rev()
                    .skip_while(|(t, _)| *t > self.end)
                    .take_while(|(t, _)| self.end.duration_since(*t).as_secs_f32() <= self.seconds);
                let ink = if self.style == Style::Bars {
                    color
                } else {
                    crate::tools::view::trace_color(ui, color)
                };
                (name, ink, samples)
            })
            .collect();
        let peak = visible
            .iter()
            .flat_map(|(_, _, v)| v.clone())
            .filter_map(|(_, v)| *v)
            .fold(0.1f32, f32::max);
        let max = if self.ceiling > 0. {
            self.ceiling
        } else {
            auto_top(peak)
        };
        ui.horizontal_wrapped(|ui| {
            let title = match self.style {
                Style::Traffic => "Throughput",
                Style::Signal => "Wi-Fi signal",
                _ => "Round trip",
            };
            ui.strong(format!("{title}  ·  {unit}"));
            for (name, color, values) in &visible {
                let latest = match values.clone().next() {
                    Some((_, Some(v))) => format!("{:.2} {unit}", self.label(*v)),
                    Some(_) if !matches!(self.style, Style::Traffic | Style::Signal) => {
                        "missed".into()
                    }
                    _ => "—".into(),
                };
                ui.colored_label(*color, format!("● {name}  {latest}"));
            }
        });
        let (outer, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), self.height),
            egui::Sense::hover(),
        );
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 5., ui.visuals().extreme_bg_color);
        let r = egui::Rect::from_min_max(outer.min + vec2(91., 12.), outer.max - vec2(20., 23.));
        if !r.is_positive() {
            return;
        }
        self.axes(ui, &p, r, max, unit);
        if lines.is_empty() {
            p.rect_filled(
                outer,
                5.,
                ui.visuals().extreme_bg_color.gamma_multiply(0.73),
            );
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                message,
                FontId::proportional(16.),
                ui.visuals().text_color(),
            );
            return;
        }
        let color = ui.visuals().weak_text_color();
        let hover = response.hover_pos().filter(|v| r.contains(*v));
        let mut details = Vec::new();
        let plot = Plot {
            p: &p,
            r,
            max,
            hover,
            chart: self,
        };
        for (name, ink, samples) in visible {
            let near = plot.trace(ink, samples.clone());
            if self.style == Style::Bars {
                plot.guides(samples.filter_map(|(_, v)| *v));
            }
            if near.0 < r.width() * 2. / self.seconds {
                details.push((
                    ink,
                    format!(
                        "{name}  {}",
                        near.1
                            .map_or("missed".into(), |v| format!("{:.3} {unit}", self.label(v)))
                    ),
                ));
            }
        }
        if let Some(cursor) = hover {
            p.vline(cursor.x, r.y_range(), (1., color));
            response.on_hover_ui_at_pointer(|ui| {
                ui.strong(format!(
                    "{:.2} s ago",
                    (r.right() - cursor.x) / r.width() * self.seconds
                ));
                for (ink, text) in details {
                    ui.colored_label(ink, text);
                }
            });
        }
    }

    fn axes(&self, ui: &Ui, p: &egui::Painter, r: egui::Rect, max: f32, unit: &str) {
        let color = ui.visuals().text_color().gamma_multiply(0.88);
        let grid = Stroke::new(1., color.gamma_multiply(0.22));
        let steps = if r.height() < 85. || r.width() < 330. {
            2
        } else {
            4
        };
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let y = r.bottom() - r.height() * t;
            let x = r.right() - r.width() * t;
            p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], grid);
            p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], grid);
            p.text(
                pos2(r.left() - 6., y),
                Align2::RIGHT_CENTER,
                tick(self.label(max * t), unit),
                FontId::monospace(12.),
                color,
            );
            p.text(
                pos2(x.min(r.right() - 8.), r.bottom() + 4.),
                Align2::CENTER_TOP,
                if i == 0 {
                    "now".into()
                } else {
                    format!("−{:.2}", self.seconds * t)
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned()
                        + "s"
                },
                FontId::monospace(12.),
                color,
            );
        }
    }
}

struct Plot<'a> {
    p: &'a egui::Painter,
    r: egui::Rect,
    max: f32,
    hover: Option<egui::Pos2>,
    chart: &'a Chart,
}
impl Plot<'_> {
    fn guides(&self, values: impl Iterator<Item = f32>) {
        let mut mean = 0.;
        let mut variance = 0.;
        let mut count = 0.;
        for v in values {
            count += 1.;
            let delta = v - mean;
            mean += delta / count;
            variance += delta * (v - mean);
        }
        if count < 2. {
            return;
        }
        let sigma = (variance / count).sqrt();
        for (v, color) in [(mean, ORANGE), (mean + sigma, BLUE), (mean - sigma, BLUE)] {
            if (0.0..=self.max).contains(&v) {
                let y = self.r.bottom() - self.r.height() * v / self.max;
                self.p
                    .hline(self.r.x_range(), y, (3., Color32::from_black_alpha(135)));
                self.p.hline(self.r.x_range(), y, (1.5, color));
            }
        }
    }

    fn trace<'a>(
        &self,
        ink: Color32,
        samples: impl Iterator<Item = &'a (Instant, Option<f32>)>,
    ) -> (f32, Option<f32>) {
        let Self {
            p,
            r,
            max,
            hover,
            chart,
        } = *self;
        if chart.style == Style::Bars {
            let (mesh, near) = bar_mesh(
                r,
                p.pixels_per_point(),
                hover,
                ink,
                samples.map(|&(t, value)| {
                    let x = r.right()
                        - chart.end.duration_since(t).as_secs_f32() / chart.seconds * r.width();
                    (x, value)
                }),
                max,
            );
            p.add(mesh);
            return near;
        }
        let mut previous: Option<egui::Pos2> = None;
        let mut area = egui::Mesh::default();
        let mut near = (f32::MAX, None);
        for &(at, value) in samples {
            let age = chart.end.duration_since(at).as_secs_f32();
            let x = r.right() - age / chart.seconds * r.width();
            if let Some(cursor) = hover
                && (cursor.x - x).abs() < near.0
            {
                near = ((cursor.x - x).abs(), value);
            }
            let Some(v) = value else {
                if !matches!(chart.style, Style::Traffic | Style::Signal) {
                    p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], (1., RED));
                }
                previous = None;
                continue;
            };
            let pt = pos2(x, r.bottom() - (v / max).min(1.) * r.height());
            match chart.style {
                Style::Bars => unreachable!(),
                Style::Dots => {
                    p.circle_filled(pt, 2., ink);
                }
                Style::Line | Style::Traffic | Style::Signal => {
                    if let Some(last) = previous {
                        if chart.style == Style::Traffic {
                            traffic_strip(&mut area, r.bottom(), last, pt, ink);
                        }
                        p.line_segment([last, pt], (1.7, ink));
                    }
                    if previous.is_none() {
                        p.circle_filled(pt, 1.7, ink);
                    }
                }
            }
            previous = Some(pt);
        }

        if !area.is_empty() {
            p.add(egui::Shape::mesh(area));
        }
        near
    }
}

// Samples arrive newest first. Shared, pixel-snapped edges keep the stepped
// area solid even when a slow reply changes the time between observations.
fn bar_mesh(
    r: egui::Rect,
    ppp: f32,
    hover: Option<egui::Pos2>,
    ink: Color32,
    samples: impl Iterator<Item = (f32, Option<f32>)>,
    max: f32,
) -> (egui::Mesh, (f32, Option<f32>)) {
    let mut bars = egui::Mesh::default();
    let mut right = r.right();
    let mut near = (f32::MAX, None);
    for (x, value) in samples {
        let left = ((x * ppp).round() / ppp).clamp(r.left(), right);
        let height = value.map_or(1., |v| (v / max).clamp(0., 1.)) * r.height();
        let top = (r.bottom() - height).min(r.bottom() - 1.);
        if hover.is_some_and(|cursor| cursor.x >= left && cursor.x < right) {
            near = (0., value);
        }
        if left < right {
            bars.add_colored_rect(
                egui::Rect::from_min_max(pos2(left, top), pos2(right, r.bottom())),
                if value.is_some() { ink } else { RED },
            );
        }
        right = left;
    }
    (bars, near)
}

#[test]
fn irregular_ping_intervals_tile_the_graph_at_fractional_scale() {
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(100., 60.));
    let samples = [
        (90.2, Some(5.)),
        (52.7, Some(8.)),
        (42.1, None),
        (0., Some(3.)),
    ];
    let (mesh, near) = bar_mesh(
        rect,
        1.5,
        Some(pos2(65., 40.)),
        GREEN,
        samples.into_iter(),
        10.,
    );
    assert_eq!(near.1, Some(8.));
    let mut right = 100.;
    for quad in mesh.vertices.as_chunks::<4>().0 {
        let bounds = egui::Rect::from_points(&quad.map(|v| v.pos));
        assert_eq!(bounds.right(), right);
        right = bounds.left();
    }
    assert_eq!(right, 0.);
    assert_eq!(mesh.vertices[8].color, RED);
}

fn auto_top(peak: f32) -> f32 {
    let magnitude = 10f32.powf(peak.log10().floor());
    let step = magnitude / 5.;
    ((peak * 1.06) / step).ceil() * step
}
fn tick(value: f32, unit: &str) -> String {
    let text = format!("{value:.2}");
    format!(
        "{} {unit}",
        text.trim_end_matches('0').trim_end_matches('.')
    )
}
fn traffic_strip(
    area: &mut egui::Mesh,
    bottom: f32,
    right: egui::Pos2,
    left: egui::Pos2,
    ink: Color32,
) {
    let i = area.vertices.len() as u32;
    let fill = ink.gamma_multiply(0.28);
    for v in [left, right] {
        area.colored_vertex(v, fill);
        area.colored_vertex(pos2(v.x, bottom), ink.gamma_multiply(0.04));
    }
    area.add_triangle(i, i + 1, i + 2);
    area.add_triangle(i + 2, i + 1, i + 3);
}
#[test]
fn readable_ticks_and_headroom_for_fast_links() {
    for peak in [0.1, 0.42, 1., 8.4, 37., 1_000., 40_000.] {
        assert!(auto_top(peak) > peak && auto_top(peak) < peak * 1.3);
    }
    assert_eq!(tick(100000., "Mbps"), "100000 Mbps");
    assert_eq!(tick(0.05, "ms"), "0.05 ms");
}
