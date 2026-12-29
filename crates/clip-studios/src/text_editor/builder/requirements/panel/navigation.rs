//! Use the graph's own focus. Text fields, popovers and sibling editors must
//! retain their normal arrow, Enter, Delete and clipboard shortcuts.
use super::*;
use egui::{Key, Modifiers};

impl Requirements {
    pub(in super::super) fn port(&self) -> Option<Port> {
        match self.selected()? {
            Pick::Port(port) => Some(port),
            _ => None,
        }
    }

    // Start on a useful missing link. An explicit card selection still pins
    // the source, even when there is a gap elsewhere in the diagram.
    pub(in super::super) fn new_link(&mut self) {
        let count = self.plan.nodes.len();
        let n = self.plan.requirements;
        if self.port().is_none() && n < count {
            for verb in ["verifies", "satisfies"] {
                if let Some(to) = (0..n).find(|&i| self.plan.coverage(i, verb).next().is_none()) {
                    self.evidence(to, verb);
                    return;
                }
            }
        }
        let from = self
            .port()
            .map_or(n.min(count.saturating_sub(1)), |p| p.node);
        let to = (0..count)
            .filter(|&i| i != from)
            .min_by_key(|&i| self.plan.duplicate(None, self.plan.suggest(from, i)));
        if let Some(to) = to {
            self.join(from, to);
        }
    }

    fn join(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let mut draft = self.plan.suggest(from, to);
        if self.plan.duplicate(None, draft) {
            draft.verb = VERBS
                .iter()
                .rev()
                .map(|&(verb, _)| verb)
                .find(|&verb| !self.plan.duplicate(None, Relation { verb, ..draft }))
                .unwrap_or(draft.verb);
        }
        self.open(Form::Link { old: None, draft });
    }

    fn decorate(&mut self, p: &AppPalette) {
        let c = WorkbenchColors::from_palette(p);
        for (i, node) in self.plan.nodes.iter().enumerate() {
            let r = &node.record;
            let category = r.kind.strip_suffix(" Requirement").unwrap_or(r.kind);
            let (caption, color) = if r.element() {
                (
                    format!("Element   ·   {}", units(node.connected().count(), "link")),
                    c.accent,
                )
            } else if self.plan.coverage(i, "verifies").next().is_some() {
                (format!("{category} · Verification linked"), c.success)
            } else {
                (format!("{category} · No verification"), c.warning)
            };
            self.board.node_feedback(i, caption, Some(color));
        }
    }

    pub(in super::super) fn map(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        view: &mut View,
        height: f32,
    ) {
        if !view.matrix {
            self.decorate(p);
            let id = ui.next_auto_id();
            if ui.is_enabled() && self.form.is_none() && ui.memory(|m| m.has_focus(id)) {
                drawing::lock_arrows(ui, id);
                self.keys(ui);
            }
        }
        let gesture = self.board.graph(ui, view, height, p);
        // A focused matrix can also see the Enter used to submit an open
        // relationship. Do not replace the draft with a fresh default.
        if self.form.is_none() {
            match gesture {
                Some(Gesture::Join(a, b)) => self.join(a.node, b.node),
                Some(Gesture::Select(Some(pick))) if view.matrix => self.select(pick),
                Some(Gesture::Select(Some(pick)))
                    if ui.input(|i| {
                        i.pointer
                            .button_double_clicked(egui::PointerButton::Primary)
                    }) =>
                {
                    self.edit(pick)
                }
                _ => {}
            }
        }
        if view.matrix {
            ui.small("All relationships   ·   Arrows to navigate   ·   Enter to inspect or link   ·   Repeat to cycle");
            return;
        }
        let hint = if self.board.connect.is_some() {
            "Choose the target card   ·   Up / down to choose, Enter to link   ·   Esc to cancel"
        } else if self.selected().is_some() {
            "Enter to edit   ·   Up / down to browse   ·   Left / right to trace   ·   C to connect"
        } else {
            "Drag between cards to link   ·   Double-click to edit   ·   Scroll to zoom"
        };
        ui.small(hint);
    }

    fn keys(&mut self, ui: &Ui) {
        let key = |k| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Insert)) {
            self.add_card(true, None);
        } else if key(Key::Insert) {
            self.add_card(false, None);
        } else if key(Key::ArrowDown) {
            self.step(true);
        } else if key(Key::ArrowUp) {
            self.step(false);
        } else if let Some(pick) = self.selected() {
            if key(Key::Enter) || key(Key::F2) {
                self.activate(pick);
            } else if key(Key::Delete) {
                self.open(Form::Remove(pick));
            } else if key(Key::C) {
                self.board.connect = self.port();
            } else if key(Key::ArrowLeft) {
                self.trace(pick, false);
            } else if key(Key::ArrowRight) {
                self.trace(pick, true);
            }
        }
    }

    fn activate(&mut self, pick: Pick) {
        if let (Some(from), Pick::Port(to)) = (self.board.connect, pick) {
            self.join(from.node, to.node)
        } else {
            self.edit(pick);
        }
    }

    pub(in super::super) fn step(&mut self, next: bool) {
        let (n, pick) = match self.selected() {
            Some(Pick::Link(k)) => (self.plan.links.len(), Some(k)),
            _ => (self.plan.nodes.len(), self.port().map(|p| p.node)),
        };
        if n == 0 {
            return;
        }
        let i = if next {
            (pick.map_or(0, |k| k + 1)) % n
        } else {
            (pick.unwrap_or(0) + n - 1) % n
        };
        self.select(if matches!(self.selected(), Some(Pick::Link(_))) {
            Pick::Link(i)
        } else {
            i.into()
        });
    }

    pub(in super::super) fn trace(&mut self, pick: Pick, right: bool) {
        match pick {
            Pick::Link(k) => {
                let r = self.plan.links[k].relation;
                self.select(if right { r.to } else { r.from }.into());
            }
            Pick::Port(port) => {
                let node = &self.plan.nodes[port.node];
                let links = if right {
                    &node.outgoing
                } else {
                    &node.incoming
                };
                if let Some(&k) = links.first() {
                    self.select(Pick::Link(k));
                }
            }
        }
    }
}

impl Plan {
    pub(in super::super) fn suggest(&self, from: usize, to: usize) -> Relation {
        let record = &self.nodes[from].record;
        let verb = if to >= self.requirements {
            "traces"
        } else if !record.element() {
            "refines"
        } else if ["test", "analysis", "inspection", "simulation", "audit"]
            .iter()
            .any(|kind| record.values[0].to_lowercase().contains(kind))
        {
            "verifies"
        } else {
            "satisfies"
        };
        Relation { from, to, verb }
    }
}
