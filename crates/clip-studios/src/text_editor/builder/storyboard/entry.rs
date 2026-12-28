//! In-place edits and the toolbar submit the same indexed source change.
//! A popup owns a private draft so Escape leaves the inspector untouched.
use super::*;
use ButtonRole::Secondary;

#[derive(Clone, Copy)]
pub(super) enum Entry {
    Section,
    Item(usize),
    Event(usize),
    Rename(Pick),
}

pub(super) struct Form {
    entry: Entry,
    anchor: Rect,
    name: String,
    score: u8,
    focus: bool,
}

impl Entry {
    pub(super) fn controls(self, kind: Kind) -> (&'static str, &'static str) {
        match (self, kind) {
            (Self::Item(_), Kind::Kanban) => ("Card title", "Add card"),
            (Self::Item(_), Kind::Journey) => ("New step", "Add step"),
            (Self::Item(_), Kind::Timeline) => ("Period name", "Add period"),
            (Self::Section, Kind::Kanban) => ("Column name", "Add column"),
            (Self::Section, _) => ("New section", "Add section"),
            (Self::Event(_), _) => ("Event name", "Add event"),
            (Self::Rename(_), _) => ("Display name", "Rename"),
        }
    }

    fn heading(self, board: &Board) -> String {
        let title = self.controls(board.kind).1;
        match self {
            Self::Section => title.into(),
            Self::Item(i) => format!("{title} · {}", short(board.heading(i), 28)),
            Self::Event(i) => format!("{title} · {}", short(&board.items[i].head.label.text, 28)),
            Self::Rename(pick) => format!("Rename {}", board.kind.noun(pick).to_lowercase()),
        }
    }

    pub(super) fn allowed(self, board: &Board) -> bool {
        match self {
            Self::Section => board.groups.len() < 64,
            Self::Item(_) => !board.empty() && board.items.len() < LIMIT,
            Self::Event(i) => board.items[i].events().len() < 64,
            Self::Rename(pick) => board.label(pick).is_some(),
        }
    }

    pub(super) fn problem(self, kind: Kind, name: &str) -> Option<&'static str> {
        let directive = matches!(
            self,
            Self::Item(_) | Self::Rename(Pick::Port(Port { row: None, .. }))
        );
        if directive && kind.reserved(name) {
            return Some("That name starts with a Mermaid directive. Choose another first word.");
        }
        if name.contains('#') && (kind == Kind::Journey || kind == Kind::Timeline && directive) {
            return Some("A # starts a Mermaid comment here. Choose another character.");
        }
        if !name
            .chars()
            .all(|c| c.is_alphanumeric() || " _.-?!/,+&'()#".contains(c))
        {
            return Some("Use Source for special characters or Mermaid syntax.");
        }
        None
    }

    fn valid(self, board: &Board, name: &str) -> bool {
        if !self.allowed(board)
            || name.trim().is_empty()
            || self.problem(board.kind, name).is_some()
        {
            return false;
        }
        !matches!(self, Self::Rename(pick) if board.label(pick).is_some_and(|l| l.text == name.trim()))
    }

    pub(super) fn submit(
        self,
        board: &Board,
        s: &str,
        view: &mut View,
        name: &str,
        score: u8,
    ) -> Option<String> {
        if !self.valid(board, name) {
            return None;
        }
        match self {
            Self::Section => Some(board.new_group(s, view, name)),
            Self::Item(i) => Some(board.new_item(s, i, view, name, score)),
            Self::Event(i) => Some(board.add_event(s, view, i, name)),
            Self::Rename(pick) => {
                Board::remember(view, pick);
                board.rename(s, pick, name)
            }
        }
    }
}

impl Board {
    pub(super) fn begin(&mut self, entry: Entry, anchor: Rect) {
        if !entry.allowed(self) {
            return;
        }
        let name = match entry {
            Entry::Rename(pick) => self.label(pick).unwrap().text.clone(),
            Entry::Item(i) => {
                self.select(Pick::Link(i));
                String::new()
            }
            Entry::Event(i) => {
                self.select(Pick::from(i));
                String::new()
            }
            Entry::Section => String::new(),
        };
        self.form = Some(Form {
            entry,
            anchor,
            name,
            score: self.draft.score,
            focus: true,
        });
    }

    pub(super) fn popup(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let mut form = self.form.take()?;
        let mut open = true;
        let edit = drawing::edit_popup(ui, form.anchor, &mut open)
            .show(|ui| {
                ui.set_width(255.);
                ui.spacing_mut().item_spacing.y = 7.;
                let entry = form.entry;
                ui.strong(entry.heading(self));
                let (hint, label) = entry.controls(self.kind);
                let enter = text_field(
                    ui,
                    &mut form.name,
                    hint,
                    &mut form.focus,
                    ui.available_width(),
                    180,
                );
                if self.kind == Kind::Journey && matches!(entry, Entry::Item(_)) {
                    ui.horizontal(|ui| {
                        ui.label("Score");
                        for n in 0..=5 {
                            ui.selectable_value(&mut form.score, n, n.to_string());
                        }
                    });
                }
                if let Some(issue) = entry.problem(self.kind, &form.name) {
                    ui.colored_label(ui.visuals().warn_fg_color, issue);
                }
                ui.horizontal(|ui| {
                    let valid = entry.valid(self, &form.name);
                    let ok = action(ui, p, label, valid);
                    if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                        ui.close();
                        return None;
                    }
                    if ok || enter {
                        return entry.submit(self, s, view, &form.name, form.score);
                    }
                    None
                })
                .inner
            })
            .and_then(|r| r.inner);
        if open && edit.is_none() {
            self.form = Some(form);
        }
        edit
    }

    pub(super) fn toolbar_entry(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        entry: Entry,
        width: f32,
    ) -> bool {
        let (hint, label) = entry.controls(self.kind);
        let changed = !matches!(entry, Entry::Rename(pick) if self.label(pick).is_some_and(|l| l.text == self.draft.title.trim()));
        let draft = match entry {
            Entry::Section => &mut self.draft.new_section,
            Entry::Item(_) => &mut self.draft.new_item,
            Entry::Event(_) => &mut self.draft.extra,
            Entry::Rename(_) => &mut self.draft.title,
        };
        let enter = text_field(ui, draft, hint, &mut false, width, 180);
        if self.kind == Kind::Journey && matches!(entry, Entry::Item(_)) {
            ui.add(
                egui::DragValue::new(&mut self.draft.score)
                    .range(0..=5)
                    .prefix("Score "),
            );
        }
        let ready = !draft.trim().is_empty() && entry.problem(self.kind, draft).is_none();
        let valid = changed && ready && entry.allowed(self);
        action(ui, p, label, valid) || valid && enter
    }
}
