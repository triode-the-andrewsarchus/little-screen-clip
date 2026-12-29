use super::*;
use crate::text_editor::builder::drawing::drag_arrow;
use edit::Props;
use egui::{CursorIcon, PointerButton::Primary};

#[derive(Clone, Copy)]
pub(in crate::text_editor::builder::graph) enum Drag {
    Pan,
    Join(usize),
    Swap(usize),
    Shift(usize, Pos2),
    Size(usize, Pos2),
}

struct Preview {
    index: usize,
    bounds: Rect,
    size: bool,
    value: Vec2,
}

impl Preview {
    fn apply(self, s: &str, item: &Item) -> Option<String> {
        let props = Props::item(s, item);
        if self.size {
            let [w, h] = [self.value.x, self.value.y].map(drawing::plane::decimal);
            props.set(&[("width", &w), ("height", &h)])
        } else {
            props.translate(self.value)
        }
    }
}

fn steps(v: Vec2, snap: bool) -> Vec2 {
    let step = if snap { Item::GRID } else { 1. };
    (v / step).round() * step
}

impl Editor {
    pub(in crate::text_editor::builder::graph) fn show(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        page: drawing::plane::Page<'_>,
        board: &mut Board,
    ) -> Option<String> {
        let s = page.source;
        let p = page.palette;
        self.restore(s, view);
        let header = self.header(ui, s, p, view);
        ui.add_space(4.);
        let next = if view.matrix {
            let event = board.graph(ui, view, drawing::height(ui, view), p);
            match event {
                Some(Gesture::Select(Some(Pick::Link(k)))) => {
                    self.select(s, Some(self.links[k].0));
                    None
                }
                Some(Gesture::Join(a, b)) => {
                    self.connect(s, view, self.nodes[a.node], self.nodes[b.node])
                }
                _ => None,
            }
        } else if let Some(sheet) = page.open(ui, view, &mut self.input, &self.scene.items) {
            let edit = self.interact(ui, s, view, &sheet);
            self.feedback(ui, s, &sheet);
            edit
        } else {
            None
        };
        self.help(ui, view);
        board.selected = self.pick();
        header.or(next)
    }

    fn resize_handle(&self, s: &str, plane: &Plane<'_>) -> Option<(usize, Pos2)> {
        let i = self.selected?;
        let node = &self.scene.items[i];
        if self.input.tool != Tool::Move || node.trace() || node.body.is_some() || node.implicit() {
            return None;
        }
        let props = Props::item(s, node);
        for name in ["width", "height"] {
            if props.get(name).is_some_and(|v| v.parse::<f32>().is_err()) {
                return None;
            }
        }
        Some((i, plane.item_rect(i)?.max + Vec2::splat(4.)))
    }

    fn press(&mut self, s: &str, plane: &Plane<'_>, pt: Pos2, drag: bool) -> Option<[usize; 2]> {
        if let Some((i, handle)) = self.resize_handle(s, plane)
            && pt.distance(handle) < 11.
        {
            self.input.drag = drag.then_some(Drag::Size(i, pt));
            return None;
        }
        let hit = plane.pick(pt);
        self.select(s, hit);
        let Some(i) = hit else {
            self.input.start = None;
            self.input.drag = drag.then_some(Drag::Pan);
            return None;
        };
        if self.scene.items[i].trace() {
            self.input.start = None;
            return None;
        }
        match self.input.tool {
            Tool::Connect => {
                if let Some(from) = self.input.start.take() {
                    return Some([from, i]);
                }
                self.input.start = Some(i);
                self.input.drag = drag.then_some(Drag::Join(i));
            }
            Tool::Order if drag => self.input.drag = Some(Drag::Swap(i)),
            Tool::Move if drag => self.begin_move(s, i, pt),
            _ => {}
        }
        None
    }

    fn begin_move(&mut self, s: &str, i: usize, pt: Pos2) {
        let item = &self.scene.items[i];
        if item.implicit() {
            self.input.note = Some("Make the box explicit to set its position.");
        } else if Props::item(s, item).offset().is_none() {
            self.input.note = Some("Use Source for a calculated offset.");
        } else {
            self.input.drag = Some(Drag::Shift(i, pt));
        }
    }

