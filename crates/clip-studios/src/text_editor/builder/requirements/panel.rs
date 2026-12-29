use super::*;
use ButtonRole::{Destructive, Primary, Secondary};
use forms::Form;

mod navigation;

impl Requirements {
    pub(super) fn restore(&mut self, view: &mut View) {
        let pick = self
            .board
            .take_field_focus(view)
            .or_else(|| view.take_index(self.plan.links.len()).map(Pick::Link));
        if let Some(pick) = pick {
            self.select(pick);
        }
    }

    pub(super) fn select(&mut self, pick: Pick) {
        self.board.selected = Some(pick);
        self.board.reveal = true;
    }

    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<&'static str> {
        let mut direction = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            for (matrix, coverage, label, hint) in [
                (false, false, "Map", "Drag between cards to connect them"),
                (
                    false,
                    true,
                    "Coverage",
                    "Find requirements missing verification or design links",
                ),
                (
                    true,
                    false,
                    "Matrix",
                    "Explore every directed relationship, including parallel links",
                ),
            ] {
                let on = matrix == view.matrix && coverage == view.schematic;
                if ui
                    .add(selection_button(None, label, on, p))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.cancel();
                    view.matrix = matrix;
                    view.schematic = coverage;
                    self.board.reveal = true;
                }
            }
            ui.separator();
            for (element, label, hint) in [
                (false, "Requirement", "Add a requirement   ·   Insert"),
                (
                    true,
                    "Element",
                    "Add a system part, test or document   ·   Shift + Insert",
                ),
            ] {
                if ui
                    .add(
                        Secondary
                            .button_with_icon(Some(Icon::Plus), label, p)
                            .compact(),
                    )
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.add_card(element, None);
                }
            }
            let n = self.plan.nodes.len();
            if ui
                .add_enabled(
                    n >= 2,
                    Secondary
                        .button_with_icon(Some(Icon::Link), "Link", p)
                        .compact(),
                )
                .on_hover_text("Choose endpoints and a relationship type")
                .clicked()
            {
                self.new_link();
            }
            if !view.matrix && !view.schematic {
                // Keep direction, zoom and fit together in a narrow pane.
                if ui.available_size_before_wrap().x < 200. {
                    ui.end_row();
                } else {
                    ui.separator();
                }
                direction = self.orientation(ui);
                view.controls(ui, p);
            }
        });
        direction
    }

    fn orientation(&self, ui: &mut Ui) -> Option<&'static str> {
        let mut chosen = None;
        egui::ComboBox::from_id_salt("requirement_direction")
            .width(53.)
            .selected_text(&self.plan.direction)
            .show_ui(ui, |ui| {
                for (code, label) in [
                    ("LR", "Left to right"),
                    ("RL", "Right to left"),
                    ("TB", "Top to bottom"),
                    ("BT", "Bottom to top"),
                ] {
                    if ui
                        .selectable_label(self.plan.direction == code, label)
                        .clicked()
                    {
                        chosen = Some(code);
                    }
                }
            })
            .response
            .on_hover_text("Change the diagram direction");
        chosen
    }

    pub(super) fn details(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        if let Some(pick) = self.selected() {
            self.actions(ui, panel, pick);
            match pick {
                Pick::Link(i) => self.link_details(ui, panel, i),
                Pick::Port(port) => self.node_details(ui, panel, port),
            }
            ui.separator();
        }
        if self.selected().is_none() && !panel.view.schematic {
            let n = self.plan.requirements;
            let missing = (0..n)
                .filter(|&i| self.plan.coverage(i, "verifies").next().is_none())
                .count();
            if missing > 0
                && ui
                    .add(
                        Secondary
                            .button_with_icon(
                                Some(Icon::Grid),
                                format!("Missing verification   ·   {missing} of {n}"),
                                panel.palette,
                            )
                            .compact(),
                    )
                    .on_hover_text("Show requirements without an incoming verification link")
                    .clicked()
            {
                self.cancel();
                self.filter = coverage::Filter::Verification;
                panel.view.matrix = false;
                panel.view.schematic = true;
            }
        }
        self.outline(ui, panel);
    }

    fn actions(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, pick: Pick) {
        let p = panel.palette;
        let span = match pick {
            Pick::Link(i) => self.plan.links[i].line.clone(),
            Pick::Port(port) => {
                let d = &self.plan.nodes[port.node].declaration;
                port.row
                    .and_then(|i| d.values[i].last())
                    .cloned()
                    .unwrap_or_else(|| d.block.clone())
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            panel.line(ui, span);
            if ui
                .add(
                    Primary
                        .button_with_icon(Some(Icon::Pencil), "Edit", p)
                        .compact(),
                )
                .clicked()
            {
                self.edit(pick);
            }
            if let Pick::Port(port) = pick
                && !panel.view.matrix
                && !panel.view.schematic
                && self.plan.nodes.len() > 1
            {
                self.board.connect_button(ui, port);
            }
            if ui
                .add(
                    Destructive
                        .button_with_icon(Some(Icon::Trash), "", p)
                        .compact(),
                )
                .on_hover_text("Remove selection")
                .clicked()
            {
                self.open(Form::Remove(pick));
            }
            if ui
                .add(
                    Secondary
                        .button_with_icon(Some(Icon::Close), "", p)
                        .compact(),
                )
                .on_hover_text("Return to the outline")
                .clicked()
            {
                self.cancel();
                self.board.selected = None;
            }
        });
    }

    fn node_details(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, port: Port) {
        let i = port.node;
        let r = &self.plan.nodes[i].record;
        ui.horizontal_wrapped(|ui| {
            ui.strong(&r.name);
            ui.small(r.kind);
        });
        if let Some(row) = r.details(ui, port.row) {
            self.edit(Pick::Port(Port {
                node: i,
                row: Some(row),
            }));
        }
        if i < self.plan.requirements {
            ui.horizontal_wrapped(|ui| {
                for (verb, label) in [("verifies", "Verification"), ("satisfies", "Design")] {
                    if self.plan.coverage(i, verb).next().is_none()
                        && ui
                            .add(
                                Secondary
                                    .button_with_icon(Some(Icon::Plus), label, panel.palette)
                                    .compact(),
                            )
                            .clicked()
                    {
                        self.evidence(i, verb);
                    }
                }
            });
        }
        self.trace_list(ui, panel, i);
    }

    fn trace_list(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) {
        let node = &self.plan.nodes[i];
        let mut selected = None;
        for k in node.connected() {
            let relation = self.plan.links[k].relation;
            let incoming = relation.to == i;
            let other = if incoming { relation.from } else { relation.to };
            let arrow = if incoming { "←" } else { "→" };
            ui.horizontal(|ui| {
                if ui
                    .add(
                        Secondary
                            .button(format!("{arrow} {}", relation.verb), panel.palette)
                            .compact(),
                    )
                    .on_hover_text(self.plan.caption(relation))
                    .clicked()
                {
                    selected = Some(Pick::Link(k));
                }
                if ui
                    .link(short(self.plan.name(other), 23))
                    .on_hover_text("Reveal this card on the map")
                    .clicked()
                {
                    selected = Some(other.into());
                }
            });
        }
        if let Some(pick) = selected {
            self.jump(pick, panel.view);
        }
    }

    fn link_details(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, k: usize) {
        let relation = self.plan.links[k].relation;
        for (id, label) in [(relation.from, "From"), (relation.to, "To")] {
            ui.horizontal(|ui| {
                ui.label(label);
                if ui.link(short(self.plan.name(id), 30)).clicked() {
                    self.jump(id.into(), panel.view);
                }
            });
            if label == "From" {
                ui.strong(relation.verb);
            }
        }
        if let Some((_, desc)) = VERBS.iter().find(|v| v.0 == relation.verb) {
            ui.small(*desc);
        }
        if ui
            .add(
                Secondary
                    .button_with_icon(Some(Icon::Swap), "Reverse…", panel.palette)
                    .compact(),
            )
            .clicked()
        {
            self.open(Form::Link {
                old: Some(k),
                draft: Relation {
                    from: relation.to,
                    to: relation.from,
                    ..relation
                },
            });
        }
    }

    fn jump(&mut self, pick: Pick, view: &mut View) {
        self.cancel();
        self.select(pick);
        view.matrix = false;
        view.schematic = false;
    }

    fn outline(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) {
        let p = panel.palette;
        let n = self.plan.requirements;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Outline");
            ui.small(format!(
                "{}   ·   {}",
                units(n, "requirement"),
                units(self.plan.nodes.len() - n, "element")
            ));
        });
        let width = ui.available_width();
        let mut focus = false;
        let enter = text_field(
            ui,
            &mut self.search,
            "Find a name, ID or phrase",
            &mut focus,
            width,
            128,
        );
        let query = self.search.trim().to_lowercase();
        let mut target = None;
        for (i, item) in self.plan.nodes.iter().enumerate() {
            let r = &item.record;
            if !query.is_empty()
                && !r.name.to_lowercase().contains(&query)
                && !r.values.iter().any(|v| v.to_lowercase().contains(&query))
            {
                continue;
            }
            let icon = if r.element() {
                Icon::Layers
            } else {
                Icon::Clipboard
            };
            let label = format!("{}   ·   {}", short(&r.name, 20), short(&r.values[0], 12));
            let on = self.port().is_some_and(|p| p.node == i);
            if ui
                .add(selection_button(Some(icon), label, on, p))
                .on_hover_text(&r.values[1])
                .clicked()
                || enter
            {
                target = Some(i);
                break;
            }
        }
        if let Some(i) = target {
            self.jump(i.into(), panel.view);
        }
    }
}

impl Record {
    fn details(&self, ui: &mut Ui, current: Option<usize>) -> Option<usize> {
        let mut edit = None;
        let mut field = |ui: &mut Ui, k: usize| {
            let label = self.fields()[k].1;
            let value = &self.values[k];
            let caption = if value.is_empty() {
                format!("+ {label}")
            } else if k == 1 {
                short(value, 200)
            } else if k == 2 {
                format!("{value} risk")
            } else {
                short(value, 32)
            };
            if ui
                .selectable_label(current == Some(k), caption)
                .on_hover_text(format!("Edit {label}"))
                .clicked()
            {
                edit = Some(k);
            }
        };
        field(ui, 1);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            field(ui, 0);
            if !self.element() {
                field(ui, 2);
                field(ui, 3);
            }
        });
        edit
    }
}
