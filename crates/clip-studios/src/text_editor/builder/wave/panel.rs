use super::*;

#[derive(Default)]
pub(super) struct Draft {
    name: String,
    period: f64,
    phase: f64,
    group: String,
    count: usize,
    pub(super) data: String,
    marker: String,
    pub(super) label: String,
    pub(super) shape: String,
}

impl Draft {
    pub(super) fn new(lane: &Lane, index: usize) -> Self {
        let run = run_start(&lane.samples, index).map(|i| &lane.samples[i]);
        Self {
            name: lane.name.clone(),
            period: lane.period,
            phase: lane.phase,
            group: lane.groups.last().cloned().unwrap_or_default(),
            count: 1,
            data: run.and_then(|s| s.label.as_deref()).unwrap_or("").into(),
            marker: lane
                .marker(index)
                .map_or_else(String::new, |id| char::from(id).to_string()),
            ..Default::default()
        }
    }
}

pub(super) fn text_field(
    ui: &mut Ui,
    draft: &mut String,
    hint: &str,
    focus: &mut bool,
    width: f32,
) -> bool {
    let mut field = egui::TextEdit::singleline(draft)
        .hint_text(hint)
        .desired_width(width)
        .char_limit(4096)
        .show(ui);
    if std::mem::take(focus) {
        clip_ui::ui_ext::focus_text(ui.ctx(), &mut field, draft.chars().count());
    }
    field.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

impl Timing {
    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<Edit> {
        ui.horizontal_wrapped(|ui| {
            for (page, label) in [
                (Pane::Signal, "Signal"),
                (Pane::Cell, "Cell"),
                (Pane::Links, "Links"),
            ] {
                if choice(ui, &mut self.pane, page, label).changed() {
                    self.edge = None;
                    self.focus_text = false;
                }
            }
            let span = self.edge.map_or_else(
                || self.doc.lanes[self.cell.row].span.clone(),
                |i| self.doc.edges[i].span.clone(),
            );
            panel.line(ui, span);
        });
        ui.add_space(4.);
        ui.push_id(self.pane as u8, |ui| match self.pane {
            Pane::Signal => self
                .signal_panel(ui, panel.palette)
                .map(|edit| Edit::Signal(self.cell.row, edit)),
            Pane::Cell => self
                .cell_panel(ui, panel.palette)
                .map(|edit| Edit::Trace(self.cell.row, edit)),
            Pane::Links => self.links_panel(ui, panel.palette).map(Edit::Link),
        })
        .inner
    }

    fn signal_panel(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<SignalEdit> {
        let row = self.cell.row;
        let lane = &self.doc.lanes[row];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Name");
            let enter = text_field(
                ui,
                &mut self.draft.name,
                "Signal name",
                &mut self.focus_text,
                142.,
            );
            let changed = self.draft.name != lane.name;
            if action(ui, p, "Rename", changed) || changed && enter {
                edit = Some(SignalEdit::Rename(self.draft.name.clone()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Period");
            ui.add(
                egui::DragValue::new(&mut self.draft.period)
                    .speed(0.25)
                    .range(0.001..=4096.),
            )
            .on_hover_text("Width of one source cell, in cycles");
            ui.label("Phase");
            ui.add(
                egui::DragValue::new(&mut self.draft.phase)
                    .speed(0.25)
                    .range(-4096.0..=4096.),
            )
            .on_hover_text("Positive phase advances this signal");
            let (period, phase) = (self.draft.period, self.draft.phase);
            if action(ui, p, "Set", period != lane.period || phase != lane.phase) {
                edit = Some(SignalEdit::Timing { period, phase });
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(Secondary.button("Duplicate", p).compact())
                .on_hover_text("Copy without marker IDs")
                .clicked()
            {
                edit = Some(SignalEdit::Duplicate);
            }
            for (next, icon, tip) in [
                (row.saturating_sub(1), Icon::ArrowUp, "Move up"),
                (row + 1, Icon::ArrowDown, "Move down"),
            ] {
                let allowed =
                    row != next && self.doc.lanes.get(next).is_some_and(|n| lane.sibling_of(n));
                if ui
                    .add_enabled(
                        allowed,
                        Secondary.button_with_icon(Some(icon), "", p).compact(),
                    )
                    .on_hover_text(tip)
                    .clicked()
                {
                    edit = Some(SignalEdit::MoveTo(next));
                }
            }
            if ui
                .add_enabled(
                    self.doc.lanes.len() > 1,
                    Destructive.button("Remove", p).compact(),
                )
                .clicked()
            {
                edit = Some(SignalEdit::Remove);
            }
        });
        ui.separator();
        self.group_panel(ui, p).or(edit)
    }

    fn group_panel(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<SignalEdit> {
        let row = self.cell.row;
        let lane = &self.doc.lanes[row];
        let grouped = self.doc.named_group(row);
        let count = self.doc.lanes[row..]
            .iter()
            .take_while(|next| lane.sibling_of(next))
            .count();
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Group");
            field(ui, &mut self.draft.group, "Group name", 110.);
            let named = !self.draft.group.trim().is_empty();
            if grouped {
                let changed = lane.groups.last() != Some(&self.draft.group);
                if action(ui, p, "Rename", named && changed) {
                    edit = Some(SignalEdit::RenameGroup(self.draft.group.clone()));
                }
                if ui.add(Secondary.button("Ungroup", p).compact()).clicked() {
                    edit = Some(SignalEdit::Ungroup);
                }
            } else {
                ui.add(egui::DragValue::new(&mut self.draft.count).range(1..=count))
                    .on_hover_text("Number of consecutive lanes, starting here");
                if action(ui, p, "Group", named) {
                    edit = Some(SignalEdit::Group {
                        through: row + self.draft.count - 1,
                        name: self.draft.group.clone(),
                    });
                }
            }
        });
        if !grouped {
            ui.small("Choose how many signals to group from here.");
        }
        edit
    }

    fn cell_panel(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<TraceEdit> {
        let Cell { row, index } = self.cell;
        let lane = &self.doc.lanes[row];
        if !lane.editable() {
            ui.label("Use Source for subcycle or extended wave syntax.");
            return None;
        }
        if lane.samples.is_empty() {
            return action(ui, p, "Add a cell", true).then_some(TraceEdit::Insert(0));
        }
        let start = run_start(&lane.samples, index).unwrap_or(index);
        let sample = &lane.samples[start];
        ui.horizontal_wrapped(|ui| {
            ui.strong(short(&lane.name, 18));
            ui.small(format!("Cell {} of {}", index + 1, lane.samples.len()));
            ui.monospace(char::from(lane.samples[index].code).to_string());
        });
        let mut edit = None;
        if sample.bus() {
            ui.horizontal_wrapped(|ui| {
                ui.label("Data");
                let enter = text_field(
                    ui,
                    &mut self.draft.data,
                    "Bus label",
                    &mut self.focus_text,
                    142.,
                );
                let changed = sample.label.as_deref().unwrap_or("") != self.draft.data;
                if action(ui, p, "Apply", changed) || changed && enter {
                    edit = Some(TraceEdit::Label(index, self.draft.data.clone()));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Interval");
            let mut state = sample.code;
            let types = BASIC
                .iter()
                .map(|&(code, _, label)| (code, label))
                .chain(EXTENDED.iter().copied())
                .filter(|&(code, _)| !b".|".contains(&code));
            let current = types
                .clone()
                .find(|&(code, _)| code == state)
                .map_or("State", |(_, title)| title);
            egui::ComboBox::from_id_salt("wave_interval")
                .selected_text(current)
                .width(144.)
                .show_ui(ui, |ui| {
                    for (code, label) in types {
                        ui.selectable_value(&mut state, code, label);
                    }
                });
            if state != sample.code {
                edit = Some(TraceEdit::Interval(index, state));
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, at) in [("+ Before", index), ("+ After", index + 1)] {
                if ui.add(Secondary.button(label, p).compact()).clicked() {
                    edit = Some(TraceEdit::Insert(at));
                }
            }
            if ui
                .add_enabled(
                    lane.samples.len() > 1,
                    Destructive.button("Delete cell", p).compact(),
                )
                .clicked()
            {
                edit = Some(TraceEdit::Delete(index));
            }
        });
        ui.small("Use arrow keys on the timeline, then type a state or press Insert or Delete.");
        edit
    }

    fn links_panel(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<LinkEdit> {
        let mut edit = if let Some(index) = self.edge {
            self.edge_panel(ui, p, index)
        } else {
            self.marker_panel(ui, p)
        };
        ui.separator();
        let mut selected = None;
        for (i, edge) in self.doc.edges.iter().enumerate() {
            let text = format!(
                "{}{}{}    {}",
                char::from(edge.from),
                short(&edge.shape, 8),
                char::from(edge.to),
                short(&edge.label, 26)
            );
            if ui.selectable_label(self.edge == Some(i), text).clicked() {
                selected = Some(i);
            }
        }
        if let Some(index) = selected {
            self.select_edge(index);
            edit = None;
        }
        edit
    }

    fn marker_panel(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<LinkEdit> {
        let lane = &self.doc.lanes[self.cell.row];
        let old = lane.marker(self.cell.index);
        ui.strong(format!(
            "{}    ·    Cell {}",
            short(&lane.name, 18),
            self.cell.index + 1
        ));
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Marker");
            let enter = text_field(ui, &mut self.draft.marker, "ID", &mut self.focus_text, 40.);
            let id = self.draft.marker.as_bytes();
            let valid = id.len() == 1 && id[0].is_ascii_alphanumeric() && Some(id[0]) != old;
            if action(ui, p, if old.is_some() { "Rename" } else { "Add" }, valid) || valid && enter
            {
                edit = Some(LinkEdit::Marker(self.cell, Some(id[0])));
            }
            if ui
                .add_enabled(old.is_some(), Destructive.button("Clear", p).compact())
                .clicked()
            {
                edit = Some(LinkEdit::Marker(self.cell, None));
            }
        });
        ui.small("Use a unique letter or digit. Link creates missing markers when you drag between cells.");
        edit
    }

    fn edge_panel(&mut self, ui: &mut Ui, p: &AppPalette, index: usize) -> Option<LinkEdit> {
        let edge = &self.doc.edges[index];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.monospace(char::from(edge.from).to_string());
            egui::ComboBox::from_id_salt("wave_edge")
                .width(62.)
                .selected_text(short(&self.draft.shape, 8))
                .show_ui(ui, |ui| {
                    for &shape in SHAPES {
                        ui.selectable_value(&mut self.draft.shape, shape.into(), shape);
                    }
                });
            ui.monospace(char::from(edge.to).to_string());
            if ui
                .add(Destructive.button("Remove link", p).compact())
                .clicked()
            {
                edit = Some(LinkEdit::Remove(index));
            }
        });
        ui.horizontal_wrapped(|ui| {
            let enter = text_field(
                ui,
                &mut self.draft.label,
                "Link label",
                &mut self.focus_text,
                164.,
            );
            let changed = edge.label != self.draft.label || edge.shape != self.draft.shape;
            if action(ui, p, "Apply", changed) || changed && enter {
                edit = Some(LinkEdit::Update(
                    index,
                    self.draft.shape.clone(),
                    self.draft.label.clone(),
                ));
            }
        });
        edit
    }
}
