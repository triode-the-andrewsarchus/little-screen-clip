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
