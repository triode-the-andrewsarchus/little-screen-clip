use super::{Ink, monitor::Readout};
use clip_timeline::effects::{
    MAX_LINKS,
    modulation::{Link, Target},
};
use egui::{Color32, DragValue, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, vec2};
use std::ops::RangeInclusive;

pub(super) struct Controls<'a> {
    pub ink: Ink,
    pub levels: Readout,
    pub mapping: Option<usize>,
    pub links: &'a mut Vec<Link>,
}

pub(super) fn db(linear: f32) -> f32 {
    20. * linear.abs().max(1e-6).log10()
}

pub(super) fn meters(ui: &mut Ui, peaks: [f32; 2], ink: Ink) {
    let (rect, response) = ui.allocate_exact_size(vec2(82., 18.), Sense::hover());
    for (i, peak) in peaks.iter().enumerate() {
        let start = rect.min + vec2(0., 10. * i as f32);
        let color = if *peak > 1. {
            ink.red
        } else if i == 0 {
            ink.soft
        } else {
            ink.focus
        };
        let bg = Rect::from_min_size(start, vec2(rect.width(), 7.));
        ui.painter().rect_filled(bg, 2., ink.canvas);
        let portion = ((db(*peak) + 60.) / 63.).clamp(0., 1.);
        ui.painter()
            .rect_filled(bg.with_max_x(start.x + bg.width() * portion), 2., color);
    }
    response.on_hover_text(format!(
        "Peak in   {:.1} dBFS\nPeak out {:.1} dBFS",
        db(peaks[0]),
        db(peaks[1])
    ));
}

pub(super) fn label(t: Target) -> String {
    use Target::*;
    match t {
        Frequency(i) => format!("{} · Freq", i + 1),
        Resonance(i) => format!("{} · Q", i + 1),
        BandGain(i) => format!("{} · Gain", i + 1),
        Amplitude => "Level".into(),
        _ => format!("{t:?}"),
    }
}
fn logarithmic(t: Target) -> bool {
    matches!(
        t,
        Target::Frequency(_) | Target::Resonance(_) | Target::Attack | Target::Release
    )
}
pub(super) fn suffix(t: Target) -> &'static str {
    use Target::*;
    if logarithmic(t) {
        return " oct";
    }
    match t {
        Gain | BandGain(_) | Drive | Threshold => " dB",
        _ => "",
    }
}

impl Controls<'_> {
    pub fn delta(&self, t: Target) -> f32 {
        self.links
            .iter()
            .filter(|l| l.target == t)
            .map(|l| self.levels.modulation[l.source] * l.depth)
            .sum()
    }
    pub fn depth(&self, t: Target) -> Option<f32> {
        let source = self.mapping?;
        Some(
            self.links
                .iter()
                .find(|l| l.target == t && l.source == source)
                .map_or(0., |l| l.depth),
        )
    }
    pub fn map(&mut self, t: Target, value: f32) {
        let Some(source) = self.mapping else {
            return;
        };
        let depth = value.clamp(-t.range(), t.range());
        let index = self
            .links
            .iter()
            .position(|l| l.target == t && l.source == source);
        match index {
            Some(i) if depth.abs() < 1e-6 => {
                self.links.remove(i);
            }
            Some(i) => self.links[i].depth = depth,
            None if self.links.len() < MAX_LINKS && depth.abs() >= 1e-6 => self.links.push(Link {
                source,
                target: t,
                depth,
            }),
            _ => {}
        }
    }
    pub fn dial(&mut self, ui: &mut Ui, t: Target, base: &mut f32, knob: Knob) {
        let mut depth = self.depth(t);
        let mut spec = knob;
        let color = match self.mapping {
            Some(i) => {
                spec = spec.amount(t);
                self.ink.track(i, None)
            }
            None => self.ink.focus,
        };
        let current = if logarithmic(t) {
            *base * self.delta(t).exp2()
        } else {
            *base + self.delta(t)
        };
        let enabled = self.mapping.is_none() && self.links.iter().any(|l| l.target == t);
        let live = enabled.then(|| spec.unit(current));
        let value = depth.as_mut().unwrap_or(base);
        let old = *value;
        ui.push_id(spec.label, |ui| spec.draw(ui, value, self.ink, color, live));
        if let Some(v) = depth
            && v != old
        {
            self.map(t, v);
        }
    }
}

