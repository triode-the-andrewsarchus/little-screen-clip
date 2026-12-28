//! The inspector is keyed by the selected source object, even when the
//! native renderer has reordered its rows, nodes and connection paths.
use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};
use drawing::Inspector;

impl Graph {
    pub(in crate::text_editor::builder::graph) fn d2_properties(
        &mut self,
        ui: &mut Ui,
        mut panel: Inspector<'_>,
    ) -> Option<String> {
        let Some(pick) = self.board.selected else {
            self.native.rename_focus = false;
            self.directory(ui);
            return None;
        };
        let (heading, range) = match pick {
            Pick::Port(port) => {
                let item = self.endpoint(port);
                let line = item.line.clone().or_else(|| self.d2.first_use(port));
                let title = if port.row.is_some() {
                    "Field"
                } else if self.d2.groups[port.node] {
                    "Group"
                } else {
                    "Node"
                };
                (title, line)
            }
            Pick::Link(i) => ("Connection", Some(self.links[i].range.clone())),
        };
        let leave = ui
            .horizontal_wrapped(|ui| {
                ui.strong(heading);
                if let Some(span) = range {
                    panel.line(ui, span);
                }
                ui.add(Secondary.button("Outline", panel.palette).compact())
                    .clicked()
            })
            .inner;
        if leave {
            self.focus(None);
            return None;
        }
        match pick {
            Pick::Port(p) if p.row.is_some() => self.member_panel(ui, &mut panel, p),
            Pick::Port(p) => self.node_panel(ui, &mut panel, p.node),
            Pick::Link(i) => self.edge_panel(ui, &mut panel, i),
        }
    }

    fn directory(&mut self, ui: &mut Ui) {
        outline_heading(ui, "node", self.nodes.len(), self.links.len());
        ui.add(
            egui::TextEdit::singleline(&mut self.d2.filter)
                .hint_text("Find node, field or connection")
                .desired_width(f32::INFINITY)
                .char_limit(96),
        );
        let filter = self.d2.filter.trim().to_lowercase();
        let matches = |text: &str| filter.is_empty() || text.to_lowercase().contains(&filter);
        let mut pick = None;
        for (i, n) in self.nodes.iter().enumerate() {
            if (matches(&n.name) || matches(&n.id)) && self.directory_node(ui, i) {
                pick = Some(Pick::from(i));
            }
            if !filter.is_empty() {
                for (row, field) in n.members.iter().enumerate() {
                    if matches(&field.key) || matches(&field.name) {
                        let p = Port {
                            node: i,
                            row: Some(row),
                        };
                        if ui
                            .selectable_label(false, short(&self.endpoint_title(p), 32))
                            .clicked()
                        {
                            pick = Some(Pick::Port(p));
                        }
                    }
                }
            }
        }
        if !self.links.is_empty() {
            ui.separator();
            self.paths(ui, &filter, &mut pick);
        }
        if let Some(item) = pick {
            self.focus(Some(item));
            self.board.reveal = true;
        }
    }

    fn directory_node(&self, ui: &mut Ui, i: usize) -> bool {
        let n = &self.nodes[i];
        let mut picked = false;
        let depth = std::iter::successors(n.parent, |&j| self.nodes[j].parent)
            .count()
            .min(5);
        ui.horizontal(|ui| {
            ui.add_space(12. * depth as f32);
            if ui
                .selectable_label(false, short(&n.name, 23))
                .on_hover_text(&n.id)
                .clicked()
            {
                picked = true;
            }
            if !n.members.is_empty() {
                ui.weak(units(n.members.len(), "field"));
            } else if self.d2.groups[i] {
                ui.weak("Group");
            } else if !n.name.eq_ignore_ascii_case(&n.key) {
                ui.weak(short(&n.key, 14));
            }
        });
        picked
    }

