//! A handle has priority over any node underneath it. Both worker artwork
//! and the editable board use screen-space targets, independent of zoom.
use super::*;
use egui::{CursorIcon, Painter, PointerButton::Primary, Response};

#[derive(Clone, Copy)]
pub(in crate::text_editor::builder) struct Handles {
    pub edge: usize,
    pub ends: [Pos2; 2],
    pub enabled: [bool; 2],
}

pub(in crate::text_editor::builder) enum HandleGesture {
    Active,
    Released(usize),
}

impl Handles {
    fn hit(self, at: Pos2) -> Option<usize> {
        (0..2).find(|&side| self.enabled[side] && self.ends[side].distance(at) < 10.)
    }

    pub fn interact(
        self,
        ui: &Ui,
        response: &Response,
        drag: &mut Option<usize>,
    ) -> Option<HandleGesture> {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            *drag = None;
            return None;
        }
        if let Some(side) = drawing::press(ui, response).and_then(|at| self.hit(at)) {
            if response.drag_started_by(Primary) {
                *drag = Some(side);
            }
            return Some(HandleGesture::Active);
        }
        let side = (*drag)?;
        if response.drag_stopped_by(Primary) {
            *drag = None;
            Some(HandleGesture::Released(side))
        } else {
            Some(HandleGesture::Active)
        }
    }

    pub fn paint(
        self,
        paint: &Painter,
        ink: Color32,
        paper: Color32,
        pt: Option<Pos2>,
        drag: Option<usize>,
    ) {
        let hot = drag.or_else(|| pt.and_then(|p| self.hit(p)));
        if let (Some(side), Some(pointer)) = (drag, pt) {
            let mut ends = self.ends;
            ends[side] = pointer;
            drawing::drag_arrow(paint, ends[0], ends[1], Stroke::new(1.9, ink));
        }
        if hot.is_some() {
            paint.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        for (i, end) in self.ends.into_iter().enumerate() {
            if self.enabled[i] {
                paint.circle(
                    end,
                    if hot == Some(i) { 7. } else { 5. },
                    paper,
                    Stroke::new(2., ink),
                );
            }
        }
    }
}

impl Board {
    pub(super) fn handles(&self, view: &View, r: Rect) -> Option<Handles> {
        if self.moving
            || self.outgoing.is_some()
            || self.connect.is_some()
            || self.editable_ends == [false; 2]
        {
            return None;
        }
        let Pick::Link(edge) = self.selected? else {
            return None;
        };
        let path = self.paths.get(edge)?;
        let ends = [*path.first()?, *path.last()?]
            .map(|p| view.camera.screen([p.x.into(), p.y.into()], r));
        (ends[0].distance(ends[1]) > 20.).then_some(Handles {
            edge,
            ends,
            enabled: self.editable_ends,
        })
    }

    pub(super) fn pointer(
        &mut self,
        ui: &Ui,
        response: &Response,
        view: &mut View,
        hover: Option<Pick>,
        handles: Option<Handles>,
    ) -> Option<Gesture> {
        if let Some(handles) = handles {
            match handles.interact(ui, response, &mut self.handle_drag) {
                Some(HandleGesture::Active) => return None,
                Some(HandleGesture::Released(side)) => {
                    let Pick::Port(target) = hover? else {
                        return None;
                    };
                    return Some(Gesture::Reconnect(handles.edge, side, target));
                }
                None => {}
            }
        } else {
            self.handle_drag = None;
        }
        // Once a drag starts, Undo belongs to the document, even when an
        // event or relationship field had focus on the preceding frame.
        if response.clicked() || response.drag_started_by(Primary) {
            response.request_focus();
        }
        if response.drag_started_by(Primary) && self.outgoing.is_none() {
            self.drag = ui.input(|i| i.pointer.press_origin()).and_then(|start| {
                let pt = world(&view.camera, start, response.rect);
                match self.pick(pt, view.camera.scale as f32) {
                    Some(Pick::Port(port)) if !self.cards[port.node].section => Some((port, start)),
                    _ => None,
                }
            });
        }
        self.gesture(ui, response, view, hover)
    }
}
