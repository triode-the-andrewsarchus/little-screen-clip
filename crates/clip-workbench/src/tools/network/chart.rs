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
                (name, color, samples)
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
            (peak * 11.).ceil() / 10.
        };
        ui.horizontal_wrapped(|ui| {
            for (name, color, values) in &visible {
                let latest = match values.clone().next() {
                    Some((_, Some(v))) => format!("{:.2} {unit}", self.label(*v)),
                    Some(_) if self.style == Style::Traffic => "—".into(),
                    Some(_) => "lost".into(),
                    None => "—".into(),
                };
                ui.colored_label(*color, format!("● {name}  {latest}"));
            }
            if lines.is_empty() {
                ui.weak("Start to plot round trips in milliseconds");
            } else if !matches!(self.style, Style::Traffic | Style::Signal) {
                ui.colored_label(RED, "× missed");
            }
        });
        let (outer, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), self.height),
            egui::Sense::hover(),
        );
        let p = ui.painter_at(outer);
        p.rect_filled(outer, 5., ui.visuals().extreme_bg_color);
        let r = egui::Rect::from_min_max(outer.min + vec2(68., 12.), outer.max - vec2(14., 23.));
        if !r.is_positive() {
            return;
        }
        self.axes(ui, &p, r, max);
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

    fn axes(&self, ui: &Ui, p: &egui::Painter, r: egui::Rect, max: f32) {
        let color = ui.visuals().weak_text_color();
        let grid = Stroke::new(1., color.gamma_multiply(0.22));
        for i in 0..=4 {
            let t = i as f32 / 4.;
            let y = r.bottom() - r.height() * t;
            let x = r.right() - r.width() * t;
            p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], grid);
            p.line_segment([pos2(x, r.top()), pos2(x, r.bottom())], grid);
            p.text(
                pos2(r.left() - 6., y),
                Align2::RIGHT_CENTER,
                format!("{:.2}", self.label(max * t)),
                FontId::monospace(11.),
                color,
            );
            p.text(
                pos2(x.min(r.right() - 8.), r.bottom() + 4.),
                Align2::CENTER_TOP,
                if i == 0 {
                    "now".into()
                } else {
                    format!("−{:.1}s", self.seconds * t)
                },
                FontId::monospace(11.),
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
                self.p.hline(
                    self.r.x_range(),
                    self.r.bottom() - self.r.height() * v / self.max,
                    (1., color),
                );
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
        let mut previous = None;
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
                Style::Bars => {
                    p.line_segment([pos2(x, r.bottom()), pt], (2., ink));
                }
                Style::Dots => {
                    p.circle_filled(pt, 2., ink);
                }
                Style::Line | Style::Traffic | Style::Signal => {
                    if let Some(last) = previous {
                        p.line_segment([last, pt], (1.7, ink));
                    }
                    p.circle_filled(pt, 1.7, ink);
                }
            }
            previous = Some(pt);
        }

        near
    }
}
