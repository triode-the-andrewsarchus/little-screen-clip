use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Board {
    fn cancel(&mut self) {
        self.drag = None;
    }
    fn selected(&self) -> Option<Pick> {
        Some(self.selected)
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        ui.add_space(6.);
        let edit = self.header(ui, s, p, view);
        ui.add_space(4.);
        let change = self.canvas(ui, s, p, view).or(edit);
        if self.kind.reserved(&self.draft.new_item) {
            ui.colored_label(ui.visuals().warn_fg_color, RESERVED);
        } else if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else {
            ui.small(match self.kind{
                Kind::Kanban=>"Drag cards between columns · Drag headers to reorder columns · Choose a card to edit details",
                Kind::Journey=>"Drag a face or click a score to rate a step · Drag steps between sections",
                Kind::Timeline=>"Drag a period to move its events · Drag an event to another period or reorder it",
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
            let name = label.text.clone();
            if panel.rename(ui, &mut self.draft.title, &name) {
                if matches!(picked, Pick::Port(Port { row: None, .. }))
                    && self.kind.reserved(&self.draft.title)
                {
                    self.note = Some(RESERVED.into());
                    return None;
                }
                Self::remember(panel.view, picked);
                return self.rename(panel.source);
            }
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

const RESERVED: &str = "That name starts with a Mermaid directive. Choose another first word.";

impl Kind {
    pub(super) fn reserved(self, name: &str) -> bool {
        self != Kind::Kanban
            && name.split_whitespace().next().is_some_and(|word| {
                ["section", "title", "accTitle", "accDescr"]
                    .iter()
                    .any(|cmd| word.eq_ignore_ascii_case(cmd))
            })
    }

    fn noun(self, pick: Pick) -> &'static str {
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
    fn header(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        let mut edit = None;
        let group = self.current();
        let target = short(self.heading(group), 19);
        ui.horizontal_wrapped(|ui| {
            if let Some(title) = &mut self.title {
                edit = title.show(ui, s, p, 21);
            }
            let (hint, label) = match self.kind {
                Kind::Kanban => ("Card title", "Add card"),
                Kind::Journey => ("New step", "Add step"),
                Kind::Timeline => ("Period name", "Add period"),
            };
            field(ui, &mut self.draft.new_item, hint, 150.);
            if self.kind == Kind::Journey {
                ui.add(
                    egui::DragValue::new(&mut self.draft.score)
                        .range(0..=5)
                        .prefix("Score "),
                );
            }
            let valid = plain(&self.draft.new_item)
                && !self.kind.reserved(&self.draft.new_item)
                && self.items.len() < LIMIT;
            if action(ui, p, label, valid) {
                edit = Some(self.new_item(s, group, view));
            }
            ui.weak(format!("in {target}"));
            if self.kind == Kind::Kanban && self.group_entry(ui, p, "Column name", "Add column") {
                edit = Some(self.new_group(s, view));
            }
        });
        if self.kind != Kind::Kanban {
            ui.horizontal_wrapped(|ui| {
                if self.group_entry(ui, p, "New section", "Add section") {
                    edit = Some(self.new_group(s, view));
                }
                if let Some(extra) = self.extras(ui, s, p, view) {
                    edit = Some(extra);
                }
            });
        }
        edit
    }

    fn extras(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        match (self.kind, self.selected) {
            (Kind::Timeline, Pick::Port(port)) => self.event_entry(ui, s, p, view, port.node),
            (Kind::Journey, _) => {
                for (i, name) in self.actors.iter().take(4).enumerate() {
                    ui.colored_label(drawing::series(p, i), "●");
                    ui.small(short(name, 12));
                }
                None
            }
            _ => None,
        }
    }

    fn group_entry(&mut self, ui: &mut Ui, p: &AppPalette, hint: &str, label: &str) -> bool {
        field(ui, &mut self.draft.new_section, hint, 136.);
        action(
            ui,
            p,
            label,
            plain(&self.draft.new_section) && self.groups.len() < 64,
        )
    }

    fn event_entry(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        i: usize,
    ) -> Option<String> {
        field(ui, &mut self.draft.extra, "Event name", 148.);
        let valid = plain(&self.draft.extra) && self.items[i].events().len() < 64;
        action(ui, p, "Add event", valid).then(|| self.add_event(s, view, i))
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
                field(ui, draft, label, 124.);
                let valid = draft.trim() != saved && (plain(draft) || draft.is_empty());
                if action(ui, p, "Set", valid) {
                    edit = Some(meta.change(panel.source, i, draft));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Priority");
            egui::ComboBox::from_id_salt("card_priority")
                .selected_text(if meta.priority.is_empty() {
                    "None"
                } else {
                    &meta.priority
                })
                .show_ui(ui, |ui| {
                    for level in std::iter::once("").chain(PRIORITIES) {
                        let same = meta.priority == level;
                        if ui
                            .selectable_label(same, if level.is_empty() { "None" } else { level })
                            .clicked()
                            && !same
                        {
                            edit = Some(meta.change(panel.source, 2, level));
                        }
                    }
                });
        });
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
            field(ui, &mut self.extra, "New person", 148.);
            let valid =
                plain(&self.extra) && !step.actors.iter().any(|name| name == self.extra.trim());
            if action(ui, panel.palette, "Add", valid) {
                edit = Some(step.participants(panel.source, None, &self.extra));
            }
        });
        edit
    }
}
