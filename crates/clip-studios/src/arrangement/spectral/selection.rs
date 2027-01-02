use super::{Action, Axis, Edit, Ink, Scale};
use clip_timeline::spectral::Band;
use egui::{
    Align2, Color32, CursorIcon, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Ui,
    pos2, vec2,
};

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
    pub fn rect(self, e: &Edit) -> Rect {
        Rect::from_min_max(
            pos2(self.axis.x(e.start), self.y(e.high_hz)),
            pos2(self.axis.x(e.end), self.y(e.low_hz)),
        )
    }
    pub fn hit(self, edits: &[Edit], p: Pos2) -> Option<usize> {
        edits.iter().rposition(|e| self.contains(e, p))
    }
    fn contains(self, e: &Edit, p: Pos2) -> bool {
        if p.x < self.axis.x(e.start) - 4. || p.x > self.axis.x(e.end) + 4. {
            return false;
        }
        let band = e.band_at(self.t(p.x));
        (0..e.brush.partials).any(|i| {
            let b = band.partial(i);
            (self.y(b.high) - 4. ..=self.y(b.low) + 4.).contains(&p.y)
        })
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
            super::surface::scale_label(&painter, r, y, label, ink);
        }
    }
    pub fn draw(self, ui: &Ui, edit: &Edit, active: bool, draft: bool, ink: Ink) {
        let r = self.rect(edit);
        let rect = r.intersect(self.axis.rect);
        if rect.width() <= 0. {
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
        self.bands(&painter, edit, accent, active);
        if !rect.is_positive() {
            return;
        }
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
            if edit.brush.points().is_some() {
                painter.rect_stroke(
                    r,
                    2,
                    Stroke::new(1., accent.gamma_multiply(0.4)),
                    StrokeKind::Inside,
                );
            } else {
                let mid = self.y(((edit.low_hz + 32.) * (edit.high_hz + 32.)).sqrt() - 32.);
                painter.hline(
                    rect.x_range(),
                    mid,
                    Stroke::new(1., accent.gamma_multiply(0.6)),
                );
            }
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

impl Plane {
    fn bands(self, painter: &Painter, e: &Edit, color: Color32, active: bool) {
        let stroke = Stroke::new(if active { 1.8 } else { 1. }, color);
        let fill = color.gamma_multiply(if active { 0.19 } else { 0.08 });
        let Some(points) = e.brush.points() else {
            for k in 0..e.brush.partials {
                let b = e.band_at(e.start).partial(k);
                if b.low > self.scale.high {
                    break;
                }
                let r = Rect::from_min_max(
                    pos2(self.axis.x(e.start), self.y(b.high)),
                    pos2(self.axis.x(e.end), self.y(b.low)),
                );
                painter.rect(r, 2, fill, stroke, StrokeKind::Inside);
            }
            return;
        };
        let left = self.axis.left.max(e.start);
        let right = self.axis.right().min(e.end);
        let mut path = vec![(self.axis.x(left), e.band_at(left))];
        for t in points
            .iter()
            .map(|v| e.start + (e.end - e.start) * v.time)
            .filter(|&t| left < t && t < right)
            .chain([right])
        {
            let x = self.axis.x(t);
            let prev = path.last().unwrap().0;
            // Straight lines in Hz can curve on a log-frequency plot.
            if self.scale.log && x - prev > 8. {
                for dx in (8..(x - prev).ceil() as i32).step_by(8) {
                    let at = prev + dx as f32;
                    path.push((at, e.band_at(self.axis.time(at))));
                }
            }
            path.push((x, e.band_at(t)));
        }
        for k in 0..e.brush.partials {
            if path.iter().all(|(_, b)| b.partial(k).low > self.scale.high) {
                break;
            }
            self.ribbon(painter, &path, k, stroke, fill);
        }
    }

    fn ribbon(self, painter: &Painter, path: &[(f32, Band)], k: u8, stroke: Stroke, fill: Color32) {
        let mut mesh = Mesh::default();
        let mut upper = Vec::with_capacity(path.len() * 2);
        let mut lower = Vec::with_capacity(path.len());
        for &(x, b) in path {
            let b = b.partial(k);
            let a = pos2(x, self.y(b.high));
            let b = pos2(x, self.y(b.low).max(a.y + 1.));
            upper.push(a);
            lower.push(b);
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(a, fill);
            mesh.colored_vertex(b, fill);
            if i >= 2 {
                mesh.add_triangle(i - 2, i - 1, i);
                mesh.add_triangle(i, i - 1, i + 1);
            }
        }
        painter.add(mesh);
        upper.extend(lower.into_iter().rev());
        painter.add(Shape::closed_line(upper, stroke));
    }
}

pub(super) struct Drag {
    start: Pos2,
    initial: Option<Edit>,
    sides: [bool; 4],
}
impl Drag {
    pub fn new(p: Plane, start: Pos2, edit: Option<Edit>) -> Self {
        let initial = edit.filter(|e| {
            let r = p.rect(e);
            p.contains(e, start) || (r.expand(5.).contains(start) && !r.shrink(5.).contains(start))
        });
        let mut sides = [false; 4];
        if let Some(e) = &initial {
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
    pub fn cursor(&self) -> CursorIcon {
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
    pub fn value(&self, p: Plane, pos: Pos2) -> Option<Edit> {
        let (x, y) = (p.t(pos.x), p.hz(pos.y));
        let mut e = if let Some(e) = self.initial.clone() {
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
            Edit::rectangle(p.t(self.start.x), x, p.hz(self.start.y), y)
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
    fn shift(&self, p: Plane, pos: Pos2, mut e: Edit) -> Edit {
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
