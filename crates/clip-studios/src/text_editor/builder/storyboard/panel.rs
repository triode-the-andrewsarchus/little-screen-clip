use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Board {
    fn owns_escape(&self) -> bool {
        self.form.is_some()
    }
    fn cancel(&mut self) {
        self.form = None;
        self.drag = None;
    }
    fn selected(&self) -> Option<Pick> {
        Some(self.selected)
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        ui.add_space(6.);
        if self.empty() {
            return self.starter(ui, s, p, view);
        }
        let edit = self.header(ui, s, p, view);
        ui.add_space(4.);
        let change = self.canvas(ui, s, p, view).or(edit);
        let change = self.popup(ui, s, p, view).or(change);
        if let Some(note) = self.warning() {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else {
            ui.small(match self.kind {
                Kind::Kanban => "Drag cards or columns to reorder · Double-click to rename",
                Kind::Journey => {
                    "Drag steps or sections · Click a score or drag a face · Double-click to rename"
                }
                Kind::Timeline => "Drag periods or events to move them · Double-click to rename",
            });
        }
        change
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let picked = self.selected;
        if let Some(label) = self.label(picked) {
            ui.horizontal_wrapped(|ui| {
                ui.strong(self.kind.noun(picked));
                panel.line(ui, label.span.clone());
            });
            let rename = Entry::Rename(picked);
            if ui
                .horizontal_wrapped(|ui| self.toolbar_entry(ui, panel.palette, rename, 168.))
                .inner
            {
                return rename.submit(
                    self,
                    panel.source,
                    panel.view,
                    &self.draft.title,
                    self.draft.score,
                );
            }
        }
        if self.empty() {
            ui.weak(match self.kind {
                Kind::Kanban => "Select a card to assign it or set its priority.",
                Kind::Journey => "Select a step to edit its score and participants.",
                Kind::Timeline => "Select a period to manage its events.",
            });
            return None;
        }
        match picked {
            Pick::Link(i) => self.section_options(ui, panel, i),
            Pick::Port(Port { node, row: Some(j) }) => self.event_options(ui, panel, node, j),
            Pick::Port(Port { node, row: None }) => {
                let detail = match &self.items[node].body {
                    Details::Card(meta) => self.draft.card(ui, panel, meta),
                    Details::Step(step) => self.draft.people(
                        ui,
                        panel,
                        step,
                        self.shown_score(node, step),
                        &self.actors,
                    ),
                    Details::Period(_) => {
                        self.period(ui, node);
                        None
                    }
                };
                if detail.is_some() {
                    Self::remember(panel.view, self.selected);
                }
                ui.separator();
                self.item_options(ui, panel, node).or(detail)
            }
        }
    }
}

impl Kind {
    pub(super) fn reserved(self, name: &str) -> bool {
        self != Kind::Kanban
            && name.split_whitespace().next().is_some_and(|word| {
                ["section", "title", "accTitle", "accDescr"]
                    .iter()
                    .any(|cmd| word.eq_ignore_ascii_case(cmd))
            })
    }

    pub(super) fn noun(self, pick: Pick) -> &'static str {
        match pick {
            Pick::Link(_) => {
                if self == Kind::Kanban {
                    "Column"
                } else {
                    "Section"
                }
            }
            Pick::Port(Port { row: Some(_), .. }) => "Event",
            _ => match self {
                Kind::Kanban => "Card",
                Kind::Timeline => "Period",
                Kind::Journey => "Step",
            },
        }
    }
}

impl Board {
    fn warning(&self) -> Option<&str> {
        self.note
            .as_deref()
            .or_else(|| Entry::Item(self.current()).problem(self.kind, &self.draft.new_item))
            .or_else(|| Entry::Section.problem(self.kind, &self.draft.new_section))
            .or_else(|| {
                let label = self.label(self.selected)?;
                if label.text != self.draft.title {
                    return Entry::Rename(self.selected).problem(self.kind, &self.draft.title);
                }
                if let (Kind::Timeline, Pick::Port(port)) = (self.kind, self.selected) {
                    return Entry::Event(port.node).problem(self.kind, &self.draft.extra);
                }
                None
            })
    }