    fn interact(&mut self, ui: &Ui, s: &str, view: &mut View, sheet: &Sheet<'_>) -> Option<String> {
        let r = &sheet.response;
        let drag = r.drag_started_by(Primary);
        if (r.clicked_by(Primary) || drag)
            && let Some(pt) = drawing::press(ui, r).filter(|pt| r.rect.contains(*pt))
            && let Some([a, b]) = self.press(s, &sheet.plane, pt, drag)
        {
            return self.connect(s, view, a, b);
        }
        if matches!(self.input.drag, Some(Drag::Pan)) {
            view.pan(r.drag_delta());
        }
        if !r.drag_stopped_by(Primary) {
            return None;
        }
        self.input.start = None;
        let drag = self.input.drag.take()?;
        let hit = sheet.pointer.and_then(|pt| sheet.plane.pick(pt));
        match drag {
            Drag::Pan => None,
            Drag::Join(i) => self.connect(s, view, i, hit?),
            Drag::Swap(i) => {
                let next = self.swap_nodes(s, view, i, hit?);
                if next.is_none() {
                    self.input.note = Some("Choose another explicit node in the same group.");
                }
                next
            }
            _ => {
                let preview = self.preview(s, sheet, drag)?;
                let i = preview.index;
                let edit = preview.apply(s, &self.scene.items[i])?;
                view.focus = Some(i.to_string());
                view.manual = true;
                Some(edit)
            }
        }
    }

    fn preview(&self, s: &str, sheet: &Sheet<'_>, drag: Drag) -> Option<Preview> {
        let (i, start, size) = match drag {
            Drag::Shift(i, pt) => (i, pt, false),
            Drag::Size(i, pt) => (i, pt, true),
            _ => return None,
        };
        let rect = sheet.plane.item_rect(i)?;
        let scale = sheet.plane.unit.abs();
        let delta = (sheet.pointer? - start) / scale;
        let (bounds, value) = if size {
            let v = steps(rect.size() / scale + 2. * delta, sheet.snap)
                .clamp(Vec2::splat(16.), Vec2::splat(2048.));
            (Rect::from_center_size(rect.center(), v * scale), v)
        } else {
            let old = Props::item(s, &self.scene.items[i]).offset()?;
            let v = steps(old + delta, sheet.snap);
            (rect.translate((v - old) * scale), v)
        };
        Some(Preview {
            index: i,
            bounds,
            size,
            value,
        })
    }

    fn feedback(&self, ui: &mut Ui, s: &str, sheet: &Sheet<'_>) {
        let preview = self.input.drag.and_then(|d| self.preview(s, sheet, d));
        let mut motion = clip_ui::vectors::svg::Changes::default();
        if let Some(change) = preview.as_ref().filter(|v| !v.size)
            && let Some(part) = sheet.plane.parts.iter().find(|p| p.index == change.index)
        {
            let delta = sheet.plane.map.inverse() * change.bounds.center() - part.rect.center();
            motion
                .translations
                .insert(part.id.to_owned(), [delta.x, delta.y]);
        }
        sheet.render(ui, motion);
        let ink = self.input.ink;
        let stroke = Stroke::new(2., ink);
        let paint = &sheet.paint;
        let plane = &sheet.plane;
        if let Some(i) = self.selected {
            plane.mark(paint, i, stroke, Vec2::ZERO);
        }
        if let Some((_, pos)) = self.resize_handle(s, plane) {
            paint.circle(pos, 5.5, Color32::WHITE, stroke);
            if sheet.pointer.is_some_and(|p| p.distance(pos) < 11.) {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeNwSe);
            }
        }
        let Some(pt) = sheet.pointer else {
            return;
        };
        if let Some(i) = self.input.start
            && let Some(rect) = plane.item_rect(i)
        {
            drag_arrow(paint, rect.center(), pt, stroke);
        }
        if let Some(change) = preview {
            let r = change.bounds;
            paint.rect(r, 5., ink.gamma_multiply(0.10), stroke, StrokeKind::Outside);
            let v = change.value;
            let sep = if change.size { "×" } else { "," };
            paint.text(
                r.center_top() - vec2(0., 4.),
                Align2::CENTER_BOTTOM,
                format!("{} {sep} {}", v.x, v.y),
                FontId::monospace(14.),
                ink,
            );
        } else if let Some(i) = plane.pick(pt).filter(|i| Some(*i) != self.selected) {
            plane.mark(
                paint,
                i,
                Stroke::new(1.5, ink.gamma_multiply(0.72)),
                Vec2::ZERO,
            );
        }
    }
}
