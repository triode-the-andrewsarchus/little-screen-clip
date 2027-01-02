use super::{Action, Axis, Edit, Ink, Scale};
use egui::{Align2, Color32, CursorIcon, FontId, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};

#[derive(Clone, Copy)]
pub(super) struct Plane {
    pub axis: Axis,
    pub scale: Scale,
    pub rate: u32,
}

impl Plane {
    pub fn y(self, f: f32) -> f32 {
        let r = self.axis.rect;
        r.bottom() - r.height() * self.scale.fraction(f)
    }
    pub fn t(self, x: f32) -> f64 {
        let r = self.axis.rect;
        self.axis
            .time(x.clamp(r.left(), r.right()))
            .clamp(-clip_timeline::MAX_TIME, clip_timeline::MAX_TIME)
    }
    pub fn hz(self, y: f32) -> f32 {
        let r = self.axis.rect;
        self.scale
            .hz(((r.bottom() - y) / r.height()).clamp(0., 1.))
            .clamp(0., self.rate as f32 * 0.5)
    }
    pub fn rect(self, e: Edit) -> Rect {
        Rect::from_min_max(
            pos2(self.axis.x(e.start), self.y(e.high_hz)),
            pos2(self.axis.x(e.end), self.y(e.low_hz)),
        )
    }
    pub fn hit(self, edits: &[Edit], p: Pos2) -> Option<usize> {
        edits
            .iter()
            .rposition(|e| self.rect(*e).expand(4.).contains(p))
    }
    pub fn grid(self, ui: &Ui, ink: Ink) {
        let r = self.axis.rect;
        let painter = ui.painter_at(r);
        let mut prev = r.bottom() + 15.;
        for hz in [
            0., 50., 100., 200., 400., 800., 1000., 2000., 4000., 6000., 8000., 10000., 12000.,
            16000., 20000., 24000., 32000., 48000., 64000., 96000., 128000., 192000.,
        ] {
            let y = self.y(hz);
            if y < r.top() || y > r.bottom() || prev - y < 18. {
                continue;
            }
            prev = y;
            painter.hline(
                r.x_range(),
                y,
                Stroke::new(0.75, ink.text.gamma_multiply(0.16)),
            );
            let label = if hz >= 1000. {
                format!("{}k", hz / 1000.)
            } else {
                hz.to_string()
            };
            painter.text(
                pos2(r.left() + 6., y - 2.),
                Align2::LEFT_BOTTOM,
                label,
                FontId::monospace(10.),
                ink.soft,
            );
        }
    }
    pub fn draw(self, ui: &Ui, edit: Edit, active: bool, draft: bool, ink: Ink) {
        let r = self.rect(edit);
        let rect = r.intersect(self.axis.rect);
        if !rect.is_positive() {
            return;
        }
        let painter = ui.painter_at(self.axis.rect);
        let accent = match edit.action {
            _ if !edit.enabled => ink.dim,
            _ if draft => ink.text,
            Action::Delete => ink.red,
            Action::Repair => ink.warm,
            _ => ink.focus,
        };
        painter.rect_filled(
            r,
            2,
            accent.gamma_multiply(if active { 0.17 } else { 0.065 }),
        );
        painter.rect_stroke(
            r,
            2,
            Stroke::new(if active { 1.8 } else { 1. }, accent),
            StrokeKind::Inside,
        );
        if active {
            for point in [
                r.left_top(),
                r.right_top(),
                r.left_bottom(),
                r.right_bottom(),
                r.center_top(),
                r.center_bottom(),
            ] {
                painter.rect_filled(Rect::from_center_size(point, vec2(6., 6.)), 1, accent);
            }
            let mid = self.y(((edit.low_hz + 32.) * (edit.high_hz + 32.)).sqrt() - 32.);
            painter.hline(
                rect.x_range(),
                mid,
                Stroke::new(1., accent.gamma_multiply(0.6)),
            );
        }
        let label = match edit.action {
            _ if draft => "Selection".into(),
            _ if !edit.enabled => "Bypassed".into(),
            Action::Gain(db) => format!("{db:+.1} dB"),
            Action::Delete => "Delete".into(),
            Action::Isolate => "Isolate".into(),
            Action::Repair => "Repair".into(),
        };
        if rect.width() > 70. && rect.height() > 20. {
            let tag = Rect::from_min_size(rect.min, vec2(69., 17.));
            painter.rect_filled(tag, 2, accent);
            let text = if accent.intensity() > 0.54 {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            painter.text(
                tag.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.),
                text,
            );
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Drag {
    start: Pos2,
    initial: Option<Edit>,
    sides: [bool; 4],
}
impl Drag {
    pub fn new(p: Plane, start: Pos2, edit: Option<Edit>) -> Self {
        let initial = edit.filter(|e| p.rect(*e).expand(5.).contains(start));
        let mut sides = [false; 4];
        if let Some(e) = initial {
            let r = p.rect(e);
            let (x, y) = (start.x, start.y);
            sides = [
                (r.left() - x).abs() < 6. && x <= r.center().x,
                (r.right() - x).abs() < 6. && x >= r.center().x,
                (r.top() - y).abs() < 6. && y <= r.center().y,
                (r.bottom() - y).abs() < 6. && y >= r.center().y,
            ];
        }
        Self {
            start,
            initial,
            sides,
        }
    }
    pub fn cursor(self) -> CursorIcon {
        if self.initial.is_none() {
            return CursorIcon::Crosshair;
        }
        let [l, r, t, b] = self.sides;
        match (l || r, t || b) {
            (true, true) if l == t => CursorIcon::ResizeNwSe,
            (true, true) => CursorIcon::ResizeNeSw,
            (true, false) => CursorIcon::ResizeHorizontal,
            (false, true) => CursorIcon::ResizeVertical,
            _ => CursorIcon::Grab,
        }
    }
    pub fn value(self, p: Plane, pos: Pos2) -> Option<Edit> {
        let (x, y) = (p.t(pos.x), p.hz(pos.y));
        let mut e = if let Some(e) = self.initial {
            if self.sides.contains(&true) {
                let [left, right, top, bottom] = self.sides;
                Edit {
                    start: if left { x } else { e.start },
                    end: if right { x } else { e.end },
                    high_hz: if top { y } else { e.high_hz },
                    low_hz: if bottom { y } else { e.low_hz },
                    ..e
                }
            } else {
                self.shift(p, pos, e)
            }
        } else {
            Edit {
                start: p.t(self.start.x),
                end: x,
                low_hz: p.hz(self.start.y),
                high_hz: y,
                action: Action::Gain(-9.),
                fade_ms: 6.,
                feather_hz: 12.,
                enabled: true,
            }
        };
        if e.start > e.end {
            std::mem::swap(&mut e.start, &mut e.end);
        }
        if e.low_hz > e.high_hz {
            std::mem::swap(&mut e.low_hz, &mut e.high_hz);
        }
        (e.valid() && e.end - e.start >= 1. / p.rate as f64 && e.high_hz - e.low_hz >= 1.)
            .then_some(e)
    }
    fn shift(self, p: Plane, pos: Pos2, mut e: Edit) -> Edit {
        let dt = p.t(pos.x) - p.t(self.start.x);
        e.start += dt;
        e.end += dt;
        let dy = (self.start.y - pos.y) / p.axis.rect.height();
        let (lo, hi) = (p.scale.fraction(e.low_hz), p.scale.fraction(e.high_hz));
        let top = p.scale.fraction(p.rate as f32 / 2.) - hi;
        let bottom = p.scale.fraction(0.) - lo;
        let dy = if top > bottom {
            dy.clamp(bottom, top)
        } else {
            bottom
        };
        e.low_hz = p.scale.hz(lo + dy).max(0.);
        e.high_hz = p.scale.hz(hi + dy).min(p.rate as f32 / 2.);
        e
    }
}
