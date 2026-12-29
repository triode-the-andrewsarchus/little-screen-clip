use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Document {
    fn owns_escape(&self) -> bool {
        self.walk.is_some() || self.scope().board.connect.is_some()
    }

    fn cancel(&mut self) {
        self.note = None;
        self.walk = None;
        self.scopes[self.active].board.outgoing = None;
        self.scopes[self.active].board.cancel()
    }
    fn selected(&self) -> Option<Pick> {
        self.scope().board.selected
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        ui.add_space(6.);
        if self.walk.is_some() {
            self.walk_canvas(ui, p, view);
            return None;
        }
        let mut edit = self.toolbar(ui, p, s, view);
        ui.add_space(4.);
        let height = drawing::height(ui, view);
        if let Some(gesture) = self.scopes[self.active].board.graph(ui, view, height, p) {
            match gesture {
                Gesture::Select(pick) => self.focus(pick),
                Gesture::Join(a, b) => edit = self.connect(s, a.node, Some(b.node), view),
                Gesture::Reconnect(index, side, port) => {
                    let edge = &self.scope().transitions[index];
                    let mut ends = [edge.from, edge.to];
                    ends[side] = port.node;
                    edit = self.reconnect(s, view, index, ends);
                }
                Gesture::Move(..) => {}
            }
        }
        if let Some(warning) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, warning);
        } else if view.matrix {
            ui.small("Select a numbered cell again to cycle through its events.");
        } else if self.scope().board.connect.is_some() {
            ui.small("Select another state to connect · Esc cancels");
        } else if matches!(self.selected(), Some(Pick::Link(_))) {
            ui.small("Drag either ring to reconnect · Esc cancels");
        } else {
            ui.small("Drag between states to add a transition · Click an arrow to edit its event");
        }
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut drawing::Inspector<'_>) -> Option<String> {
        if self.walk.is_some() {
            self.walk_panel(ui, panel.palette);
            return None;
        }
        match self.selected() {
            Some(Pick::Port(port)) => self.state_panel(ui, panel, port.node),
            Some(Pick::Link(i)) => self.edge_panel(ui, panel, i),
            None => {
                let scope = self.scope();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("States");
                    ui.small(units(scope.transitions.len(), "transition"));
                });
                let mut pick = None;
                for (i, n) in scope.states.iter().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.selectable_label(false, short(&n.label, 24)).clicked() {
                            pick = Some(i)
                        }
                        ui.weak(match n.shape {
                            Shape::Diamond => "choice".into(),
                            Shape::Start => "initial".into(),
                            Shape::End => "final".into(),
                            _ if n.nested.is_some() => "composite".into(),
                            _ => units(scope.references(i).count(), "transition"),
                        });
                    });
                }
                if let Some(i) = pick {
                    self.focus(Some(Pick::Port(i.into())));
                    self.scopes[self.active].board.reveal = true;
                }
                None
            }
        }
    }
}

