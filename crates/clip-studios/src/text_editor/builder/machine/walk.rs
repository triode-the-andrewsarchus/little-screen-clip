//! Explore one scope without executing expressions or touching the draft.
//! Store edge indices so two events with the same destination stay distinct.
use super::*;
use clip_ui::buttons::ButtonRole::Secondary;
use egui::Key;

pub(super) struct Walk {
    origin: usize,
    path: Vec<usize>,
}

impl Walk {
    fn current(&self, scope: &Scope) -> usize {
        self.path
            .last()
            .map_or(self.origin, |&i| scope.transitions[i].to)
    }

    fn follow(&mut self, scope: &Scope, pick: Option<Pick>) -> Result<(), &'static str> {
        let current = self.current(scope);
        let mut choices = scope.transitions.iter().enumerate().filter(|(i, e)| {
            e.from == current
                && match pick {
                    Some(Pick::Link(edge)) => *i == edge,
                    Some(Pick::Port(p)) => p.node == e.to,
                    None => true,
                }
        });
        let Some((edge, _)) = choices.next() else {
            return Err("Choose a highlighted arrow leaving the current state.");
        };
        if choices.next().is_some() {
            return Err(
                "More than one event matches. Choose an arrow or an event in the inspector.",
            );
        }
        if self.path.len() >= 512 {
            return Err("This walk has 512 steps. Step back or restart to continue.");
        }
        self.path.push(edge);
        Ok(())
    }
}

impl Scope {
    pub(super) fn unreachable_states(&self) -> Vec<usize> {
        let Some(start) = self.states.iter().position(|s| s.id == FIRST) else {
            return Vec::new();
        };
        let mut seen = vec![false; self.states.len()];
        let mut todo = vec![start];
        while let Some(index) = todo.pop() {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            todo.extend(
                self.transitions
                    .iter()
                    .filter(|e| e.from == index)
                    .map(|e| e.to),
            );
        }
        seen.iter()
            .enumerate()
            .filter_map(|(i, found)| (!found).then_some(i))
            .collect()
    }

    fn walk_origin(&self) -> Option<usize> {
        self.selected()
            .or_else(|| self.states.iter().position(|s| s.id == FIRST))
            .or_else(|| self.states.iter().position(|s| !s.endpoint()))
    }
}

enum Step {
    Follow(Option<Pick>),
    Back,
    Restart,
    Exit,
}

impl Document {
    pub(super) fn walk_buttons(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        let origin = self.scope().walk_origin();
        if ui
            .add_enabled(origin.is_some(), Secondary.button("Walk", p).compact())
            .on_hover_text("Try a path from the selection or start dot without changing the file")
            .clicked()
            && let Some(origin) = origin
        {
            self.cancel();
            view.matrix = false;
            self.walk = Some(Walk {
                origin,
                path: Vec::new(),
            });
            self.focus(Some(Pick::from(origin)));
            self.scopes[self.active].board.outgoing = Some(origin);
            self.scopes[self.active].board.reveal = true;
        }
        let scope = self.scope();
        if !scope.unreachable.is_empty() {
            let selected = ui
                .menu_button(format!("{} unreachable", scope.unreachable.len()), |ui| {
                    ui.weak("No path from the initial dot");
                    egui::ScrollArea::vertical()
                        .max_height(220.)
                        .show(ui, |ui| {
                            for &i in &scope.unreachable {
                                let state = &scope.states[i];
                                if ui
                                    .selectable_label(
                                        scope.board.selected == Some(Pick::from(i)),
                                        short(&state.label, 24),
                                    )
                                    .on_hover_text(&state.label)
                                    .clicked()
                                {
                                    ui.close();
                                    return Some(i);
                                }
                            }
                            None
                        })
                        .inner
                })
                .inner
                .flatten();
            if let Some(i) = selected {
                self.focus(Some(Pick::from(i)));
                self.scopes[self.active].board.reveal = true;
            }
        }
    }

    fn step(&mut self, step: Step) {
        let Some(walk) = &mut self.walk else { return };
        let scope = &self.scopes[self.active];
        self.note = None;
        match step {
            Step::Follow(pick) => {
                if let Err(reason) = walk.follow(scope, pick) {
                    self.note = Some(reason.into());
                }
            }
            Step::Back => {
                walk.path.pop();
            }
            Step::Restart => walk.path.clear(),
            Step::Exit => {
                self.cancel();
                return;
            }
        }
        let current = walk.current(scope);
        let scope = &mut self.scopes[self.active];
        scope.board.selected = Some(Pick::from(current));
        scope.board.outgoing = Some(current);
        scope.board.reveal = true;
        self.rename.clone_from(&scope.states[current].label);
    }

