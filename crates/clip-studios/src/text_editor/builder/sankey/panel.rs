//! The inspector also exposes tiny or occluded flows by name and amount.
use super::*;
use clip_ui::{buttons::selection_button, icons::Icon};

impl Diagram {
    pub(super) fn matches(&self, query: &str) -> Vec<(Pick, String)> {
        let query = query.to_ascii_lowercase();
        let matches = |text: &str| {
            let text = text.to_ascii_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        };
        let mut results = vec![];
        for (i, node) in self.nodes.iter().enumerate() {
            if matches(&node.name) {
                results.push((i.into(), short(&node.name, 40)));
            }
        }
        for (i, flow) in self.flows.iter().enumerate() {
            let [a, b] = flow.ends.map(|n| &self.nodes[n].name);
            let number = i + 1;
            if matches(&format!("#{number} {a} {b} {}", flow.value)) {
                let amount = compact_number(flow.value, 78.);
                let names = format!("{} → {}", short(a, 18), short(b, 18));
                results.push((Pick::Link(i), format!("#{number}    {names}    {amount}")));
            }
        }
        results
    }
}

impl Node {
    fn totals(&self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("In   {}", compact_number(rounded(self.input), 80.)));
            ui.separator();
            ui.label(format!(
                "Out   {}",
                compact_number(rounded(self.output), 80.)
            ));
            if !self.incoming.is_empty() && !self.outgoing.is_empty() {
                ui.separator();
                if self.balanced() {
                    ui.small("Balanced");
                } else {
                    let delta = rounded(self.input - self.output);
                    ui.colored_label(ui.visuals().warn_fg_color, format!("Net  {delta:+}"));
                }
            }
        });
    }
}

impl Editor {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        ui.add_space(5.);
        let id = ui.make_persistent_id("sankey_options");
        (self.amount, self.values) = ui
            .data(|data| data.get_temp(id))
            .unwrap_or((self.amount, self.values));
        let compact = ui.available_width() < 620.;
        ui.horizontal_wrapped(|ui| {
            if compact {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            view.controls(ui, p);
            ui.separator();
            if ui
                .add(
                    Secondary
                        .button_with_icon(Some(Icon::Plus), "Flow", p)
                        .compact(),
                )
                .clicked()
            {
                self.add(None);
            }
            ui.label(if compact { "Drag" } else { "Drag amount" })
                .on_hover_text("Amount to transfer when dragging between nodes");
            ui.add(
                egui::DragValue::new(&mut self.amount)
                    .range(0.0..=1.0e12)
                    .speed(0.25),
            );
            ui.separator();
            toggle(ui, &mut self.values, "Values").on_hover_text("Show amounts on the flows");
            self.find(ui);
        });
        ui.add_space(5.);
        ui.data_mut(|data| data.insert_temp(id, (self.amount, self.values)));
    }

    fn find(&mut self, ui: &mut Ui) {
        let mut selected = None;
        let popup = egui::ComboBox::from_id_salt("sankey_find")
            .width(95.)
            .height(300.)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .selected_text("Find…")
            .show_ui(ui, |ui| {
                let mut focus = self.query.is_none();
                let query = self.query.get_or_insert_default();
                let submit = text_field(ui, query, "Node, amount or #flow", &mut focus, 235., 180);
                let results = self.data.matches(query);
                ui.small(units(results.len(), "result"));
                for (n, (pick, text)) in results.into_iter().enumerate() {
                    if ui
                        .selectable_label(self.selected() == Some(pick), text)
                        .clicked()
                        || submit && n == 0
                    {
                        selected = Some(pick);
                        ui.close();
                    }
                }
            });
        if popup.inner.is_none() {
            self.query = None;
        }
        if let Some(pick) = selected {
            self.reveal(pick);
        }
    }

