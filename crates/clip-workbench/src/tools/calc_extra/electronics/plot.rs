//! Linear and logarithmic axes shared by the circuit sweeps.
use super::{Ui, unit, view};
use egui::{Align2, Color32, Painter, Rect, Sense, Stroke, pos2, vec2};

#[derive(Clone, Copy)]
pub(super) struct Axis {
    low: f64,
    high: f64,
    unit: &'static str,
    log: bool,
}

impl Axis {
    pub fn linear(low: f64, high: f64, unit: &'static str) -> Self {
        Self {
            low,
            high,
            unit,
            log: false,
        }
    }
    pub fn decades(center: f64, span: f64, unit: &'static str) -> Self {
        let low = center.log10() - span;
        Self {
            low,
            high: low + 2. * span,
            unit,
            log: true,
        }
    }
    fn value(self, t: f32) -> f64 {
        let n = self.low + (self.high - self.low) * f64::from(t);
        if self.log { 10f64.powf(n) } else { n }
    }
    fn fraction(self, x: f64) -> f32 {
        let v = if self.log { x.log10() } else { x };
        ((v - self.low) / (self.high - self.low)) as f32
    }
    fn label(self, v: f64) -> String {
        let rounded = if v == 0. {
            0.
        } else {
            let e = 10f64.powf(3. - v.abs().log10().floor());
            (v * e).round() / e
        };
        match self.unit {
            "" => format!("{rounded:.2}"),
            "°" => format!("{v:.1}°"),
            "dB" => format!("{v:.1} dB"),
            "mA" if rounded == 0. => "0 mA".to_owned(),
            "mA" => unit(rounded / 1000., "A"),
            other => unit(rounded, other),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scrub {
    None,
    Horizontal,
    Vertical,
}

pub(super) struct Graph {
    x: Axis,
    y: Axis,
    rect: Rect,
    p: Painter,
    pub drag: Option<f64>,
    pub hover_y: Option<f64>,
    pub hover: Option<f64>,
}

impl Graph {
    pub fn new(ui: &mut Ui, height: f32, x: Axis, y: Axis, edit: Scrub) -> Self {
        let (frame, response) = ui.allocate_exact_size(
            vec2(ui.available_width(), height),
            if edit != Scrub::None {
                Sense::click_and_drag()
            } else {
                Sense::hover()
            },
        );
        // Freeze autoscaled axes for the entire gesture. Otherwise changing
        // a value can move the axis while the pointer is still on the plot.
        let (x, y) = if response.is_pointer_button_down_on() {
            ui.data_mut(|d| {
                *d.get_temp_mut_or_insert_with(response.id.with("drag_limits"), || (x, y))
            })
        } else {
            ui.data_mut(|d| d.remove::<(Axis, Axis)>(response.id.with("drag_limits")));
            (x, y)
        };
        let p = ui.painter_at(frame);
        p.rect_filled(frame, 6., view::plot_bg(ui));
        let rect = Rect::from_min_max(frame.min + vec2(91., 17.), frame.max - vec2(51., 32.));
        let ink = ui.visuals().text_color();
        let tick = Stroke::new(1., view::plot_grid(ui));
        let font = egui::FontId::monospace(13.);
        let steps = if rect.width() > 495. { 4 } else { 2 };
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = rect.left() + rect.width() * t;
            p.vline(a, rect.y_range(), tick);
            p.text(
                pos2(a, rect.bottom() + 16.),
                Align2::CENTER_CENTER,
                x.label(x.value(t)),
                font.clone(),
                ink,
            );
        }
        let steps = if rect.height() > 140. { 4 } else { 2 };
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let b = rect.bottom() - rect.height() * t;
            p.hline(rect.x_range(), b, tick);
            p.text(
                pos2(rect.left() - 7., b),
                Align2::RIGHT_CENTER,
                y.label(y.value(t)),
                font.clone(),
                ink,
            );
        }
        let read = |pt: egui::Pos2| {
            if edit == Scrub::Vertical {
                y.value(((rect.bottom() - pt.y) / rect.height()).clamp(0., 1.))
            } else {
                x.value(((pt.x - rect.left()) / rect.width()).clamp(0., 1.))
            }
        };
        let over = response.hover_pos().filter(|p| rect.contains(*p));
        let drag = response
            .interact_pointer_pos()
            .filter(|p| {
                edit != Scrub::None
                    && (response.dragged() || (response.clicked() && rect.contains(*p)))
            })
            .map(read);
        if let Some(pt) = over {
            if edit == Scrub::Vertical {
                p.hline(rect.x_range(), pt.y, Stroke::new(1., ink));
                response.on_hover_cursor(egui::CursorIcon::ResizeVertical);
            } else {
                p.vline(pt.x, rect.y_range(), Stroke::new(1., ink));
                if edit == Scrub::Horizontal {
                    response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
                }
            }
        }
        let hover = over.filter(|_| edit != Scrub::Vertical).map(read);
        let hover_y = over.filter(|_| edit == Scrub::Vertical).map(read);
        Self {
            x,
            y,
            rect,
            hover_y,
            p: p.with_clip_rect(rect.expand(2.)),
            drag,
            hover,
        }
    }
    fn point(&self, x: f64, y: f64) -> egui::Pos2 {
        pos2(
            self.rect.left() + self.rect.width() * self.x.fraction(x),
            self.rect.bottom() - self.rect.height() * self.y.fraction(y),
        )
    }
    pub fn trace(&self, ink: Color32, f: impl Fn(f64) -> f64) {
        let points = (0..=300)
            .map(|i| {
                let x = self.x.value(i as f32 / 300.);
                self.point(x, f(x))
            })
            .collect();
        self.p.add(egui::Shape::line(points, Stroke::new(2.5, ink)));
        if let Some(x) = self.hover {
            self.mark(x, f(x), ink);
        }
    }
    pub fn line(&self, values: impl Iterator<Item = (f64, f64)>, stroke: Stroke) {
        self.p.add(egui::Shape::line(
            values.map(|(x, y)| self.point(x, y)).collect(),
            stroke,
        ));
    }
    pub fn dashed(&self, ends: [(f64, f64); 2], stroke: Stroke) {
        let points = ends.map(|(x, y)| self.point(x, y));
        self.p
            .extend(egui::Shape::dashed_line(&points, stroke, 8., 5.));
    }
    pub fn ring(&self, x: f64, y: f64, ink: Color32, background: Color32) {
        self.p
            .circle(self.point(x, y), 6., background, Stroke::new(2.5, ink));
    }
    pub fn mark(&self, x: f64, y: f64, ink: Color32) {
        if x.is_finite() && y.is_finite() {
            self.p.circle_filled(self.point(x, y), 4.7, ink);
        }
    }
    pub fn cursor(&self, x: f64, ink: Color32) {
        self.p.vline(
            self.point(x, 1.).x,
            self.rect.y_range(),
            Stroke::new(1.6, ink),
        );
    }
}
#[test]
fn scale_round_trip() {
    assert_eq!(Axis::linear(0., 20., "mA").label(0.88), "880 µA");
    for axis in [
        Axis::linear(-60., 0., "dB"),
        Axis::decades(777.77, 2., "Hz"),
    ] {
        for t in [0., 0.1, 0.5, 1.] {
            assert!((axis.fraction(axis.value(t)) - t).abs() < 1e-6);
        }
    }
}
