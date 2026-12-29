//! One design surface for related declarations. Canvas and inspector share
//! one selection, and only a submitted proposal changes the document.
use super::*;
use clip_ui::{
    buttons::{selection_button, toggle},
    icons::Icon,
};
use drawing::Inspector;
use egui::{Key, Modifiers};

mod inspect;
mod navigation;
mod outline;
mod relation;
mod tools;

impl Schema {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        self.restore(s, view);
        ui.add_space(6.);
        let mut edit = self.toolbar(ui, s, p, view);
        ui.add_space(4.);
        let reserve = if !view.docked {
            38.
        } else if ui.available_width() < 660. {
            17.
        } else {
            0.
        };
        let h = (drawing::height(ui, view) - reserve).max(116.);
        let previous = self.board.selected;
        self.board.moving = self.layout.moving;
        self.board.editable_ends = match previous {
            Some(Pick::Link(i)) if self.mode == Mode::Inspect && self.choosing.is_none() => {
                let link = &self.document.links[i];
                link.targets
                    .each_ref()
                    .map(|slot| link.token.is_some() && slot.is_some())
            }
            _ => [false; 2],
        };
        self.highlight(p);
        let (gesture, double) = if view.matrix {
            (self.board.graph(ui, view, h, p), false)
        } else {
            let (gesture, response) = self.board.show_with_response(ui, view, h, p);
            if let Some(key) = drawing::focus_key(
                ui,
                &response,
                &[Key::Enter, Key::F2, Key::Insert, Key::Delete],
            ) {
                edit = self.keyboard(s, key, view);
            }
            (gesture, response.double_clicked())
        };
        if self.choosing.is_some() || self.mode == Mode::AddLink {
            self.board.selected = previous;
        }
        if let Some(event) = gesture {
            let shift = ui.input(|input| input.modifiers.shift);
            edit = self.gesture(s, event, double, shift, view);
        }
        self.help(ui, view);
        edit
    }

    pub(super) fn restore(&mut self, s: &str, view: &mut View) {
        let target = match view.focus.as_deref() {
            Some("+") => {
                view.focus = None;
                self.document
                    .links
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, e)| e.source.start)
                    .map(|(i, _)| Pick::Link(i))
            }
            Some(key) if key.starts_with(':') => {
                let pick = self.document.index(&key[1..]).map(Pick::from);
                view.focus = None;
                pick
            }
            Some(key) if key.starts_with('#') => {
                // A new property can precede a methods compartment, or
                // members defined separately after the class body.
                let pick = key[1..].split_once(':').and_then(|(name, class)| {
                    let i = self.document.index(class)?;
                    let j = self.document.groups[i]
                        .fields
                        .iter()
                        .rposition(|f| f.name == name)?;
                    Some(Pick::Port(row(i, j)))
                });
                view.focus = None;
                pick
            }
            _ => view.take_index(self.document.links.len()).map(Pick::Link),
        };
        if let Some(pick) = target.or_else(|| self.board.take_field_focus(view)) {
            self.select(s, Some(pick));
            self.board.reveal = view.manual;
        }
    }

    fn highlight(&mut self, p: &AppPalette) {
        let ends =
            if self.mode == Mode::AddLink || matches!(self.board.selected, Some(Pick::Link(_))) {
                self.draft.targets
            } else {
                [None; 2]
            };
        for (index, g) in self.document.groups.iter().enumerate() {
            let role = ends.iter().position(|p| p.is_some_and(|a| a.node == index));
            let color = role.map(|i| drawing::series(p, i));
            self.board
                .node_feedback(index, g.description.clone(), color);
        }
    }

    fn help(&self, ui: &mut Ui, view: &View) {
        if let Some(msg) = self.notice.as_ref().or(self.document.warning.as_ref()) {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
            return;
        }
        let message = if let Some(side) = self.choosing {
            if self.language.needs_field(side) {
                "Choose a row for this end of the connection · Escape cancels"
            } else {
                "Choose a card for this end of the connection · Escape cancels"
            }
        } else if view.matrix {
            "Arrow keys move between cells · Enter inspects a connection or starts a new one"
        } else if self.layout.moving {
            "Drag a card to move it in this view · Layout resets positions · Escape finishes"
        } else if self.board.editable_ends.contains(&true) {
            "Drag a ring to reconnect · Use the inspector for an exact endpoint · Esc cancels"
        } else if self.mode == Mode::AddLink {
            match self.draft.targets {
                [None, _] => "Click a source on the drawing or drag between cards · Escape cancels",
                [_, None] => "Click the destination on the drawing · Escape cancels",
                _ => "Adjust the ends in the inspector, then choose Add link · Escape cancels",
            }
        } else {
            self.language.help()
        };
        ui.small(message);
    }

    fn gesture(
        &mut self,
        s: &str,
        event: Gesture,
        double: bool,
        shift: bool,
        view: &mut View,
    ) -> Option<String> {
        self.notice = None;
        match event {
            Gesture::Select(pick) => {
                if self.choosing.is_some() || self.mode == Mode::AddLink {
                    if let Some(Pick::Port(p)) = pick {
                        self.pick_on_board(p);
                    }
                    return None;
                }
                self.select(s, pick);
                self.focus = double && pick.is_some();
            }
            Gesture::Join(a, b)
                if self.mode == Mode::Inspect
                    && a.node == b.node
                    && (self.language != Db || shift) =>
            {
                let delta = (b.row? as isize) - (a.row? as isize);
                let moved = self.move_row(s, view, a, delta);
                if moved.is_none() {
                    self.notice =
                        Some("These rows belong to separate or shared definitions.".into());
                }
                return moved;
            }
            Gesture::Join(a, b) => return self.draw_link(s, a, b, view),
            Gesture::Reconnect(i, side, target) => {
                return self.drop_endpoint(s, view, i, side, target);
            }
            Gesture::Move(i, delta, _) => self.arrange(i, delta, view),
        }
        None
    }

    fn drop_endpoint(
        &mut self,
        s: &str,
        view: &mut View,
        i: usize,
        side: usize,
        target: Port,
    ) -> Option<String> {
        if self.language.needs_field(side) && target.row.is_none() {
            self.notice = Some("Drop on a field inside the card.".into());
            return None;
        }
        // A drag must not submit an unfinished inspector form as a side effect.
        let pending = self.draft != self.original;
        let previous = self.draft.targets;
        self.pick_target(side, target);
        if previous == self.draft.targets {
            return None;
        }
        if pending {
            self.notice =
                Some("Endpoint updated. Choose Apply to include your other changes.".into());
            return None;
        }
        let Some(next) = self.submit(self.revise_link(s, i)) else {
            self.draft.targets = previous;
            return None;
        };
        view.focus = Some(i.to_string());
        Some(next)
    }

    fn pick_on_board(&mut self, port: Port) {
        let empty = self.draft.targets.iter().position(Option::is_none);
        let missing_row = self.draft.targets.iter().enumerate().position(|(side, p)| {
            self.language.needs_field(side)
                && p.is_some_and(|p| p.node == port.node && p.row.is_none())
        });
        if let Some(side) = self.choosing.or(missing_row).or(empty) {
            self.pick_target(side, port);
        } else {
            self.notice = Some("Choose which end to change in the inspector.".into());
        }
    }

    fn draw_link(&mut self, s: &str, a: Port, b: Port, view: &mut View) -> Option<String> {
        if self.language == Db && self.mode == Mode::Inspect && a.row.is_some() != b.row.is_some() {
            let (reference, target) = if a.row.is_some() { (a, b) } else { (b, a) };
            self.reference_field(reference, target.node);
            return None;
        }
        let incomplete = self.language.needs_field(0) && a.row.is_none()
            || self.language == Db && b.row.is_none();
        if view.matrix || incomplete || self.mode == Mode::AddLink {
            if self.mode != Mode::AddLink {
                self.begin(Mode::AddLink);
            }
            self.pick_target(0, a);
            self.pick_target(1, b);
            return None;
        }
        let draft = Draft {
            style: self.drag_style.clone(),
            ..Draft::default()
        };
        let next = self.submit(self.connect(s, a, b, &draft))?;
        if self.language == Network {
            view.field_focus = Some(b.node.into());
        } else {
            view.focus = Some("+".into());
        }
        Some(next)
    }

    pub fn properties(&mut self, ui: &mut Ui, mut panel: Inspector<'_>) -> Option<String> {
        ui.spacing_mut().item_spacing.y = 3.;
        if ui.available_width() < 300. {
            ui.spacing_mut().item_spacing.x = 4.;
        }
        let key = (self.mode, self.board.selected);
        ui.push_id(key, |ui| {
            if self.focus {
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            let edit = match self.mode {
                Mode::AddCard => self.create_card(ui, &mut panel),
                Mode::RemoveCard(i) => self.remove_card(ui, &mut panel, i),
                Mode::AddMember(i) => self.field_panel(ui, &mut panel, i, None),
                Mode::AddLink => self.relationship(ui, &mut panel, None),
                Mode::Find => self.outline(ui, &mut panel),
                Mode::Inspect => match self.board.selected {
                    Some(Pick::Port(p)) if p.row.is_some() => {
                        self.field_panel(ui, &mut panel, p.node, Some(p))
                    }
                    Some(Pick::Port(p)) => self.card_panel(ui, &mut panel, p.node),
                    Some(Pick::Link(i)) => self.relationship(ui, &mut panel, Some(i)),
                    None => self.outline(ui, &mut panel),
                },
            };
            // Do not scroll a read-only inspector back to the top forever.
            if self.mode == key.0 {
                self.focus = false;
            }
            edit
        })
        .inner
    }
}
