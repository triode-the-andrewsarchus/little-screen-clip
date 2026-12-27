use super::*;
use egui::Painter;
use egui::epaint::CubicBezierShape;

impl Plane<'_> {
    pub(super) fn grid(&self, paint: &Painter, r: Rect) {
        let spacing = self.unit.x * 0.25;
        if !(10.0..=320.).contains(&spacing) {
            return;
        }
        let d = self.origin - r.min;
        let mut y = r.top() + d.y.rem_euclid(spacing);
        while y < r.bottom() {
            let mut x = r.left() + d.x.rem_euclid(spacing);
            while x < r.right() {
                paint.circle_filled(pos2(x, y), 1., Color32::from_gray(215));
                x += spacing;
            }
            y += spacing;
        }
    }
    fn mark(&self, paint: &Painter, index: usize, item: &Item, stroke: Stroke) {
        for part in self.parts.iter().filter(|p| p.index == index) {
            if let Some(trace) = part.trace
                && !trace.strokes.is_empty()
                && item.kind != Command::Node
            {
                for path in &trace.strokes {
                    let points = path.iter().map(|&p| self.map * p).collect();
                    paint.add(egui::Shape::line(
                        points,
                        Stroke::new(stroke.width + 2., stroke.color.gamma_multiply(0.68)),
                    ));
                }
            } else {
                paint.rect_stroke(
                    self.map.transform_rect(part.rect).expand(4.),
                    5.,
                    stroke,
                    StrokeKind::Outside,
                );
            }
        }
    }
}

impl Picture {
    pub(super) fn highlight(&self, plane: &Plane<'_>, paint: &Painter, hit: Option<usize>) {
        let ink = self.ink;
        if let Some(i) = hit.filter(|i| Some(*i) != self.selected) {
            plane.mark(
                paint,
                i,
                &self.items[i],
                Stroke::new(1.3, ink.gamma_multiply(0.75)),
            );
        }
        if let Some(i) = self.selected.or(self.start) {
            let item = &self.items[i];
            plane.mark(paint, i, item, Stroke::new(2., ink));
            if self.tool == Tool::Select {
                let positions = plane.handles(item);
                if item.kind == Command::Curve && positions.len() == 4 {
                    controls(paint, &positions, ink);
                }
                for p in positions {
                    paint.circle(p, 5., Color32::WHITE, Stroke::new(2., ink));
                }
            }
        }
    }

    pub(super) fn preview(&self, s: &str, plane: &Plane<'_>, paint: &Painter, p: Pos2, snap: bool) {
        let ink = self.ink;
        let stroke = Stroke::new(1.8, ink);
        if let Some(i) = self.start
            && let Some(rect) = plane.item_rect(i)
        {
            if let Some(j) = plane.pick(&self.items, p)
                && let Some(end) = plane.item_rect(j)
                && let Some(angle) = self.angle(s, plane, i, j)
            {
                paint.add(route::curve(rect.center(), end.center(), angle, stroke));
                paint.rect_stroke(end.expand(4.), 4., stroke, StrokeKind::Outside);
            } else {
                paint.arrow(rect.center(), p - rect.center(), stroke);
            }
            return;
        }
        match self.drag {
            Some(Drag::Draw(begin)) => {
                if let Some(mapping) = self.mapping {
                    let a = plane.screen(plane.cm(begin, mapping, snap), mapping);
                    let b = plane.screen(plane.cm(p, mapping, snap), mapping);
                    preview_shape(paint, self.tool, a, b, stroke);
                }
            }
            Some(Drag::Move(i, start, part)) => {
                self.movement(plane, paint, i, part, p - start, snap)
            }
            Some(Drag::Bend(i)) => {
                if let Some((a, b, angle)) = self.bow(s, plane, i, p) {
                    paint.add(route::curve(a, b, angle, stroke));
                    paint.text(
                        p - vec2(0., 12.),
                        Align2::CENTER_BOTTOM,
                        format!("{angle}°"),
                        FontId::monospace(14.),
                        ink,
                    );
                }
            }
            _ if self.tool == Tool::Node => {
                if let Some(mapping) = self.mapping {
                    let center = plane.screen(plane.cm(p, mapping, snap), mapping);
                    let name = if self.name.trim().is_empty() {
                        "Node"
                    } else {
                        &self.name
                    };
                    let size = vec2((name.len() as f32 * 8. + 30.).clamp(55., 180.), 37.);
                    paint.rect(
                        Rect::from_center_size(center, size),
                        5.,
                        Color32::WHITE,
                        stroke,
                        StrokeKind::Inside,
                    );
                    paint.text(
                        center,
                        Align2::CENTER_CENTER,
                        short(name, 18),
                        FontId::proportional(14.),
                        ink,
                    );
                }
            }
            _ => {}
        }
    }

