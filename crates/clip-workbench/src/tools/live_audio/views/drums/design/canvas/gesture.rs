use super::*;

impl Editor {
    pub(super) fn input(
        &mut self,
        ui: &Ui,
        r: &Response,
        point: Option<Pt>,
        map: Map,
        face: &mut Face,
        sheet: &Sheet,
    ) -> Option<Gesture> {
        self.delete(ui, face, sheet);
        if r.dragged_by(PointerButton::Middle) {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            return None;
        }
        let Some(p) = point else {
            if !ui.input(|i| i.pointer.primary_down()) {
                self.surface.cancel();
            }
            return None;
        };
        let under = sheet.cut_at(p);
        let movable = under.is_some() && matches!(self.tool, Tool::Move | Tool::Punch);
        let cursor = if self.surface.drag.is_some() {
            CursorIcon::Grabbing
        } else if movable {
            CursorIcon::Grab
        } else {
            CursorIcon::Crosshair
        };
        ui.ctx().set_cursor_icon(cursor);
        if r.secondary_clicked() {
            if self.tool == Tool::Strike {
                return Some(Gesture::Choke);
            }
            self.erase(face, under, sheet, p);
        }
        if self.tool == Tool::Strike
            && r.clicked()
            && p.norm() <= sheet.outline.radius(p.y.atan2(p.x))
        {
            let (radius, angle) = sheet.nearest(p.norm(), p.y.atan2(p.x));
            return Some(Gesture::Play(mw::unit(angle) * radius));
        }
        if matches!(self.tool, Tool::Punch | Tool::Move) {
            self.position(ui, r, map, p, face, sheet);
        } else if matches!(self.tool, Tool::Hammer | Tool::Erase) {
            self.brush(ui, r, map, p, face, sheet);
        }
        None
    }

    fn delete(&mut self, ui: &Ui, face: &mut Face, sheet: &Sheet) {
        if self.page != Page::Holes
            || ui.ctx().text_edit_focused()
            || egui::Popup::is_any_open(ui.ctx())
            || !ui.is_enabled()
        {
            return;
        }
        if !ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)) {
            return;
        }
        match self.focus {
            Selection::Single(origin) if sheet.cuts.iter().any(|p| p.origin == origin) => {
                face.remove(origin)
            }
            Selection::Layer(i) if i < face.patterns.len() => {
                face.patterns.remove(i);
            }
            _ => {}
        }
        self.clear_selection();
    }

    fn position(&mut self, ui: &Ui, r: &Response, map: Map, p: Pt, face: &mut Face, sheet: &Sheet) {
        if r.clicked() {
            if let Some(i) = sheet.cut_at(p) {
                self.focus = Selection::Single(sheet.cuts[i].origin);
                self.tool = Tool::Move;
            } else if self.tool == Tool::Punch {
                self.place(
                    ui,
                    sheet,
                    face,
                    None,
                    Cut {
                        center: p.into(),
                        tool: self.cutter,
                    },
                );
                self.focus = Selection::None;
            } else {
                self.clear_selection();
            }
        }
        if r.drag_started_by(PointerButton::Primary) {
            self.clear_selection();
            if let Some(start) = ui
                .input(|i| i.pointer.press_origin())
                .map(|pt| map.point(pt))
                && let Some(i) = sheet.cut_at(start)
            {
                let h = &sheet.cuts[i];
                self.focus = Selection::Single(h.origin);
                self.surface.drag = Some(h.bore.center - start);
                self.tool = Tool::Move;
            }
        }
        if let (Some(offset), Selection::Single(origin)) = (self.surface.drag, self.focus)
            && let Some(i) = sheet.cuts.iter().position(|item| item.origin == origin)
        {
            let center = p + offset;
            if (sheet.cuts[i].bore.center - center).norm_squared() > 1e-12 {
                self.place(
                    ui,
                    sheet,
                    face,
                    Some(i),
                    Cut {
                        center: center.into(),
                        ..sheet.cuts[i].cut
                    },
                );
            }
        }
        if r.drag_stopped() {
            self.surface.cancel();
        }
    }

    fn erase(&mut self, face: &mut Face, under: Option<usize>, sheet: &Sheet, p: Pt) {
        if let Some(i) = under
            && self.tool != Tool::Hammer
        {
            face.remove(sheet.cuts[i].origin);
            self.focus = Selection::None;
        } else if let Some(i) = face.painted.iter().rposition(|mark| {
            (Pt::from(mark.center) - p).norm() * sheet.radius_mm <= mark.diameter_mm * 0.6
        }) {
            face.painted.remove(i);
        }
    }

    fn brush(&mut self, ui: &Ui, r: &Response, map: Map, p: Pt, face: &mut Face, sheet: &Sheet) {
        if r.drag_started_by(PointerButton::Primary) {
            self.surface.last = None;
        }
        let painting = r.clicked()
            || r.dragged_by(PointerButton::Primary)
            || r.drag_stopped_by(PointerButton::Primary);
        if !painting {
            return;
        }
        if self.tool == Tool::Erase {
            self.erase(face, sheet.cut_at(p), sheet, p);
        } else {
            let start = ui
                .input(|i| i.pointer.press_origin())
                .map_or(p, |p| map.point(p));
            if self.surface.last.is_none() {
                self.impress(ui, face, sheet, start);
                self.surface.last = Some(start);
            }
            self.stroke(ui, face, sheet, p);
        }
        if r.clicked() || r.drag_stopped() {
            self.surface.cancel();
        }
    }

    fn stroke(&mut self, ui: &Ui, face: &mut Face, sheet: &Sheet, end: Pt) {
        let Some(from) = self.surface.last else {
            return;
        };
        let line = end - from;
        let step = 0.66 * face.hammer.diameter_mm / sheet.radius_mm;
        let distance = line.norm();
        let count = (distance / step) as usize;
        if count == 0 {
            return;
        }
        let delta = line * (step / distance);
        for j in 1..=count.min(mw::MAX_MARKS) {
            self.impress(ui, face, sheet, from + delta * j as f32);
        }
        self.surface.last = Some(from + delta * count as f32);
    }

    fn impress(&mut self, ui: &Ui, face: &mut Face, sheet: &Sheet, p: Pt) {
        if face.painted.len() >= mw::MAX_MARKS {
            self.warn(ui, "Clear some painted impressions first");
        } else if sheet.metal(p) {
            face.painted.push(face.hammer.strike(p));
        }
    }
}
