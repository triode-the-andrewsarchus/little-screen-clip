use super::*;
use crate::text_editor::builder::drawing::drag_arrow;
use egui::Painter;
use egui::epaint::CubicBezierShape;

impl Picture {
    pub(super) fn highlight(&self, plane: &Plane<'_>, paint: &Painter, hit: Option<usize>) {
        let ink = self.input.ink;
        if let Some(i) = hit.filter(|i| Some(*i) != self.selected) {
            plane.mark(
                paint,
                i,
                Stroke::new(1.3, ink.gamma_multiply(0.75)),
                Vec2::ZERO,
            );
        }
        if let Some(i) = self.selected.or(self.input.start) {
            let item = &self.items[i];
            plane.mark(paint, i, Stroke::new(2., ink), Vec2::ZERO);
            if self.input.tool == Tool::Select {
                let positions = self
                    .grips(plane, i)
                    .map(Vec::from)
                    .unwrap_or_else(|| plane.handles(item));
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
        let ink = self.input.ink;
        let stroke = Stroke::new(1.8, ink);
        if let Some(i) = self.input.start
            && let Some(rect) = plane.item_rect(i)
        {
            if let Some(j) = plane.pick(p)
                && let Some(end) = plane.item_rect(j)
                && let Some(angle) = self.angle(s, plane, i, j)
            {
                paint.add(route::curve(rect.center(), end.center(), angle, stroke));
                paint.rect_stroke(end.expand(4.), 4., stroke, StrokeKind::Outside);
            } else {
                drag_arrow(paint, rect.center(), p, stroke);
            }
            return;
        }
        match self.input.drag {
            Some(Drag::Draw(begin)) => {
                if let Some(mapping) = self.mapping {
                    let a = plane.screen(plane.cm(begin, mapping, snap), mapping);
                    let b = plane.screen(plane.cm(p, mapping, snap), mapping);
                    preview_shape(paint, self.input.tool, a, b, stroke);
                }
            }
            Some(Drag::Move(i, start, part)) => {
                self.movement(plane, paint, i, part, p - start, snap)
            }
            Some(Drag::Radius(i, axis)) => {
                if let Some(shape) = plane.radial_size(&self.items[i], axis, p, snap) {
                    let extent = shape.unit * shape.radii;
                    paint.add(egui::Shape::ellipse_stroke(shape.center, extent, stroke));
                    let end = shape.center
                        + if axis == 0 {
                            vec2(extent.x, 0.)
                        } else {
                            vec2(0., -extent.y)
                        };
                    paint.line_segment([shape.center, end], stroke);
                    paint.circle(end, 5., Color32::WHITE, stroke);
                    paint.text(
                        shape.center - vec2(0., 7.),
                        Align2::CENTER_BOTTOM,
                        format!("{} cm", edit::decimal(shape.radii[axis])),
                        FontId::monospace(13.),
                        ink,
                    );
                }
            }
            Some(Drag::Attach(i, slot, fixed)) => {
                self.attachment(plane, paint, p, (i, slot), fixed, stroke);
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
            _ if self.input.tool == Tool::Node => {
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

    fn attachment(
        &self,
        plane: &Plane<'_>,
        paint: &Painter,
        p: Pos2,
        (i, slot): (usize, usize),
        fixed: Pos2,
        stroke: Stroke,
    ) {
        let Some(target) = self.landing(plane, i, slot, p) else {
            paint.extend(egui::Shape::dashed_line(&[fixed, p], stroke, 5., 4.));
            return;
        };
        let end = target.point;
        paint.rect_stroke(target.rect.expand(4.), 4., stroke, StrokeKind::Outside);
        paint.extend(egui::Shape::dashed_line(&[fixed, end], stroke, 5., 4.));
        paint.circle(end, 5., Color32::WHITE, stroke);
        let anchor = if target.anchor.is_empty() {
            "Auto"
        } else {
            target.anchor
        };
        let caption = format!(
            "{} · {anchor}",
            short(self.items[target.index].name().unwrap_or_default(), 16)
        );
        let galley = paint.layout_no_wrap(caption, FontId::proportional(13.), stroke.color);
        let rect = clip_ui::ui_ext::clamp_overlay_rect(
            p + vec2(12., 18.),
            galley.size() + vec2(16., 10.),
            paint.clip_rect(),
        );
        paint.rect(rect, 4., Color32::WHITE, stroke, StrokeKind::Inside);
        paint.galley(rect.min + vec2(8., 5.), galley, stroke.color);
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
        let stroke = Stroke::new(1.8, self.input.ink);
        if let Some(which) = part {
            let mut points = plane.handles(item);
            points[which] += delta;
            paint.circle_filled(points[which], 5., self.input.ink);
            match (item.kind, points[..].len()) {
                (Command::Curve, 4) => {
                    controls(paint, &points, self.input.ink);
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
            plane.mark(paint, i, stroke, delta);
            paint.line_segment([rect.center(), rect.center() + delta], stroke);
        }
    }

    pub(super) fn footer(&self, ui: &mut Ui, plane: &Plane<'_>, here: Option<Pos2>, snap: bool) {
        ui.horizontal_wrapped(|ui| {
            if let Some(note) = self.input.note {
                ui.colored_label(ui.visuals().warn_fg_color, note);
            } else {
                let selected = self.selected.map(|i| self.items[i].kind);
                ui.small(match (self.input.tool, selected) {
                    (Tool::Select, _)
                        if self
                            .selected
                            .is_some_and(|i| self.items[i].has_radial_handles()) =>
                    {
                        "Drag the rim handles to resize  ·  Drag the shape to move"
                    }
                    (Tool::Select, Some(Command::Curve)) => {
                        "Drag an endpoint or a control handle to reshape the curve"
                    }
                    (Tool::Select, Some(Command::Connect)) => {
                        "Drag a ring to reconnect  ·  Drag the line to bend  ·  Esc cancels"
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
        Tool::Ellipse => {
            let radii = (a - b).abs();
            paint.add(egui::Shape::ellipse_filled(a, radii, fill));
            paint.add(egui::Shape::ellipse_stroke(a, radii, stroke));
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
