use super::*;
use crate::text_editor::FILLS;
use drawing::Inspector;

impl Graph {
    pub(in crate::text_editor::builder) fn sequence_inspector(
        &mut self,
        ui: &mut Ui,
        mut panel: Inspector<'_>,
    ) -> Option<String> {
        let (target, edit) = if let Some(i) = self.selected {
            (Drag::Message(i), self.message_panel(ui, &mut panel, i))
        } else if let Some(i) = self.selected_node {
            (Drag::Participant(i), self.person_panel(ui, &mut panel, i))
        } else if let Some(i) = self.lanes.selected_team {
            (Drag::Team(i), self.team_panel(ui, &mut panel, i))
        } else if let Some(i) = self.lanes.selected_band {
            (Drag::Band(i), self.band_panel(ui, &mut panel, i))
        } else {
            self.sequence_outline(ui, panel.source);
            return None;
        };
        if edit.is_some() && panel.view.focus.is_none() {
            panel.view.focus = Some(target.key());
        }
        edit
    }

    fn sequence_outline(&mut self, ui: &mut Ui, s: &str) {
        ui.strong(format!(
            "{}    ·    {}",
            units(self.nodes.len(), "participant"),
            units(self.links.len(), "message")
        ));
        let enter = text_field(
            ui,
            &mut self.filter,
            "Find a participant, message or note",
            &mut self.lanes.search,
            f32::INFINITY,
            80,
        );
        let (participants, events) = self.outline_rows(s);
        let first = participants
            .first()
            .copied()
            .map(Drag::Participant)
            .or_else(|| events.first().copied().map(Drag::from));
        if first.is_none() && !self.filter.trim().is_empty() {
            ui.weak("No matching participants, messages or notes");
        }
        let mut target = first.filter(|_| enter);
        for i in participants {
            ui.horizontal(|ui| {
                let count = self
                    .links
                    .iter()
                    .filter(|e| e.from == i || e.to == i)
                    .count();
                if ui
                    .selectable_label(false, short(&self.nodes[i].name, 24))
                    .clicked()
                {
                    target = Some(Drag::Participant(i));
                }
                ui.weak(units(count, "message"));
            });
        }
        ui.separator();
        for event in events {
            if self.outline_event(ui, s, event).clicked() {
                target = Some(event.into());
            }
        }
        if let Some(target) = target {
            self.pick_event(s, Some(target));
            self.lanes.reveal = Some(target);
        }
    }

    /// Match full labels and source identities before truncating anything
    /// for display. The first result follows visible column and row order.
    pub(super) fn outline_rows(&self, s: &str) -> (Vec<usize>, Vec<Event>) {
        let query = self.filter.trim().to_lowercase();
        let matches = |value: &str| query.is_empty() || value.to_lowercase().contains(&query);
        let found: Vec<_> = self
            .nodes
            .iter()
            .map(|n| matches(&n.name) || matches(&n.id))
            .collect();
        let participants = self
            .lanes
            .order
            .iter()
            .copied()
            .filter(|&i| found[i])
            .collect();
        let events = self
            .lanes
            .events
            .iter()
            .copied()
            .filter(|&event| match event {
                Event::Message(i) => {
                    let e = &self.links[i];
                    found[e.from]
                        || found[e.to]
                        || matches(&e.label)
                        || self.lanes.messages[i].note_text(s).is_some_and(matches)
                }
                Event::Band(i) => {
                    let b = &self.lanes.bands[i];
                    b.kind != BandKind::End && matches(&b.title)
                }
            })
            .collect();
        (participants, events)
    }

    fn outline_event(&self, ui: &mut Ui, s: &str, event: Event) -> egui::Response {
        match event {
            Event::Message(i) => {
                let e = &self.links[i];
                let note = self.lanes.messages[i].note_text(s).unwrap_or_default();
                let ends = format!(
                    "{} → {}",
                    short(&self.nodes[e.from].name, 32),
                    short(&self.nodes[e.to].name, 32)
                );
                let caption = if e.label.is_empty() { &ends } else { &e.label };
                ui.selectable_label(false, format!("{:02}   {}", i + 1, short(caption, 28)))
                    .on_hover_text(
                        format!("{ends}\n{}\n{}", short(&e.label, 120), short(note, 120)).trim(),
                    )
            }
            Event::Band(i) => {
                let title = &self.lanes.bands[i].title;
                ui.selectable_label(false, egui::RichText::new(short(title, 32)).strong())
                    .on_hover_text(short(title, 160))
            }
        }
    }

