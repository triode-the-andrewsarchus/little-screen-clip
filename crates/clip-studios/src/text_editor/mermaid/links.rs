//! An inspector-assisted connection and a pointer drag resolve to the same
//! authored edit. Retargeting keeps the arrow, its caption and its styling.
use super::*;
use crate::text_editor::builder::drag_arrow;
use egui::{Painter, Pos2, Response, Ui};
use mermaid::Edge;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    Start,
    Finish,
}

#[derive(Clone)]
pub(super) enum Link {
    New(String),
    Move(Edge, End),
}

impl Link {
    fn paint(
        &self,
        paint: &Painter,
        fixed: Pos2,
        pointer: Pos2,
        hover: Option<&Target>,
        accent: Color32,
    ) {
        let (a, b) = if matches!(self, Link::Move(_, End::Start)) {
            (pointer, fixed)
        } else {
            (fixed, pointer)
        };
        let valid = matches!(hover, Some(Target::Node(id)) if self.accepts(id));
        paint.circle_filled(fixed, 4., accent);
        drag_arrow(
            paint,
            a,
            b,
            Stroke::new(if valid { 3. } else { 2. }, accent),
        );
        paint.ctx().set_cursor_icon(if valid {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Grabbing
        });
    }

    pub(super) fn prompt(&self) -> String {
        match self {
            Self::New(from) => format!("Connect from {from} · Choose a destination"),
            Self::Move(edge, End::Start) => {
                format!("Choose a new start for the arrow to {}", edge.to)
            }
            Self::Move(edge, End::Finish) => {
                format!("Choose a new end for the arrow from {}", edge.from)
            }
        }
    }

    pub(super) fn accepts(&self, node: &str) -> bool {
        match self {
            Self::New(from) => from != node,
            Self::Move(edge, _) => edge.from != node && edge.to != node,
        }
    }

    fn finish(self, target: Option<&Target>, label: &str) -> Option<Change> {
        let Target::Node(node) = target? else {
            return None;
        };
        if !self.accepts(node) {
            return None;
        }
        let node = node.clone();
        Some(match self {
            Self::New(from) => Change::Connect {
                from,
                to: node,
                label: label.into(),
            },
            Self::Move(edge, end) => {
                let (from, to) = match end {
                    End::Start => (node, edge.to),
                    End::Finish => (edge.from, node),
                };
                Change::Reconnect {
                    edge: edge.id,
                    from,
                    to,
                }
            }
        })
    }
}

pub(super) struct Handles<'a> {
    pub(super) edge: &'a Edge,
    pub(super) a: Pos2,
    pub(super) b: Pos2,
}

impl Handles<'_> {
    pub(super) fn paint(&self, paint: &Painter, cursor: Option<Pos2>, accent: Color32) {
        for center in [self.a, self.b] {
            let hot = cursor.is_some_and(|pos| center.distance(pos) <= 9.);
            paint.circle(
                center,
                if hot { 6. } else { 4.5 },
                Color32::WHITE,
                (2.4, accent),
            );
            if hot {
                paint.ctx().set_cursor_icon(egui::CursorIcon::Grab);
            }
        }
    }

    fn grab(&self, origin: Pos2) -> Option<(Link, Pos2)> {
        let (end, fixed) = if self.a.distance(origin) <= 9. {
            (End::Start, self.b)
        } else if self.b.distance(origin) <= 9. {
            (End::Finish, self.a)
        } else {
            return None;
        };
        Some((Link::Move(self.edge.clone(), end), fixed))
    }
}

impl MermaidEditor {
    pub(super) fn choose(&mut self, target: Option<Target>, from_list: bool) {
        if let Some(link) = self.link.as_ref() {
            if let Some(change) = link.clone().finish(target.as_ref(), &self.connection_label) {
                self.queue(change);
            }
            return;
        }
        self.select(target);
        self.reveal_on_canvas = from_list;
    }

    pub(super) fn drag_connection(
        &mut self,
        ui: &Ui,
        response: &Response,
        origin_node: Option<Target>,
        hover: Option<&Target>,
        handles: Option<&Handles<'_>>,
        accent: Color32,
    ) {
        use egui::PointerButton::Primary;
        if response.drag_started_by(Primary)
            && let Some(origin) = ui.input(|i| i.pointer.press_origin())
        {
            self.drag = handles.and_then(|pair| pair.grab(origin)).or_else(|| {
                let Target::Node(from) = origin_node? else {
                    return None;
                };
                Some((Link::New(from), origin))
            });
            if self.drag.is_some() {
                self.link = None;
                response.request_focus();
            }
        }
        if response.drag_stopped_by(Primary) {
            if let Some((link, _)) = self.drag.take()
                && let Some(change) = link.finish(hover, &self.connection_label)
            {
                self.queue(change);
            }
        } else if !response.dragged_by(Primary) {
            self.drag = None;
        } else if let Some((link, fixed)) = &self.drag
            && let Some(pointer) = ui.input(|i| i.pointer.interact_pos())
        {
            link.paint(
                &ui.painter_at(response.rect),
                *fixed,
                pointer,
                hover,
                accent,
            );
        }
    }

    pub(super) fn endpoints(&mut self, ui: &mut Ui, palette: &AppPalette, edge: &Edge) {
        ui.horizontal_wrapped(|ui| {
            for (label, end) in [("Move start…", End::Start), ("Move end…", End::Finish)] {
                if ui
                    .add(ButtonRole::Secondary.button(label, palette).compact())
                    .on_hover_text("Choose another step on the canvas or in the list")
                    .clicked()
                {
                    self.link = Some(Link::Move(edge.clone(), end));
                }
            }
            if edge.from != edge.to
                && ui
                    .add(ButtonRole::Secondary.button("Reverse", palette).compact())
                    .on_hover_text("Swap the ends and keep the arrow’s label and stroke")
                    .clicked()
            {
                self.queue(Change::Reconnect {
                    edge: edge.id.clone(),
                    from: edge.to.clone(),
                    to: edge.from.clone(),
                });
            }
        });
    }
}