impl Document {
    fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, view: &mut View) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(parent) = self.scope().parent {
                if ui.add(Secondary.button("‹ Back", p).compact()).clicked() {
                    self.enter(parent, view)
                }
                ui.strong(short(&self.scope().name, 18));
            }
            field(ui, &mut self.name, "New state", 132.);
            let selected = self
                .scope()
                .selected()
                .filter(|&i| !self.scope().states[i].endpoint());
            let valid = plain(&self.name);
            if action(ui, p, "Add state", valid) {
                edit = Some(self.add(s, view, None, false));
            }
            if ui
                .add_enabled(
                    valid && selected.is_some() && event_ok(&self.event),
                    Secondary.button("Add next", p).compact(),
                )
                .on_hover_text("Create a state and a transition from the selection")
                .clicked()
            {
                edit = Some(self.add(s, view, selected, false));
            }
            if ui
                .add(Secondary.button("Choice", p).compact())
                .on_hover_text("Add a decision point")
                .clicked()
            {
                edit = Some(self.add(s, view, None, true));
            }
            ui.separator();
            let dir = if self.scope().horizontal {
                "Horizontal"
            } else {
                "Vertical"
            };
            if (!self.plant || self.active == 0)
                && ui
                    .add(Secondary.button(dir, p).compact())
                    .on_hover_text("Switch direction")
                    .clicked()
            {
                self.remember(view, "");
                edit = Some(self.flip(s));
                view.reset();
            }
            view.controls(ui, p);
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("New transition");
            field(ui, &mut self.event, "Event (optional)", 188.);
            if clip_ui::buttons::toggle(ui, &mut view.matrix, "Matrix").changed() {
                self.cancel();
                self.scopes[self.active].board.reveal = !view.matrix;
            }
            self.walk_buttons(ui, p, view);
            if !event_ok(&self.event) {
                ui.colored_label(ui.visuals().warn_fg_color, "Use plain text for the event.");
            }
        });
        edit
    }
    fn connect(
        &mut self,
        s: &str,
        from: usize,
        to: Option<usize>,
        view: &mut View,
    ) -> Option<String> {
        if !event_ok(&self.event) {
            return None;
        }
        let scope = self.scope();
        match scope.join(s, from, to, self.event.trim()) {
            Ok(edit) => {
                let index = if scope.states[from].id == FIRST {
                    scope
                        .references(from)
                        .next()
                        .map_or(scope.transitions.len(), |(i, _)| i)
                } else {
                    scope.transitions.len()
                };
                self.remember(view, &format!("#{index}"));
                Some(edit)
            }
            Err(e) => {
                self.note = Some(e);
                None
            }
        }
    }
    fn state_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let scope = &self.scopes[self.active];
        let n = &scope.states[i];
        let open = scope.state_header(ui, panel, i);
        if n.shape == Shape::Round
            && n.nested.is_none()
            && panel.rename(ui, &mut self.rename, &n.label)
        {
            self.remember(panel.view, &n.id);
            return Some(self.relabel(panel.source, n));
        }
        if let Some(line) = n.declaration.clone()
            && n.nested.is_none()
            && scope.references(i).next().is_none()
            && !panel.source[..line.start].contains(&n.id)
            && !panel.source[line.end..].contains(&n.id)
            && ui
                .add(Destructive.button("Remove state", panel.palette).compact())
                .clicked()
        {
            self.remember(panel.view, "");
            return Some(replace(panel.source, line, ""));
        }
        if let Some(group) = open {
            self.enter(group, panel.view);
            return None;
        }
        let edit = if n.id == LAST {
            None
        } else {
            self.state_actions(ui, panel, i)
        };
        self.neighbors(ui, i);
        edit
    }
    fn state_actions(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let p = panel.palette;
        let view = &mut *panel.view;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            self.scopes[self.active].board.connect_button(ui, i.into());
            if self.scope().states[i].endpoint() {
                return;
            }
            if ui
                .add(Secondary.button("Set initial", p).compact())
                .clicked()
            {
                match self.scope().initial(s, i) {
                    Ok(draft) => {
                        self.remember(view, &self.scope().states[i].id);
                        edit = Some(draft);
                    }
                    Err(e) => self.note = Some(e),
                }
            }
            if ui.add(Secondary.button("To finish", p).compact()).clicked() {
                edit = self.connect(s, i, None, view)
            }
            if ui.add(Secondary.button("Loop", p).compact()).clicked() {
                edit = self.connect(s, i, Some(i), view)
            }
        });
        edit
    }
    fn neighbors(&mut self, ui: &mut Ui, i: usize) {
        let scope = self.scope();
        let mut pick = None;
        ui.separator();
        ui.strong("Transitions");
        for (k, e) in scope.references(i) {
            let label = if e.event.is_empty() {
                "(no event)"
            } else {
                &e.event
            };
            let (dir, other) = if e.from == i {
                ("→", e.to)
            } else {
                ("←", e.from)
            };
            let name = short(&scope.states[other].label, 16);
            if ui
                .selectable_label(false, format!("{dir}  {name}    ·    {}", short(label, 24)))
                .clicked()
            {
                pick = Some(k)
            }
        }
        if let Some(k) = pick {
            self.focus(Some(Pick::Link(k)));
            self.scopes[self.active].board.reveal = true;
        }
    }
    fn edge_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let scope = &self.scopes[self.active];
        let edge = &scope.transitions[i];
        let mut ends = [edge.from, edge.to];
        ui.horizontal_wrapped(|ui| {
            ui.strong("Transition");
            panel.line(ui, edge.line.clone());
        });
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.rename, "Event", 148.);
            if action(
                ui,
                p,
                "Apply",
                event_ok(&self.rename) && self.rename.trim() != edge.event,
            ) {
                edit = Some(edge.label(s, self.rename.trim()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            scope.endpoint_menu(ui, i, 0, &mut ends[0]);
            ui.label("→");
            scope.endpoint_menu(ui, i, 1, &mut ends[1]);
        });
        let can_reverse = edge.from != edge.to
            && !scope.states[edge.from].endpoint()
            && !scope.states[edge.to].endpoint();
        let remove = ui
            .horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(can_reverse, Secondary.button("Reverse", p).compact())
                    .clicked()
                {
                    ends.swap(0, 1);
                }
                ui.add(Destructive.button("Remove transition", p).compact())
                    .clicked()
            })
            .inner;
        if remove {
            self.remember(panel.view, "");
            return Some(scope.remove(s, i));
        }
        if ends != [edge.from, edge.to] {
            return self.reconnect(s, panel.view, i, ends);
        }
        if edit.is_some() {
            self.remember(panel.view, &format!("#{i}"));
            return edit;
        }
        ui.separator();
        self.insert_panel(ui, p, s, panel.view, i)
    }

    fn insert_panel(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        view: &mut View,
        i: usize,
    ) -> Option<String> {
        ui.strong("Insert on this transition");
        let mut choice = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.name, "New state", 120.);
            if action(
                ui,
                p,
                "Insert state",
                plain(&self.name) && event_ok(&self.event),
            ) {
                choice = Some(false);
            }
            if ui
                .add_enabled(
                    event_ok(&self.event),
                    Secondary.button("Choice", p).compact(),
                )
                .on_hover_text("Insert a decision after the event")
                .clicked()
            {
                choice = Some(true);
            }
        });
        ui.small(if self.event.trim().is_empty() {
            "The original event stays on the first arrow."
        } else {
            "The original event stays on the first arrow. The toolbar event goes on the second."
        });
        self.split_edge(s, view, i, choice?)
    }
}