    fn paths(&self, ui: &mut Ui, filter: &str, pick: &mut Option<Pick>) {
        for (i, link) in self.links.iter().enumerate() {
            let [a, b] = link.ports().map(|p| self.endpoint_title(p));
            let symbol = link.arrow.connection_mark();
            let long = format!("{a} {symbol} {b}  {}", link.label);
            if !filter.is_empty() && !long.to_lowercase().contains(filter) {
                continue;
            }
            let label = format!("{} {symbol} {}", short(&a, 15), short(&b, 15));
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(false, label)
                    .on_hover_text(long)
                    .clicked()
                {
                    *pick = Some(Pick::Link(i));
                }
                if !link.label.is_empty() {
                    ui.weak(short(&link.label, 10));
                }
            });
        }
    }

    fn title_form(&mut self, ui: &mut Ui, p: &AppPalette, locked: bool, current: &str) -> bool {
        if locked {
            self.native.rename_focus = false;
            ui.weak("Edit this formatted or computed label in Source.");
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 80.).clamp(96., 276.);
            let enter = text_field(
                ui,
                &mut self.rename,
                "Label",
                &mut self.native.rename_focus,
                width,
                240,
            );
            let clear =
                self.rename.trim().is_empty() && matches!(self.board.selected, Some(Pick::Link(_)));
            let valid = (clear || edit::valid(&self.rename)) && self.rename.trim() != current;
            action(ui, p, "Apply", valid) || valid && enter
        })
        .inner
    }

    fn node_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let node = &self.nodes[i];
        let id = node.id.clone();
        let mut edit = None;
        if self.title_form(ui, p, node.fixed_label, &node.name.clone()) {
            edit = self.label(s, i, self.rename.trim());
        }
        ui.horizontal_wrapped(|ui| {
            let node = &self.nodes[i];
            let current = Properties::text(s, &node.props.shape);
            let allowed = |key: &str| {
                if matches!(key, "sql_table" | "class") {
                    !self.nodes.iter().any(|n| n.parent == Some(i))
                        && (node.members.is_empty() || key == current)
                } else {
                    node.members.is_empty()
                }
            };
            if self.d2.locked(&node.props.shape) {
                ui.weak("Computed shape");
            } else if let Some(kind) = palette::picker(ui, p, current, allowed)
                && kind != current
            {
                edit = self.reshape(s, i, kind);
            }
            self.board.connect_button(ui, i.into());
            if let Some(line) = self.d2_removal(s, i)
                && ui.add(Destructive.button("Remove", p).compact()).clicked()
            {
                edit = Some(replace(s, line, ""));
            }
        });
        if let Some(parent) = self.parent_picker(ui, i) {
            return self.assign_to(s, i, parent, panel.view);
        }
        if self.nodes[i].table(s) {
            edit = self.member_form(ui, p, s, i, panel.view).or(edit);
        }
        edit = self.node_colors(ui, s, i).or(edit);
        if edit.is_some() && panel.view.field_focus.is_none() {
            panel.view.focus = Some(id);
        }
        if panel.view.docked {
            self.neighbors(ui, i.into());
        }
        edit
    }

    fn parent_picker(&self, ui: &mut Ui, i: usize) -> Option<Option<usize>> {
        let node = &self.nodes[i];
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            ui.monospace(short(&node.id, 20)).on_hover_text(&node.id);
            if !self.d2.groups.iter().any(|v| *v) || self.nodes.iter().any(|n| n.parent == Some(i))
            {
                return;
            }
            let label = |parent: Option<usize>| parent.map_or("Root", |k| &self.nodes[k].name);
            egui::ComboBox::from_id_salt("d2_parent")
                .width(141.)
                .selected_text(format!("In   {}", short(label(node.parent), 14)))
                .show_ui(ui, |ui| {
                    let groups = self
                        .d2
                        .groups
                        .iter()
                        .enumerate()
                        .filter_map(|(j, &group)| (group && i != j).then_some(Some(j)));
                    for parent in std::iter::once(None).chain(groups) {
                        if ui
                            .selectable_label(node.parent == parent, short(label(parent), 30))
                            .clicked()
                            && node.parent != parent
                        {
                            change = Some(parent);
                        }
                    }
                });
        });
        change
    }

    fn edge_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let edge = &self.d2.edges[i];
        let link = &self.links[i];
        let mut edit = None;
        if self.title_form(ui, p, edge.fixed, &link.label.clone()) {
            edit = Some(self.d2.edges[i].label(s, &self.links[i], self.rename.trim()));
        }
        if self.links[i].operator.is_none() {
            ui.weak("Change indexed connections in Source to keep the other links intact.");
        } else if self.d2.edges[i].shared {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Secondary.button("Split chain", p).compact())
                    .clicked()
                {
                    edit = self.split(s, i);
                    if edit.is_none() {
                        self.note = Some(
                            "Split a chain on a line of its own without a trailing comment.".into(),
                        );
                    }
                }
                ui.weak("Shared caption and style");
            });
        }
        edit = self.connection_controls(ui, p, s, i).or(edit);
        if edit.is_some() {
            panel.view.focus = Some(format!("#link{i}"));
        }
        edit
    }

    fn connection_controls(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
    ) -> Option<String> {
        let mut edit = None;
        let edge = &self.d2.edges[i];
        let link = &self.links[i];
        let [a, b] = link.ports();
        let (left, right) = link.arrow.endpoints(a, b);
        let enabled = self.editable_ends(i);
        let labels = match link.arrow {
            Arrow::Forward => ["From", "To"],
            Arrow::Reverse => ["To", "From"],
            Arrow::Line | Arrow::Both => ["End A", "End B"],
        };
        for (side, port) in [left, right].into_iter().enumerate() {
            if let Some(pick) = self.endpoint_picker(ui, port, labels[side], enabled[side]) {
                edit = self.rewire(s, i, side, pick);
            }
        }
        ui.horizontal_wrapped(|ui| {
            let mut arrow = link.arrow;
            ui.add_enabled_ui(link.operator.is_some(), |ui| {
                arrow.choose(ui, "d2_selected_relation");
            });
            if arrow != link.arrow
                && let Some(op) = &link.operator
            {
                edit = Some(replace(s, op.clone(), arrow.token()));
            }
            if !self.d2.locked(&edge.dashed)
                && ui.selectable_label(edge.dashed(s), "Dashed").clicked()
            {
                edit = Some(edge.toggle(s, link));
            }
            if let Some(line) = &link.line
                && ui.add(Destructive.button("Remove", p).compact()).clicked()
            {
                edit = Some(replace(s, line.clone(), ""));
            }
        });
        if !self.d2.locked(&link.props.stroke)
            && let Some(color) = link.props.stroke_picker(ui, s, "Line")
        {
            edit = Some(edge.stroke(s, link, &color));
        }
        edit
    }

    fn endpoint_picker(&self, ui: &mut Ui, port: Port, label: &str, enabled: bool) -> Option<Port> {
        let mut result = None;
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal(|ui| {
                ui.add_sized([55., 20.], egui::Label::new(label));
                let width = (ui.available_width() - 6.).clamp(108., 267.);
                egui::ComboBox::from_id_salt(("d2_end", label))
                    .width(width)
                    .selected_text(short(&self.endpoint_title(port), 28))
                    .show_ui(ui, |ui| {
                        for (node, n) in self.nodes.iter().enumerate() {
                            let options =
                                std::iter::once(None).chain((0..n.members.len()).map(Some));
                            for row in options {
                                let item = Port { node, row };
                                let label = if let Some(i) = row {
                                    format!("    {}", n.members[i].key)
                                } else {
                                    n.name.clone()
                                };
                                if ui
                                    .selectable_label(item == port, short(&label, 32))
                                    .on_hover_text(&self.endpoint(item).id)
                                    .clicked()
                                    && item != port
                                {
                                    result = Some(item);
                                }
                            }
                        }
                    });
            });
        })
        .response
        .on_disabled_hover_text("Split the chain or edit indexed connections in Source");
        result
    }
}
