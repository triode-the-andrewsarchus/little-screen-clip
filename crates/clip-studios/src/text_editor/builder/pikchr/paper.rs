use super::*;
use crate::text_editor::builder::drawing::drag_arrow;
use egui::{PointerButton::Primary, Response};

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Pan,
    Move(usize, Pos2),
    Size(usize),
    Point(usize, usize),
    Via(usize),
    Line(Pos2),
    Join,
}

fn rounded(v: Vec2, snap: bool) -> Vec2 {
    let scale = if snap { 8. } else { 1000. };
    (v * scale).round() / scale
}

impl Plane<'_> {
    fn inches(&self, pt: Pos2, snap: bool) -> Vec2 {
        rounded((pt - self.origin) / self.unit, snap)
    }
    fn to_screen(&self, p: Vec2) -> Pos2 {
        self.origin + self.unit * p
    }
    fn size_handle(&self, item: &Item) -> Option<Pos2> {
        let bounds = item.bounds?;
        item.resizable()
            .then(|| self.to_screen(bounds.right_top().to_vec2()))
    }
}

impl Figure {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: drawing::plane::Page<'_>,
    ) -> Option<String> {
        let s = page.source;
        let p = page.palette;
        self.toolbar(ui, p, view);
        let sheet = page.open(ui, view, &mut self.input, &self.items)?;
        sheet.render(ui, Default::default());
        if let Some(i) = view.take_index(self.items.len()) {
            self.select(s, Some(i));
        }
        for part in &sheet.plane.parts {
            self.items[part.index].bounds = part.bounds;
        }
        let draft = self.interact(ui, s, view, &sheet, sheet.snap);
        if draft.is_some() && self.input.tool != Tool::Connect {
            view.manual = true;
        }
        if matches!(self.input.drag, Some(Drag::Pan)) {
            view.pan(sheet.response.drag_delta());
        }
        self.highlights(s, &sheet, sheet.pointer, sheet.snap);
        self.status(ui, &sheet.plane, sheet.pointer, sheet.snap);
        draft
    }

    fn interact(
        &mut self,
        ui: &Ui,
        s: &str,
        view: &mut View,
        sheet: &Sheet<'_>,
        snap: bool,
    ) -> Option<String> {
        let r = &sheet.response;
        if r.clicked_by(Primary) || r.drag_started_by(Primary) {
            let pt = drawing::press(ui, r).filter(|p| r.rect.contains(*p))?;
            let plane = &sheet.plane;
            let hit = plane.pick(pt);
            match self.input.tool {
                Tool::Select => self.press(s, r, plane, pt, hit),
                Tool::Shape => {
                    let draft = self.add_object(s, Some(plane.inches(pt, snap)))?;
                    view.focus = Some(self.items.len().to_string());
                    return Some(draft);
                }
                Tool::Line if !r.clicked() => self.input.drag = Some(Drag::Line(pt)),
                Tool::Connect => return self.join(s, view, hit, r.clicked()),
                _ => {}
            }
        }
        if r.drag_stopped_by(Primary) {
            let drag = self.input.drag.take()?;
            let Some(pt) = clip_ui::ui_ext::drag_position(ui, r).filter(|p| r.rect.contains(*p))
            else {
                self.cancel();
                return None;
            };
            return self.finish(s, view, &sheet.plane, pt, snap, drag);
        }
        None
    }

    fn join(
        &mut self,
        s: &str,
        view: &mut View,
        hit: Option<usize>,
        click: bool,
    ) -> Option<String> {
        let Some(i) = hit.filter(|&i| !self.items[i].line()) else {
            self.cancel();
            self.input.note = Some("Choose a shape.");
            return None;
        };
        self.input.note = None;
        if let Some(from) = self.input.start.take() {
            let change = self.connect(s, from, i)?;
            view.focus = Some(self.items.len().to_string());
            return Some(change);
        }
        self.input.start = Some(i);
        if !click {
            self.input.drag = Some(Drag::Join);
        }
        None
    }

    fn grab(&self, s: &str, plane: &Plane<'_>, pt: Pos2) -> Option<Drag> {
        let i = self.selected?;
        let item = &self.items[i];
        if plane
            .size_handle(item)
            .is_some_and(|p| p.distance(pt) < 10.)
        {
            return Some(Drag::Size(i));
        }
        let n = item
            .waypoints(s)
            .iter()
            .position(|p| plane.to_screen(p.value()).distance(pt) <= 10.)?;
        Some(Drag::Point(i, n))
    }

    fn press(
        &mut self,
        s: &str,
        response: &Response,
        plane: &Plane<'_>,
        pt: Pos2,
        hit: Option<usize>,
    ) {
        if !response.clicked()
            && let Some(drag) = self.grab(s, plane, pt)
        {
            self.input.drag = Some(drag);
            return;
        }
        self.select(s, hit);
        self.form.focus = response.double_clicked();
        if response.clicked() {
            return;
        }
        let Some(i) = hit else {
            self.input.drag = Some(Drag::Pan);
            return;
        };
        let item = &self.items[i];
        if item.line() {
            if item.path().is_some() {
                self.input.drag = Some(Drag::Via(i));
            } else {
                self.input.note = Some("Drag a circular handle to move a path point.");
            }
        } else if item.auto() || item.anchor(s).is_some() {
            self.input.drag = Some(Drag::Move(i, pt));
        } else {
            self.input.note =
                Some("This position uses a reference or expression. Edit it in Source.");
        }
    }

    fn finish(
        &mut self,
        s: &str,
        view: &mut View,
        plane: &Plane<'_>,
        pt: Pos2,
        snap: bool,
        drag: Drag,
    ) -> Option<String> {
        let target = plane.inches(pt, snap);
        let draft = match drag {
            Drag::Join => return self.join(s, view, plane.pick(pt), true),
            Drag::Pan => return None,
            Drag::Move(i, origin) => {
                let center = self.items[i].bounds?.center().to_vec2();
                let next = center + rounded((pt - origin) / plane.unit, snap);
                if next == center {
                    return None;
                }
                self.relocate(s, i, next, view)
            }
            Drag::Size(i) => self.items[i].resized(s, self.size(i, target)?),
            Drag::Point(i, n) => self.items[i].waypoint(s, n, target),
            Drag::Via(i) => self.items[i].via(s, target),
            Drag::Line(start) => {
                let first = plane.inches(start, snap);
                if first == target {
                    return None;
                }
                let link = self.add.link(&coord(first), &coord(target), "", "");
                let proposed = self.place(s, &link)?;
                view.focus = Some(self.items.len().to_string());
                return Some(proposed);
            }
        };
        if draft.is_some()
            && let Some(i) = self.selected
        {
            view.focus.get_or_insert_with(|| i.to_string());
        }
        if draft.is_none() {
            self.input.note = Some("This change uses a computed value. Edit it in Source.");
        }
        draft
    }

    fn size(&self, i: usize, corner: Vec2) -> Option<Vec2> {
        let center = self.items[i].bounds?.center().to_vec2();
        let size = ((corner - center).abs() * 2.).clamp(Vec2::splat(0.08), Vec2::splat(100.));
        Some(if self.items[i].class == Class::Circle {
            Vec2::splat(size.max_elem())
        } else {
            size
        })
    }

    fn highlights(&self, s: &str, sheet: &Sheet<'_>, pointer: Option<Pos2>, snap: bool) {
        let plane = &sheet.plane;
        let paint = &sheet.paint;
        let hit = pointer.and_then(|pt| plane.pick(pt));
        if let Some(i) = hit.filter(|v| Some(*v) != self.selected) {
            plane.mark(
                paint,
                i,
                Stroke::new(1.5, self.input.ink.gamma_multiply(0.65)),
                Vec2::ZERO,
            );
        }
        let stroke = Stroke::new(2., self.input.ink);
        if let Some(i) = self.selected.or(self.input.start) {
            let item = &self.items[i];
            plane.mark(paint, i, stroke, Vec2::ZERO);
            if self.input.tool == Tool::Select {
                if let Some(pt) = plane.size_handle(item) {
                    paint.rect(
                        Rect::from_center_size(pt, Vec2::splat(10.)),
                        2.,
                        Color32::WHITE,
                        stroke,
                        StrokeKind::Middle,
                    );
                }
                for p in item.waypoints(s) {
                    paint.circle(plane.to_screen(p.value()), 5., Color32::WHITE, stroke);
                }
            }
        }
        if let Some(pt) = pointer {
            self.ghost(s, sheet, pt, hit, snap);
        }
    }

    fn join_preview(
        &self,
        sheet: &Sheet<'_>,
        pt: Pos2,
        start: usize,
        hit: Option<usize>,
        stroke: Stroke,
    ) -> Option<()> {
        let (plane, paint) = (&sheet.plane, &sheet.paint);
        let mut points = vec![plane.item_rect(start)?.center()];
        if let Some(to) = hit
            && let Some(via) = self.route(start, to)
        {
            points.extend(via.into_iter().map(|q| plane.to_screen(q)));
            points.push(plane.item_rect(to)?.center());
        } else {
            points.push(pt);
        }
        paint.add(egui::Shape::line(points, stroke));

        Some(())
    }

    fn path_preview(
        &self,
        sheet: &Sheet<'_>,
        i: usize,
        mut points: Vec<Pos2>,
        stroke: Stroke,
    ) -> Option<()> {
        let locate = |name: &str| {
            Some(
                sheet
                    .plane
                    .item_rect(self.names.iter().position(|n| n == name)?)?
                    .center(),
            )
        };
        if let Some((from, to)) = self.items[i].path() {
            points.insert(0, locate(from)?);
            points.push(locate(to)?);
        }
        sheet.paint.add(egui::Shape::line(points, stroke));
        Some(())
    }

    fn ghost(
        &self,
        s: &str,
        sheet: &Sheet<'_>,
        pt: Pos2,
        hit: Option<usize>,
        snap: bool,
    ) -> Option<()> {
        let (plane, paint) = (&sheet.plane, &sheet.paint);
        let stroke = Stroke::new(2., self.input.ink);
        let target = plane.inches(pt, snap);
        let mark = plane.to_screen(target);
        if let Some(start) = self.input.start {
            return self.join_preview(sheet, pt, start, hit, stroke);
        }
        let (shape, rect) = match self.input.drag {
            Some(Drag::Move(i, origin)) => {
                let delta = rounded((pt - origin) / plane.unit, snap) * plane.unit;
                (self.items[i].class, plane.item_rect(i)?.translate(delta))
            }
            Some(Drag::Size(i)) => {
                let size = self.size(i, target)? * plane.unit.abs();
                (
                    self.items[i].class,
                    Rect::from_center_size(plane.item_rect(i)?.center(), size),
                )
            }
            Some(Drag::Via(i)) => return self.path_preview(sheet, i, vec![mark], stroke),
            Some(Drag::Point(i, n)) => {
                let item = &self.items[i];
                let mut points: Vec<_> = item
                    .waypoints(s)
                    .into_iter()
                    .map(|p| plane.to_screen(p.value()))
                    .collect();
                *points.get_mut(n)? = mark;
                self.path_preview(sheet, i, points, stroke);
                paint.circle(mark, 6., Color32::WHITE, stroke);
                return Some(());
            }
            Some(Drag::Line(begin)) => {
                let at = plane.to_screen(plane.inches(begin, snap));
                if self.add.arrow {
                    drag_arrow(paint, at, mark, stroke);
                } else {
                    paint.line_segment([at, mark], stroke);
                }
                return Some(());
            }
            _ if self.input.tool == Tool::Shape => {
                let size = match self.add.class {
                    Class::Circle => Vec2::splat(0.5),
                    Class::File => vec2(0.5, 0.75),
                    Class::Diamond => vec2(1., 0.75),
                    _ => vec2(0.75, 0.5),
                };
                (
                    self.add.class,
                    Rect::from_center_size(mark, size * plane.unit.abs()),
                )
            }
            _ => return None,
        };
        panel::symbol(
            paint,
            shape,
            rect,
            self.input.ink.gamma_multiply(0.13),
            stroke,
        );
        Some(())
    }

    fn status(&self, ui: &mut Ui, plane: &Plane<'_>, pt: Option<Pos2>, snap: bool) {
        let message = self.input.note.unwrap_or(match self.input.tool {
            Tool::Select if self.flow => "Drag a step to pin the flow. Double-click to rename.",
            Tool::Select => "Drag a shape or a handle. Double-click to rename.",
            Tool::Connect if self.input.start.is_some() => "Choose the destination",
            Tool::Connect => "Drag between shapes or click each in turn",
            Tool::Shape => "Click to place a shape",
            Tool::Line => "Drag to draw a line",
        });
        ui.horizontal_wrapped(|ui| {
            ui.small(message);
            if let Some(pt) = pt {
                let pos = plane.inches(pt, snap);
                ui.weak(format!("x {:.3}   y {:.3} in", pos.x, pos.y));
            }
        });
    }
}