    fn band_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let band = &self.lanes.bands[i];
        let s = panel.source;
        ui.horizontal_wrapped(|ui| {
            ui.strong(match band.kind {
                BandKind::Note => "Note",
                BandKind::Divider => "Separator",
                _ => "Fragment",
            });
            panel.line(ui, band.range.clone());
        });
        ui.label(short(&band.title, 100));
        if let Some(r) = &band.body
            && edit_label(
                ui,
                panel.palette,
                &mut self.rename,
                &s[r.clone()],
                &mut self.native.rename_focus,
                false,
            )
        {
            if self.format == Format::Seqdiag
                && band.kind == BandKind::Begin
                && !s[..r.start].ends_with(['"', '\''])
            {
                return Some(replace(s, r.clone(), &format!("\"{}\"", self.rename)));
            }
            return Some(replace(s, r.clone(), &self.rename));
        }
        if let Some(r) = &band.line
            && ui
                .add(
                    ButtonRole::Destructive
                        .button("Remove", panel.palette)
                        .compact(),
                )
                .clicked()
        {
            panel.view.focus = Some(String::new());
            return Some(replace(s, r.clone(), ""));
        }
        None
    }

    fn person_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let s = panel.source;
        let p = panel.palette;
        let n = &self.nodes[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong(if self.lanes.actors.contains(&i) {
                "Actor"
            } else {
                "Participant"
            });
            ui.monospace(short(&n.id, 14));
            if let Some(r) = &n.line {
                panel.line(ui, r.clone());
            }
        });
        if edit_label(
            ui,
            p,
            &mut self.rename,
            &n.name,
            &mut self.native.rename_focus,
            true,
        ) {
            return self.participant_name(i, s);
        }
        if self.format != Format::Mermaid
            && let Some(color) =
                drawing::paint_picker(ui, "Fill", Properties::text(s, &n.effective().fill), FILLS)
        {
            return Some(self.participant_fill(s, i, &color));
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            self.send_control(ui, i, panel.view);
            if self.lanes.teams.is_empty() {
                for (label, step) in [("Left", -1), ("Right", 1)] {
                    let other = i.checked_add_signed(step).filter(|&v| v < self.nodes.len());
                    if ui
                        .add_enabled(
                            other.is_some(),
                            ButtonRole::Secondary.button(label, p).compact(),
                        )
                        .clicked()
                        && let Some(j) = other
                    {
                        edit = self.move_header(s, panel.view, i, j);
                    }
                }
            }
            if self.format != Format::Seqdiag
                && ui
                    .add_enabled(
                        valid_text(&self.message),
                        ButtonRole::Secondary.button("Add note", p).compact(),
                    )
                    .on_hover_text("Add a note using the message field")
                    .clicked()
            {
                let n = &self.nodes[i];
                let text = if self.format == Format::Mermaid {
                    format!("    Note over {}: {}", n.id, self.message)
                } else {
                    format!("note over {}: {}", n.id, self.message)
                };
                edit = Some(insert(s, self.end, &text));
            }
        });
        if let Some(draft) = self.team_controls(ui, panel, i) {
            return Some(draft);
        }
        self.person_links(ui, i, panel.view);
        edit
    }

    fn person_links(&self, ui: &mut Ui, i: usize, v: &mut View) {
        ui.separator();
        for (k, e) in self
            .links
            .iter()
            .enumerate()
            .filter(|(_, e)| e.from == i || e.to == i)
        {
            let (mark, peer) = if e.from == i {
                ("→", e.to)
            } else {
                ("←", e.from)
            };
            let label = format!(
                "{mark} {}   {}",
                short(&self.nodes[peer].name, 15),
                short(&e.label, 21)
            );
            if ui.selectable_label(false, label).clicked() {
                v.focus = Some(Drag::Message(k).key());
            }
        }
    }

    fn message_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let e = &self.links[i];
        let meta = &self.lanes.messages[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Message {}", i + 1));
            match meta.kind {
                Delivery::Call => {
                    ui.weak("Call");
                }
                Delivery::Return => {
                    ui.weak("Return");
                }
                _ => {}
            }
            panel.line(ui, e.range.clone());
            if let Some(mate) = meta.mate {
                let target = if mate > i { "Return" } else { "Call" };
                if ui
                    .add(
                        ButtonRole::Secondary
                            .button(format!("{target} #{}", mate + 1), panel.palette)
                            .compact(),
                    )
                    .on_hover_text(&self.links[mate].label)
                    .clicked()
                {
                    panel.view.focus = Some(Drag::Message(mate).key());
                }
            }
            if e.line.is_some() && e.activation.is_none() {
                clip_ui::buttons::toggle(ui, &mut self.lanes.grouping, "Wrap")
                    .on_hover_text("Put a range of messages in a loop or alternative");
            }
        });
        if self.lanes.grouping {
            return self.group_controls(ui, panel, i);
        }
        if let Some(draft) = self.endpoints(ui, s, i) {
            return Some(draft);
        }
        if edit_label(
            ui,
            panel.palette,
            &mut self.rename,
            &e.label,
            &mut self.native.rename_focus,
            false,
        ) {
            return self.label_message(s, i, &self.rename);
        }
        if let Some(draft) = self.message_options(ui, panel, i) {
            return Some(draft);
        }
        if self.links[i].line.is_none() {
            if let Some(r) = self.pair_range(s, i)
                && ui
                    .add(
                        ButtonRole::Destructive
                            .button("Remove pair", panel.palette)
                            .compact(),
                    )
                    .clicked()
            {
                panel.view.focus = Some(String::new());
                return Some(replace(s, r, ""));
            }
            ui.weak(match self.lanes.messages[i].kind {
                Delivery::Return => "This edits the return label only. The endpoints and color also apply to the call.",
                Delivery::Call => "Use Inside to add a message before the return. Press P to visit the return.",
                _ => "This statement also controls other messages. Change its structure in Source.",
            });
            return None;
        }
        self.actions(ui, panel, i)
    }

    fn endpoints(&self, ui: &mut Ui, s: &str, i: usize) -> Option<String> {
        let e = &self.links[i];
        if self.editable_ends_for_message(i).is_none() {
            ui.label(format!(
                "{} → {}",
                short(&self.nodes[e.from].name, 19),
                short(&self.nodes[e.to].name, 19)
            ));
            return None;
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            for (k, current) in [e.from, e.to].into_iter().enumerate() {
                if k == 1 {
                    ui.label("→");
                }
                let mut id = current;
                egui::ComboBox::from_id_salt(("seq_target", k))
                    .width(126.)
                    .selected_text(short(&self.nodes[current].name, 13))
                    .show_ui(ui, |ui| {
                        for &j in &self.lanes.order {
                            ui.selectable_value(&mut id, j, short(&self.nodes[j].name, 26));
                        }
                    });
                if id != current {
                    edit = self.redirect_message(s, i, k, id);
                }
            }
        });
        edit
    }

    fn message_options(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Option<String> {
        let s = panel.source;
        let e = &self.links[i];
        let m = &self.lanes.messages[i];
        if m.kind == Delivery::Plain {
            let mut dash = e.reply;
            let mut asynchronous = m.asynchronous;
            ui.horizontal_wrapped(|ui| {
                clip_ui::buttons::toggle(ui, &mut dash, "Dashed");
                clip_ui::buttons::toggle(ui, &mut asynchronous, "Async");
            });
            if dash != e.reply || asynchronous != m.asynchronous {
                return e.mode(s, self.format, dash, asynchronous);
            }
        }
        if self.format != Format::Seqdiag {
            return None;
        }
        if let Some(color) = e.props.stroke_picker(ui, s, "Line") {
            return e.props.set_stroke(s, &color);
        }
        if m.kind != Delivery::Return {
            let current = Properties::text(s, &m.note);
            let mut note = false;
            ui.horizontal_wrapped(|ui| {
                field(ui, &mut self.lanes.text, "Side note", 166.);
                note = action(
                    ui,
                    panel.palette,
                    "Set note",
                    valid_text(&self.lanes.text) && self.lanes.text != current,
                );
            });
            if note {
                return e.props.set(s, &m.note, "note", &self.lanes.text);
            }
        }
        None
    }

    fn actions(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let e = &self.links[i];
        let line = e.line.clone()?;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            for (name, step) in [("Earlier", -1), ("Later", 1)] {
                let adjacent = Self::adjacent(&self.links, i, step);
                if ui
                    .add_enabled(
                        adjacent.is_some(),
                        ButtonRole::Secondary.button(name, p).compact(),
                    )
                    .clicked()
                    && let Some(ranges) = adjacent
                {
                    edit = Some(swap(s, ranges));
                    panel.view.focus = i.checked_add_signed(step).map(|j| Drag::Message(j).key());
                }
            }
            if ui
                .add_enabled(
                    valid_text(&self.message) && self.links.len() < 256,
                    ButtonRole::Secondary.button("Insert reply", p).compact(),
                )
                .on_hover_text("Use the message field to reply immediately after this message")
                .clicked()
            {
                edit = self.message_at(s, e.to, e.from, Position::After(i), true);
                panel.view.focus = Some(Drag::Message(i + 1).key());
            }
            if ui
                .add_enabled(
                    e.activation.is_none(),
                    ButtonRole::Destructive.button("Remove", p).compact(),
                )
                .on_disabled_hover_text("Edit the activation and its message together in Source.")
                .clicked()
            {
                edit = Some(replace(s, line, ""));
                panel.view.focus = Some(String::new());
            }
        });
        edit
    }

    fn group_controls(&mut self, ui: &mut Ui, panel: &Inspector<'_>, i: usize) -> Option<String> {
        let mut edit = None;
        let p = panel.palette;
        let s = panel.source;
        ui.horizontal_wrapped(|ui| {
            ui.label("Through");
            egui::ComboBox::from_id_salt("block_through")
                .selected_text(format!("Message {}", self.lanes.through + 1))
                .show_ui(ui, |ui| {
                    for j in i..self.links.len() {
                        if j > i && Self::adjacent(&self.links, j, -1).is_none() {
                            break;
                        }
                        ui.selectable_value(
                            &mut self.lanes.through,
                            j,
                            format!("{}   {}", j + 1, short(&self.links[j].label, 20)),
                        );
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.lanes.condition, "Condition", 132.);
            for (label, kind) in [("Loop", "loop"), ("Alt", "alt")] {
                if ui
                    .add_enabled(
                        valid_text(&self.lanes.condition),
                        ButtonRole::Secondary.button(label, p).compact(),
                    )
                    .clicked()
                {
                    edit =
                        self.wrap_messages(s, kind, i, self.lanes.through, &self.lanes.condition);
                }
            }
        });
        edit
    }
}

fn edit_label(
    ui: &mut Ui,
    p: &AppPalette,
    value: &mut String,
    current: &str,
    focus: &mut bool,
    name: bool,
) -> bool {
    ui.horizontal_wrapped(|ui| {
        let enter = text_field(
            ui,
            value,
            if name { "Display name" } else { "Label" },
            focus,
            174.,
            if name { 80 } else { 200 },
        );
        let valid = (if name {
            plain(value)
        } else {
            valid_text(value)
        }) && value.trim() != current;
        action(ui, p, if name { "Rename" } else { "Apply" }, valid) || valid && enter
    })
    .inner
}

impl Graph {
    fn team_controls(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let doc = self.lanes.index.as_ref()?;
        if let Some(j) = self.lanes.teams.iter().position(|t| t.members.contains(&i)) {
            if ui
                .selectable_label(
                    false,
                    format!("Group    {}", short(&self.lanes.teams[j].name, 23)),
                )
                .clicked()
            {
                panel.view.focus = Some(Drag::Team(j).key());
            }
            return None;
        }
        let s = panel.source;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.lanes.text, "Group name", 138.);
            if action(ui, panel.palette, "New group", plain(&self.lanes.text)) {
                let name = self.lanes.text.trim();
                let id = &self.nodes[i].id;
                let text = format!("group {{\n  label = \"{name}\";\n  {id};\n}}");
                let change = doc.sections[0].insertion(s, &text);
                edit = Some(patches(s, vec![change]));
                panel.view.focus = Some(Drag::Team(self.lanes.teams.len()).key());
            }
        });
        edit
    }

    fn team_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let s = panel.source;
        let doc = self.lanes.index.as_ref()?;
        let team = &self.lanes.teams[i];
        let sec = &doc.sections[team.section];
        ui.horizontal(|ui| {
            ui.strong("Participant group");
            panel.line(ui, sec.heading.span.clone());
        });
        if edit_label(
            ui,
            panel.palette,
            &mut self.rename,
            &team.name,
            &mut self.native.rename_focus,
            true,
        ) {
            return Some(doc.set(s, team.section, "label", &self.rename));
        }
        if let Some(color) =
            drawing::paint_picker(ui, "Fill", Properties::text(s, &team.color), FILLS)
        {
            return Some(doc.set(s, team.section, "color", &color));
        }
        let mut edit = None;
        ui.separator();
        for &j in &team.members {
            if ui
                .selectable_label(false, short(&self.nodes[j].name, 26))
                .clicked()
            {
                panel.view.focus = Some(Drag::Participant(j).key());
            }
        }
        let free: Vec<_> = (0..self.nodes.len())
            .filter(|j| !self.lanes.teams.iter().any(|t| t.members.contains(j)))
            .collect();
        if !free.is_empty() {
            egui::ComboBox::from_id_salt("seqdiag_add_member")
                .selected_text("Add participant")
                .show_ui(ui, |ui| {
                    for j in free {
                        let n = &self.nodes[j];
                        if ui.selectable_label(false, short(&n.name, 24)).clicked() {
                            let patch = sec.insertion(s, &format!("{};", n.id));
                            edit = Some(patches(s, vec![patch]));
                        }
                    }
                });
        }
        if ui
            .add(
                ButtonRole::Secondary
                    .button("Ungroup", panel.palette)
                    .compact(),
            )
            .on_hover_text("Keep participants and their attributes")
            .clicked()
        {
            edit = self.ungroup(s, i);
            if edit.is_some() {
                panel.view.focus = Some(String::new());
            } else {
                self.note = Some("Use Source to preserve the group's custom attributes.".into());
            }
        }
        edit
    }
}