pub(super) struct Knob {
    label: &'static str,
    range: RangeInclusive<f32>,
    suffix: &'static str,
    reset: f32,
    log: bool,
}

pub(super) fn knob(
    label: &'static str,
    range: RangeInclusive<f32>,
    suffix: &'static str,
    reset: f32,
) -> Knob {
    Knob {
        label,
        range,
        suffix,
        reset,
        log: false,
    }
}

impl Knob {
    pub fn log(mut self) -> Self {
        self.log = true;
        self
    }
    fn amount(self, t: Target) -> Self {
        knob(self.label, -t.range()..=t.range(), suffix(t), 0.)
    }
    fn unit(&self, value: f32) -> f32 {
        let x = value.clamp(*self.range.start(), *self.range.end());
        if self.log {
            egui::remap_clamp(
                x.ln(),
                self.range.start().ln()..=self.range.end().ln(),
                0.0..=1.,
            )
        } else {
            egui::remap_clamp(x, self.range.clone(), 0.0..=1.)
        }
    }
    fn unscale(&self, value: f32) -> f32 {
        let x = value.clamp(0., 1.);
        if self.log {
            egui::lerp(self.range.start().ln()..=self.range.end().ln(), x).exp()
        } else {
            egui::lerp(self.range.clone(), x)
        }
    }
    pub fn plain(self, ui: &mut Ui, v: &mut f32, ink: Ink) {
        ui.push_id(self.label, |ui| self.draw(ui, v, ink, ink.soft, None));
    }
    fn draw(&self, ui: &mut Ui, value: &mut f32, ink: Ink, color: Color32, live: Option<f32>) {
        let width = if self.suffix == " Hz" { 92. } else { 78. };
        ui.allocate_ui_with_layout(
            vec2(width, 86.),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                ui.label(RichText::new(self.label).size(12.).color(ink.soft));
                let (rect, r) = ui.allocate_exact_size(vec2(width, 45.), Sense::click_and_drag());
                if r.dragged() {
                    let d = r.drag_delta();
                    let travel = if ui.input(|i| i.modifiers.shift) {
                        1120.
                    } else {
                        165.
                    };
                    *value = self.unscale(self.unit(*value) + (d.x - d.y) / travel);
                } else if r.double_clicked() {
                    *value = self.reset;
                }
                let active = r.hovered() || r.dragged();
                r.on_hover_text(
                    "Drag vertically or sideways · Shift for fine control · Double-click to reset",
                );
                let dial = Dial {
                    center: rect.center() + vec2(0., 2.),
                    radius: 18.,
                };
                dial.paint(
                    ui,
                    ink,
                    if active { ink.text } else { color },
                    self.unit(*value),
                    self.unit(self.reset),
                    live,
                );
                let speed = (self.unscale((self.unit(*value) + 0.003).min(1.))
                    - self.unscale((self.unit(*value) - 0.003).max(0.)))
                .max(0.0001)
                    * 0.5;
                let field = DragValue::new(value)
                    .speed(speed)
                    .range(self.range.clone())
                    .suffix(self.suffix)
                    .max_decimals(3);
                ui.add_sized([width - 2., 21.], field)
                    .accessible_name(self.label);
            },
        );
    }
}

struct Dial {
    center: Pos2,
    radius: f32,
}
impl Dial {
    fn point(&self, t: f32, offset: f32) -> Pos2 {
        let angle = std::f32::consts::PI * (0.75 + 1.5 * t);
        self.center + Vec2::angled(angle) * (self.radius + offset)
    }
    fn paint(&self, ui: &Ui, ink: Ink, color: Color32, t: f32, start: f32, live: Option<f32>) {
        let painter = ui.painter();
        let arc = |a: f32, b: f32, color| {
            let points = (0..=42)
                .map(|i| self.point(egui::lerp(a..=b, i as f32 / 42.), 0.))
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(3., color)));
        };
        painter.circle_filled(self.center, self.radius, ink.canvas);
        arc(0., 1., ink.line);
        arc(start, t, color);
        painter.line_segment([self.point(t, -12.), self.point(t, -3.)], (2., ink.text));
        if let Some(x) = live {
            painter.circle_filled(self.point(x, 3.), 2.8, ink.warm);
        }
    }
}
