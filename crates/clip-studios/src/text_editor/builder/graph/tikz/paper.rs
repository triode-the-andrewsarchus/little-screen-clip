use super::*;
use egui::{PointerButton::Primary, Response};

mod feedback;
mod plane;
mod route;
use plane::Plane;
pub(super) use route::Route;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Drag {
    Pan,
    Move(usize, Pos2, Option<usize>),
    Draw(Pos2),
    Join(usize),
    Bend(usize),
}

fn snap_cm(delta: Vec2, snap: bool) -> Vec2 {
    let steps = if snap { 4. } else { 100. };
    (delta * steps).round() / steps
}

impl Picture {
    pub(in crate::text_editor::builder::graph) fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        frame: Option<&NativeFrame>,
    ) -> Option<String> {
        if let Some(i) = view.take_index(self.items.len()) {
            self.select(s, Some(i));
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
            self.tool = Tool::Select;
        }
        self.ink = clip_ui::ui_ext::trace_ink(Color32::WHITE, crate::hex_to_c32(&p.harmonies.base));
        self.toolbar(ui);
        ui.add_space(4.);
        let height = drawing::height(ui, view);
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let paint = ui.painter_at(r);
        paint.rect_filled(r, 4., Color32::WHITE);
        let Some(frame) = frame else {
            self.cancel();
            paint.text(
                r.center(),
                Align2::CENTER_CENTER,
                "Preparing figure…",
                FontId::proportional(15.),
                Color32::DARK_GRAY,
            );
            return None;
        };
        let Some(plane) = Plane::prepare(frame, &self.items, view, ui, &response) else {
            self.cancel();
            let image = frame.layout;
            view.update(ui, &response, image, 5.);
            let _ = frame.paint(
                ui,
                r,
                view.image(image, r),
                Default::default(),
                Color32::WHITE,
            );
            crate::diagram_preview::paint_updating_badge(
                &paint,
                ui,
                r,
                !frame.fresh,
                "Updating figure…",
                "tikz_updating",
                p,
            );
            if frame.fresh {
                ui.small("No selectable objects found. Use Nodes or Source for this picture.");
            }
            return None;
        };
        let snap = view.snap ^ ui.input(|i| i.modifiers.shift);
        let here = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .filter(|pt| r.contains(*pt));
        let hit = here.and_then(|pt| plane.pick(&self.items, pt));
        let draft = self.interact(ui, s, view, &plane, &response, snap);
        if self.drag == Some(Drag::Pan) {
            view.pan(response.drag_delta());
        }
        if view.snap || self.items.is_empty() {
            plane.grid(&paint, r);
        }
        if let Some(error) = frame.paint(ui, r, plane.image, Default::default(), Color32::WHITE) {
            self.note = Some(error);
        }
        self.highlight(&plane, &paint, hit);
        if let Some(pt) = here {
            self.preview(s, &plane, &paint, pt, snap);
        }
        self.footer(ui, &plane, here, snap);
        draft
    }

    fn interact(
        &mut self,
        ui: &Ui,
        s: &str,
        view: &mut View,
        plane: &Plane<'_>,
        response: &Response,
        snap: bool,
    ) -> Option<String> {
        if response.clicked_by(Primary) || response.drag_started_by(Primary) {
            let pt = drawing::press(ui, response)?;
            if !response.rect.contains(pt) {
                return None;
            }
            let i = plane.pick(&self.items, pt);
            let clicked = response.clicked_by(Primary);
            match self.tool {
                Tool::Select => self.press(s, plane, i, pt, clicked),
                Tool::Connect => {
                    let Some(i) = i.filter(|&j| self.items[j].name().is_some()) else {
                        self.note = Some("Choose a named node.".into());
                        return None;
                    };
                    self.note = None;
                    if let Some(from) = self.start.take() {
                        return self.connect(s, view, from, i, self.angle(s, plane, from, i)?);
                    }
                    self.start = Some(i);
                    if !clicked {
                        self.drag = Some(Drag::Join(i));
                    }
                }
                Tool::Node => {
                    let p = plane.cm(pt, self.mapping?, snap);
                    return self.place(s, view, p, p);
                }
                _ if !clicked => self.drag = Some(Drag::Draw(pt)),
                _ => {}
            }
        }
        if response.drag_stopped_by(Primary) {
            let drag = self.drag.take()?;
            self.start = None;
            let pt = response
                .interact_pointer_pos()
                .filter(|p| response.rect.contains(*p))?;
            return self.finish(s, view, plane, snap, drag, pt);
        }
        None
    }

    fn press(&mut self, s: &str, plane: &Plane<'_>, hit: Option<usize>, pt: Pos2, clicked: bool) {
        if !clicked
            && let Some(i) = self.selected
            && let Some(handle) = plane
                .handles(&self.items[i])
                .iter()
                .position(|p| pt.distance(*p) <= 10.)
        {
            self.drag = Some(Drag::Move(i, pt, Some(handle)));
            return;
        }
        self.select(s, hit);
        if clicked {
            return;
        }
        let Some(i) = hit else {
            self.drag = Some(Drag::Pan);
            return;
        };
        let item = &self.items[i];
        if item.mapping.is_some() && !item.points.is_empty() {
            self.drag = Some(Drag::Move(i, pt, None));
        } else if item.kind == Command::Connect && item.route.is_some() {
            self.drag = Some(Drag::Bend(i));
        } else {
            self.note = Some(
                "This placement uses a relative or computed position. Edit it in Source.".into(),
            );
        }
    }

    fn finish(
        &self,
        s: &str,
        view: &mut View,
        plane: &Plane<'_>,
        snap: bool,
        drag: Drag,
        pt: Pos2,
    ) -> Option<String> {
        match drag {
            Drag::Pan => None,
            Drag::Draw(start) => {
                let mapping = self.mapping?;
                self.place(
                    s,
                    view,
                    plane.cm(start, mapping, snap),
                    plane.cm(pt, mapping, snap),
                )
            }
            Drag::Join(from) => {
                let to = plane.pick(&self.items, pt)?;
                self.connect(s, view, from, to, self.angle(s, plane, from, to)?)
            }
            Drag::Move(i, start, part) => {
                let item = &self.items[i];
                let delta = snap_cm((pt - start) / plane.unit / item.mapping?.scale, snap);
                let next = item.shifted(s, delta, part)?;
                self.request(view);
                Some(next)
            }
            Drag::Bend(i) => {
                let (_, _, angle) = self.bow(s, plane, i, pt)?;
                let next = self.items[i].bend(s, angle)?;
                self.request(view);
                Some(next)
            }
        }
    }
}