    fn movement(
        &self,
        plane: &Plane<'_>,
        paint: &Painter,
        i: usize,
        part: Option<usize>,
        d: Vec2,
        snap: bool,
    ) {
        let item = &self.items[i];
        let Some(mapping) = item.mapping else {
            return;
        };
        let delta = snap_cm(d / plane.unit / mapping.scale, snap) * plane.unit * mapping.scale;
        let stroke = Stroke::new(1.8, self.ink);
        if let Some(which) = part {
            let mut points = plane.handles(item);
            points[which] += delta;
            paint.circle_filled(points[which], 5., self.ink);
            match (item.kind, points[..].len()) {
                (Command::Curve, 4) => {
                    controls(paint, &points, self.ink);
                    let bezier = [points[0], points[1], points[2], points[3]];
                    paint.add(CubicBezierShape::from_points_stroke(
                        bezier,
                        false,
                        Color32::TRANSPARENT,
                        stroke,
                    ));
                }
                (Command::Rectangle, 2) => {
                    preview_shape(paint, Tool::Rectangle, points[0], points[1], stroke)
                }
                _ => {
                    paint.add(egui::Shape::line(points, stroke));
                }
            }
        } else if let Some(rect) = plane.item_rect(i) {
            let ghost = rect.translate(delta);
            paint.rect(
                ghost,
                4.,
                self.ink.gamma_multiply(0.12),
                stroke,
                StrokeKind::Outside,
            );
            paint.line_segment([rect.center(), ghost.center()], stroke);
        }
    }

    pub(super) fn footer(&self, ui: &mut Ui, plane: &Plane<'_>, here: Option<Pos2>, snap: bool) {
        ui.horizontal_wrapped(|ui| {
            if let Some(note) = &self.note {
                ui.colored_label(ui.visuals().warn_fg_color, note);
            } else {
                let selected = self.selected.map(|i| self.items[i].kind);
                ui.small(match (self.tool, selected) {
                    (Tool::Select, Some(Command::Curve)) => {
                        "Drag an endpoint or a control handle to reshape the curve"
                    }
                    (Tool::Select, Some(Command::Connect)) => {
                        "Drag the connection to set the bend  ·  Esc to cancel"
                    }
                    (Tool::Select, _) => {
                        "Drag to move or bend  ·  Scroll to zoom  ·  Middle-drag to pan"
                    }
                    _ => "Esc to return to Select",
                });
            }
            if let (Some(p), Some(mapping)) = (here, self.mapping) {
                let xy = plane.cm(p, mapping, snap);
                ui.weak(format!("x {:0.2}   y {:0.2} cm", xy.x, xy.y));
            }
        });
    }
}

fn controls(paint: &Painter, pts: &[Pos2], ink: Color32) {
    for pair in pts.as_chunks::<2>().0 {
        paint.extend(egui::Shape::dashed_line(
            pair,
            Stroke::new(1.3, ink),
            4.,
            3.,
        ));
    }
}
fn preview_shape(paint: &Painter, tool: Tool, a: Pos2, b: Pos2, stroke: Stroke) {
    let fill = stroke.color.gamma_multiply(0.09);
    match tool {
        Tool::Line => {
            paint.line_segment([a, b], stroke);
        }
        Tool::Rectangle => {
            paint.rect(
                Rect::from_two_pos(a, b),
                0.,
                fill,
                stroke,
                StrokeKind::Inside,
            );
        }
        Tool::Circle => {
            paint.circle(a, a.distance(b), fill, stroke);
        }
        Tool::Curve => {
            let d = b - a;
            let off = vec2(d.y, -d.x) * 0.33;
            let pts = [a, a + d * 0.33 + off, b - d * 0.33 + off, b];
            paint.add(CubicBezierShape::from_points_stroke(
                pts,
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
        }
        _ => {}
    }
}