    pub(super) fn walk_canvas(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        let Some(walk) = &self.walk else { return };
        let count = walk.path.len();
        let mut step = ui
            .horizontal_wrapped(|ui| {
                ui.strong("Walk");
                let mut step = None;
                if ui
                    .add_enabled(count > 0, Secondary.button("Step back", p).compact())
                    .clicked()
                {
                    step = Some(Step::Back);
                }
                if ui.add(Secondary.button("Restart", p).compact()).clicked() {
                    step = Some(Step::Restart);
                }
                if action(ui, p, "Exit walk", true) {
                    step = Some(Step::Exit);
                }
                view.controls(ui, p);
                step
            })
            .inner;
        let scope = self.scope();
        let current = walk.current(scope);
        ui.horizontal_wrapped(|ui| {
            ui.label(units(count, "step"));
            ui.separator();
            ui.strong(short(&scope.states[current].label, 30));
            ui.weak("No changes to the file");
        });
        ui.add_space(4.);
        let height = drawing::height(ui, view);
        let board = &mut self.scopes[self.active].board;
        let (gesture, response) = board.show_with_response(ui, view, height, p);
        board.selected = Some(Pick::from(current));
        if let Some(Gesture::Select(Some(pick))) = gesture {
            step = Some(Step::Follow(Some(pick)));
        }
        match drawing::focus_key(ui, &response, &[Key::Enter, Key::Backspace]) {
            Some(Key::ArrowRight | Key::Enter) => step = Some(Step::Follow(None)),
            Some(Key::ArrowLeft | Key::Backspace) => step = Some(Step::Back),
            _ => {}
        }
        if let Some(step) = step {
            self.step(step);
        }
        if let Some(message) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, message);
        } else {
            ui.small("Follow an arrow or choose an event · Left steps back · Esc exits");
        }
    }

    pub(super) fn walk_panel(&mut self, ui: &mut Ui, p: &AppPalette) {
        let Some(walk) = &self.walk else { return };
        let scope = self.scope();
        let current = walk.current(scope);
        let mut choices = scope
            .transitions
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from == current)
            .peekable();
        if choices.peek().is_none() {
            if scope.states[current].id == LAST {
                ui.strong("Finished");
            } else {
                ui.strong("No outgoing transitions");
            }
        } else {
            ui.strong("Next event");
        }
        let mut step = None;
        for (i, e) in choices {
            let label = if e.event.is_empty() {
                "Continue"
            } else {
                &e.event
            };
            let dest = &scope.states[e.to].label;
            let caption = format!("{}  →  {}", short(label, 20), short(dest, 18));
            if ui
                .add(Secondary.button(caption, p).compact())
                .on_hover_text(format!("{label} → {dest}"))
                .clicked()
            {
                step = Some(Step::Follow(Some(Pick::Link(i))));
            }
        }
        ui.separator();
        ui.strong("Path");
        for &i in walk.path.iter().rev().take(16) {
            let e = &scope.transitions[i];
            ui.horizontal_wrapped(|ui| {
                ui.weak(short(&scope.states[e.from].label, 14));
                ui.small(format!("→ {}", short(&scope.states[e.to].label, 14)));
                ui.weak(short(&e.event, 20));
            });
        }
        if walk.path.is_empty() {
            ui.weak("Choose the first step.");
        }
        if let Some(step) = step {
            self.step(step);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walking_the_branches_is_reversible_and_never_crosses_an_unselected_event() {
        let s = "stateDiagram-v2\n [*] --> A\n A --> B : Read\n A --> B : Write\n B --> [*]\n C --> C\n";
        let doc = Document::read(Format::Mermaid, s).unwrap();
        let scope = doc.scope();
        let mut walk = Walk {
            origin: scope.walk_origin().unwrap(),
            path: vec![],
        };
        assert_eq!(scope.unreachable, vec![4]);
        assert!(walk.follow(scope, Some(Pick::from(4))).is_err());
        walk.follow(scope, None).unwrap();
        assert!(walk.follow(scope, Some(Pick::from(2))).is_err());
        assert!(walk.follow(scope, None).is_err());
        walk.follow(scope, Some(Pick::Link(2))).unwrap();
        walk.follow(scope, None).unwrap();
        assert_eq!(scope.states[walk.current(scope)].id, LAST);
        assert!(walk.follow(scope, None).is_err());
        assert_eq!(walk.path, vec![0, 2, 3]);
        walk.path.pop();
        assert_eq!(scope.states[walk.current(scope)].id, "B");
    }

    #[test]
    fn stepping_back_and_leaving_a_walk_restores_graph_editing() {
        let mut doc =
            Document::read(Format::Plantuml, "@startuml\n[*] --> A\nA --> B\n@enduml\n").unwrap();
        doc.walk = Some(Walk {
            origin: 0,
            path: vec![],
        });
        doc.step(Step::Follow(None));
        doc.step(Step::Follow(None));
        assert_eq!(doc.scope().board.outgoing, Some(2));
        doc.step(Step::Back);
        assert_eq!(doc.scope().selected(), Some(1));
        doc.step(Step::Restart);
        assert_eq!(doc.scope().selected(), Some(0));
        assert!(doc.owns_escape());
        doc.step(Step::Exit);
        assert!(!doc.owns_escape());
        assert!(doc.scope().board.outgoing.is_none());
    }
}