impl Scope {
    fn endpoint_menu(&self, ui: &mut Ui, edge: usize, side: usize, current: &mut usize) {
        let name = &self.states[*current].label;
        egui::ComboBox::from_id_salt(("transition", edge, side))
            .width(125.)
            .selected_text(short(name, 14))
            .show_ui(ui, |ui| {
                for (index, state) in self.states.iter().enumerate() {
                    if state.id == [LAST, FIRST][side] {
                        continue;
                    }
                    ui.selectable_value(current, index, short(&state.label, 25))
                        .on_hover_text(state.token());
                }
            })
            .response
            .on_hover_text(if side == 0 {
                "Source state"
            } else {
                "Destination state"
            });
    }
}

impl Scope {
    fn state_header(
        &self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        i: usize,
    ) -> Option<usize> {
        let n = &self.states[i];
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(if n.endpoint() { &n.label } else { "State" });
            if !n.endpoint() {
                ui.monospace(short(&n.id, 20));
            }
            if let Some(r) = n
                .declaration
                .clone()
                .or_else(|| self.references(i).next().map(|(_, e)| e.line.clone()))
            {
                panel.line(ui, r);
            }
            if n.nested.is_some()
                && ui
                    .add(Secondary.button("Open group", panel.palette).compact())
                    .clicked()
            {
                open = n.nested;
            }
        });
        open
    }
}