    fn starter(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        ui.add_space(16.);
        ui.heading(match self.kind {
            Kind::Kanban => "Name your first column",
            Kind::Journey | Kind::Timeline => "Name your first section",
        });
        ui.add_space(6.);
        let submit = ui
            .horizontal_wrapped(|ui| self.toolbar_entry(ui, p, Entry::Section, 168.))
            .inner;
        if let Some(note) = self.warning() {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        submit.then(|| self.new_group(s, view, &self.draft.new_section))
    }

    fn header(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        let group = self.current();
        let item = Entry::Item(group);
        // Keep room for all six journey ratings when a short window switches
        // from the split inspector to a wider, full-width canvas.
        let compact = ui.available_width() < 660.
            || self.kind == Kind::Journey && drawing::canvas_height(ui, view) < 376.;
        ui.horizontal_wrapped(|ui| {
            if let Some(title) = &mut self.title {
                edit = title.show(ui, s, p, 21);
            }
            if compact {
                self.compact_entry(ui, p, item);
                self.compact_entry(ui, p, Entry::Section);
                if let (Kind::Timeline, Pick::Port(port)) = (self.kind, self.selected) {
                    self.compact_entry(ui, p, Entry::Event(port.node));
                }
                return;
            }
            if self.toolbar_entry(ui, p, item, 150.) {
                edit = Some(self.new_item(s, group, view, &self.draft.new_item, self.draft.score));
            }
            ui.weak(format!("→ {}", short(self.heading(group), 19)));
            if self.kind == Kind::Kanban && self.toolbar_entry(ui, p, Entry::Section, 136.) {
                edit = Some(self.new_group(s, view, &self.draft.new_section));
            }
        });
        if !compact && self.kind != Kind::Kanban {
            ui.horizontal_wrapped(|ui| {
                if self.toolbar_entry(ui, p, Entry::Section, 136.) {
                    edit = Some(self.new_group(s, view, &self.draft.new_section));
                }
                if let (Kind::Timeline, Pick::Port(port)) = (self.kind, self.selected)
                    && self.toolbar_entry(ui, p, Entry::Event(port.node), 148.)
                {
                    edit = Some(self.add_event(s, view, port.node, &self.draft.extra));
                }
                for (i, name) in self.actors.iter().take(4).enumerate() {
                    ui.colored_label(drawing::series(p, i), "●");
                    ui.small(short(name, 12));
                }
            });
        }
        edit
    }

    fn compact_entry(&mut self, ui: &mut Ui, p: &AppPalette, entry: Entry) {
        let label = match (self.kind, entry) {
            (Kind::Timeline, Entry::Section) => "+ Section",
            (Kind::Timeline, Entry::Item(_)) => "+ Period",
            (Kind::Timeline, Entry::Event(_)) => "+ Event",
            _ => entry.controls(self.kind).1,
        };
        let button = ui.add_enabled(entry.allowed(self), Secondary.button(label, p).compact());
        if button.clicked() {
            self.begin(entry, button.rect);
        }
    }

    fn section_options(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let named = self.groups[i].heading.is_some();
        let mut edit = None;
        let count = self.groups[i].items.len();
        ui.horizontal_wrapped(|ui| {
            ui.label(units(
                count,
                match self.kind {
                    Kind::Kanban => "card",
                    Kind::Journey => "step",
                    Kind::Timeline => "period",
                },
            ));
            if !named {
                return;
            }
            let p = panel.palette;
            for (text, to) in [
                ("Earlier", i.checked_sub(1)),
                ("Later", (i + 1 < self.groups.len()).then_some(i + 1)),
            ] {
                if let Some(to) = to
                    && self.groups[to].heading.is_some()
                    && ui.add(Secondary.button(text, p).compact()).clicked()
                {
                    edit = self.move_group(panel.source, panel.view, i, to);
                }
            }
            if count == 0
                && self.groups.len() > 1
                && ui.add(Destructive.button("Remove", p).compact()).clicked()
            {
                let span = self.groups[i].heading.as_ref().unwrap().line.clone();
                Self::remember(panel.view, Pick::Link(i.saturating_sub(1)));
                edit = Some(replace(panel.source, span, ""));
            }
        });
        for j in self.groups[i].items.clone() {
            if ui
                .selectable_label(false, short(&self.items[j].head.label.text, 33))
                .clicked()
            {
                self.select(Pick::from(j));
                self.reveal = true;
            }
        }
        edit
    }

    fn item_options(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let group = self.group(i);
        let (s, p) = (panel.source, panel.palette);
        let mut dest = group;
        ui.horizontal_wrapped(|ui| {
            ui.label("Move to");
            egui::ComboBox::from_id_salt("story_section")
                .selected_text(short(self.heading(group), 20))
                .show_ui(ui, |ui| {
                    for j in 0..self.groups.len() {
                        ui.selectable_value(&mut dest, j, short(self.heading(j), 25));
                    }
                });
        });
        if dest != group {
            return self.move_item(s, panel.view, i, dest, self.groups[dest].items.end);
        }
        let items = self.groups[group].items.clone();
        ui.horizontal_wrapped(|ui| {
            if i > items.start && ui.add(Secondary.button("Earlier", p).compact()).clicked() {
                return self.move_item(s, panel.view, i, group, i - 1);
            }
            if i + 1 < items.end && ui.add(Secondary.button("Later", p).compact()).clicked() {
                return self.move_item(s, panel.view, i, group, i + 2);
            }
            if ui
                .add(Destructive.button("Remove", p).compact())
                .on_hover_text("Remove this item and its details")
                .clicked()
            {
                Self::remember(panel.view, Pick::Link(group));
                return Some(replace(s, self.items[i].head.line.clone(), ""));
            }
            None
        })
        .inner
    }

    fn period(&mut self, ui: &mut Ui, i: usize) {
        let list = self.items[i].events();
        ui.label(units(list.len(), "event"));
        for (j, item) in list.iter().enumerate() {
            if ui.selectable_label(false, short(&item.text, 33)).clicked() {
                self.select(event(i, j));
                self.reveal = true;
                break;
            }
        }
    }
    fn event_options(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
        j: usize,
    ) -> Option<String> {
        let mut dest = i;
        ui.horizontal_wrapped(|ui| {
            ui.label("Period");
            egui::ComboBox::from_id_salt("story_period")
                .selected_text(short(&self.items[i].head.label.text, 22))
                .show_ui(ui, |ui| {
                    for (k, t) in self.items.iter().enumerate() {
                        ui.selectable_value(&mut dest, k, short(&t.head.label.text, 24));
                    }
                });
        });
        let (s, p) = (panel.source, panel.palette);
        if dest != i {
            return self.move_event(
                s,
                panel.view,
                (i, j),
                Some((dest, self.items[dest].events().len())),
            );
        }
        ui.horizontal_wrapped(|ui| {
            if j > 0 && ui.add(Secondary.button("Earlier", p).compact()).clicked() {
                return self.move_event(s, panel.view, (i, j), Some((i, j - 1)));
            }
            if j + 1 < self.items[i].events().len()
                && ui.add(Secondary.button("Later", p).compact()).clicked()
            {
                return self.move_event(s, panel.view, (i, j), Some((i, j + 2)));
            }
            if ui
                .add(Destructive.button("Remove event", p).compact())
                .clicked()
            {
                return self.move_event(s, panel.view, (i, j), None);
            }
            None
        })
        .inner
    }
}

impl Draft {
    fn card(&mut self, ui: &mut Ui, panel: &Inspector<'_>, meta: &Metadata) -> Option<String> {
        let p = panel.palette;
        let mut edit = None;
        for (i, label, draft, saved) in [
            (0, "Assignee", &mut self.assignee, &meta.assigned),
            (1, "Ticket", &mut self.ticket, &meta.ticket),
        ] {
            ui.horizontal_wrapped(|ui| {
                ui.label(label);
                let enter = text_field(ui, draft, label, &mut false, 124., 80);
                let valid = draft.trim() != saved && (plain(draft) || draft.is_empty());
                if action(ui, p, "Set", valid) || enter && valid {
                    edit = Some(meta.change(panel.source, i, draft));
                }
            });
        }
        let mut priority = meta.priority.as_str();
        ui.horizontal_wrapped(|ui| {
            ui.label("Priority");
            egui::ComboBox::from_id_salt("card_priority")
                .selected_text(if priority.is_empty() {
                    "None"
                } else {
                    priority
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut priority, "", "None");
                    for level in PRIORITIES {
                        ui.selectable_value(&mut priority, level, level);
                    }
                });
        });
        if priority != meta.priority {
            return Some(meta.change(panel.source, 2, priority));
        }
        edit
    }

    fn people(
        &mut self,
        ui: &mut Ui,
        panel: &Inspector<'_>,
        step: &Feeling,
        score: u8,
        people: &[String],
    ) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Score");
            for n in 0..=5 {
                let active = score == n;
                if ui.selectable_label(active, n.to_string()).clicked() && !active {
                    edit = Some(replace(panel.source, step.number.clone(), &n.to_string()));
                }
            }
        });
        ui.label("People");
        ui.horizontal_wrapped(|ui| {
            for (i, person) in people.iter().enumerate() {
                let pos = step.actors.iter().position(|a| a == person);
                ui.colored_label(drawing::series(panel.palette, i), "●");
                if ui
                    .selectable_label(pos.is_some(), short(person, 18))
                    .clicked()
                {
                    edit = Some(step.participants(panel.source, pos, person));
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            let enter = text_field(ui, &mut self.extra, "New person", &mut false, 148., 80);
            let valid =
                plain(&self.extra) && !step.actors.iter().any(|name| name == self.extra.trim());
            if action(ui, panel.palette, "Add", valid) || enter && valid {
                edit = Some(step.participants(panel.source, None, &self.extra));
            }
        });
        edit
    }
}