    pub(super) fn node_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<Change> {
        let p = panel.palette;
        let node = &self.data.nodes[i];
        let mut change = None;
        let mut prefill = None;
        let compact = ui.available_width() < 290.;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Node");
            if let Some(&j) = node.incoming.iter().chain(&node.outgoing).min() {
                panel.line(ui, self.data.flows[j].line.clone());
            }
            let names = if compact {
                ["+ In", "+ Out"]
            } else {
                ["+ Input", "+ Output"]
            };
            for (side, label) in [(1, names[0]), (0, names[1])] {
                if ui.add(Secondary.button(label, p).compact()).clicked() {
                    prefill = Some((side, i));
                }
            }
        });
        if prefill.is_some() {
            self.add(prefill);
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            let enter = text_field(
                ui,
                &mut self.draft.name,
                "Node name",
                &mut self.draft.focus,
                158.,
                180,
            );
            let name = self.draft.name.trim();
            let valid = !name.is_empty() && name != node.name;
            if action(ui, p, "Rename", valid) || enter && valid {
                change = Some(Change::Rename(i, name.into()));
            }
        });
        node.totals(ui);
        if !node.balanced()
            && ui
                .add_enabled(
                    node.output > 0.,
                    Secondary.button("Balance outputs", p).compact(),
                )
                .on_hover_text(
                    "Scale every outgoing amount to match the input total, keeping its share",
                )
                .on_disabled_hover_text("Set one outgoing amount first")
                .clicked()
        {
            change = Some(Change::Balance(i));
        }
        ui.separator();
        if let Some(row) = self.related(ui, p, node) {
            self.reveal(Pick::Link(row));
        }
        change
    }

    fn related(&self, ui: &mut Ui, p: &AppPalette, node: &Node) -> Option<usize> {
        let mut result = None;
        for (side, rows) in [&node.incoming, &node.outgoing].into_iter().enumerate() {
            for &row in rows {
                let flow = &self.data.flows[row];
                let other = flow.ends[side];
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(drawing::series(p, other), "●");
                    let prefix = if side == 0 { "From" } else { "To" };
                    let name = short(&self.data.nodes[other].name, 19);
                    let label =
                        format!("{prefix}   {name}     {}", compact_number(flow.value, 78.));
                    if ui
                        .add(Secondary.button(label, p).compact())
                        .on_hover_text(self.description(row))
                        .clicked()
                    {
                        result = Some(row);
                    }
                });
            }
        }
        result
    }

    fn flow_header(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        index: Option<usize>,
    ) -> Option<Change> {
        let p = panel.palette;
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(i) = index {
                ui.strong(format!("Flow {}", i + 1));
                panel.line(ui, self.data.flows[i].line.clone());
                if ui
                    .add_enabled(
                        self.data.flows.len() > 1,
                        Destructive.button("Remove", p).compact(),
                    )
                    .clicked()
                {
                    change = Some(Change::Remove(i));
                }
            } else {
                ui.strong("New flow");
                if ui.add(Secondary.button("Cancel", p).compact()).clicked() {
                    self.select(self.pick);
                }
            }
        });
        change
    }

    pub(super) fn flow_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        index: Option<usize>,
    ) -> Option<Change> {
        let p = panel.palette;
        let mut change = self.flow_header(ui, panel, index);
        if index.is_none() && !self.draft.adding {
            return None;
        }
        if let Some(pick) = self.endpoints(ui, p, index) {
            self.reveal(pick);
            return None;
        }
        let preview = match self.drag.map(|d| d.gesture) {
            Some(Gesture::Scale { value, .. }) => Some(value),
            _ => None,
        };
        change = self.amount_control(ui, p, index, preview).or(change);
        if let Some(i) = index {
            let flow = &self.data.flows[i];
            let [from, to] = flow.ends;
            let value = preview.unwrap_or(flow.value);
            let share = |total: f64| {
                let updated = total - flow.value + value;
                if updated > 0. {
                    value / updated * 100.
                } else {
                    0.
                }
            };
            ui.small(format!(
                "{:.1}% of output    ·    {:.1}% of input",
                share(self.data.nodes[from].output),
                share(self.data.nodes[to].input)
            ));
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                field(ui, &mut self.draft.name, "New node", 140.);
                if action(ui, p, "Insert step", !self.draft.name.trim().is_empty()) {
                    change = Some(Change::Via(i, self.draft.name.clone()));
                }
            })
            .response
            .on_hover_text("Route the same amount through a new intermediate node");
        }
        change
    }

    fn amount_control(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        index: Option<usize>,
        preview: Option<f64>,
    ) -> Option<Change> {
        ui.horizontal_wrapped(|ui| {
            ui.label("Amount");
            if let Some(v) = preview {
                ui.strong(v.to_string());
                ui.small("Release to apply");
                return None;
            }
            let submit = text_field(
                ui,
                &mut self.draft.amount,
                "Value",
                &mut self.draft.focus,
                100.,
                36,
            );
            let changed = index.is_none_or(|i| {
                self.data.ends(i) != self.draft.ends
                    || self.draft.amount.trim().parse::<f64>().ok()
                        != Some(self.data.flows[i].value)
            });
            let ready = changed
                && !self.draft.amount.trim().is_empty()
                && self.draft.ends.iter().all(|v| !v.trim().is_empty());
            let button = if index.is_some() { "Apply" } else { "Add flow" };
            if action(ui, p, button, ready) || submit && ready {
                return Some(Change::Write(
                    index,
                    self.draft.ends.clone(),
                    self.draft.amount.clone(),
                ));
            }
            None
        })
        .inner
    }

    fn endpoints(&mut self, ui: &mut Ui, p: &AppPalette, index: Option<usize>) -> Option<Pick> {
        let mut target = None;
        for (side, label) in ["From", "To"].into_iter().enumerate() {
            let name = &mut self.draft.ends[side];
            ui.horizontal_wrapped(|ui| {
                if let Some(i) = index {
                    let node = self.data.flows[i].ends[side];
                    if ui
                        .add_sized([53., 28.], selection_button(None, label, false, p))
                        .on_hover_text(format!("Go to {}", self.data.nodes[node].name))
                        .clicked()
                    {
                        target = Some(node.into());
                    }
                } else {
                    ui.add_sized([53., 28.], egui::Label::new(label));
                }
                let mut focus = index.is_none() && self.draft.focus && name.is_empty();
                if focus {
                    self.draft.focus = false;
                }
                text_field(ui, name, "Choose or type a node", &mut focus, 150., 180);
                egui::ComboBox::from_id_salt(("ends", side))
                    .width(25.)
                    .selected_text("")
                    .show_ui(ui, |ui| {
                        for node in &self.data.nodes {
                            ui.selectable_value(name, node.name.clone(), short(&node.name, 32));
                        }
                    });
            });
        }
        target
    }
}
