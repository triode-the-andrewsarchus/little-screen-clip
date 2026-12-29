//! D2 uses ordinary dotted keys for both containers and table columns.
//! Classify them after parsing so a shape declared after a link works too.
use super::*;
use clip_ui::buttons::ButtonRole;

impl Node {
    pub(in crate::text_editor::builder::graph) fn table(&self, s: &str) -> bool {
        matches!(
            Properties::text(s, &self.props.shape),
            "sql_table" | "sql-table" | "class"
        )
    }

    pub(in crate::text_editor::builder::graph) fn row(&self) -> (String, String) {
        let name = match self.constraint.as_str() {
            "primary_key" => format!("PK  {}", self.key),
            "foreign_key" => format!("FK  {}", self.key),
            "unique" => format!("UQ  {}", self.key),
            _ => self.key.clone(),
        };
        let value = if self.span.is_some() {
            self.name.clone()
        } else {
            String::new()
        };
        (name, value)
    }
}

impl Graph {
    pub(super) fn fold_members(&mut self, s: &str) -> Result<(), String> {
        let mut ports: Vec<Port> = Vec::with_capacity(self.nodes.len());
        for mut item in std::mem::take(&mut self.nodes) {
            // resolve() creates parents before their children, even for
            // paths first mentioned in a relationship.
            if let Some(old) = item.parent {
                let Port { node, row } = ports[old];
                if row.is_some() {
                    return Err("Open Source for nested class or column definitions.".into());
                }
                item.parent = Some(node);
                let parent = &mut self.nodes[node];
                if parent.table(s) {
                    ports.push(Port {
                        node,
                        row: Some(parent.members.len()),
                    });
                    parent.members.push(item);
                    continue;
                }
            }
            ports.push(self.nodes.len().into());
            self.nodes.push(item);
        }
        self.d2.index_ports(&ports);
        for link in &mut self.links {
            let (a, b) = (ports[link.from], ports[link.to]);
            link.from = a.node;
            link.to = b.node;
            link.rows = [a.row, b.row];
        }
        Ok(())
    }

    fn field_ready(&self, i: usize) -> bool {
        let parent = &self.nodes[i];
        let name = self.d2.field_name.trim();
        let kind = self.d2.field_type.trim();
        paths::member_name(name)
            && edit::valid(kind)
            && !parent
                .members
                .iter()
                .any(|n| n.key.eq_ignore_ascii_case(name))
    }

    pub(super) fn new_field(&self, s: &str, i: usize) -> Option<String> {
        if !self.field_ready(i) {
            return None;
        }
        let parent = &self.nodes[i];
        let name = self.d2.field_name.trim();
        let kind = self.d2.field_type.trim();
        Some(insert(
            s,
            self.end,
            &format!("{}.{}: {}", parent.id, quoted_text(name), quoted_text(kind)),
        ))
    }

    pub(super) fn member_form(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        view: &mut View,
    ) -> Option<String> {
        ui.separator();
        let mut added = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            field(ui, &mut self.d2.field_name, "New field", 112.);
            let enter = text_field(ui, &mut self.d2.field_type, "Type", &mut false, 84., 96);
            let valid = self.field_ready(i);
            if ui
                .add_enabled(
                    valid,
                    ButtonRole::Secondary.button("Add field", p).compact(),
                )
                .on_disabled_hover_text("Enter an unused name and its type")
                .clicked()
                || enter && valid
            {
                view.field_focus = Some(Port {
                    node: i,
                    row: Some(self.nodes[i].members.len()),
                });
                added = self.new_field(s, i);
            }
        });
        if self.nodes[i].members.is_empty() {
            ui.small("Add a field, then drag between rows to connect them.");
        }
        let mut pick = None;
        for (row, member) in self.nodes[i].members.iter().enumerate() {
            let (name, ty) = member.row();
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(false, short(&name, 25))
                    .on_hover_text(&member.id)
                    .clicked()
                {
                    pick = Some(Port {
                        node: i,
                        row: Some(row),
                    });
                }
                ui.weak(short(&ty, 18));
            });
        }
        if let Some(port) = pick {
            self.focus(Some(Pick::Port(port)));
            self.board.reveal = true;
        }
        added
    }

    pub(super) fn edit_member(&self, s: &str, port: Port, name: &str, ty: &str) -> Option<String> {
        let item = self.endpoint(port);
        let mut changes = if name != item.key {
            self.rename_member(s, port, name)?
        } else {
            Vec::new()
        };
        let current = if item.span.is_some() { &item.name } else { "" };
        if ty != current {
            if !edit::valid(ty) || item.fixed_label {
                return None;
            }
            if let Some(at) = &item.span {
                changes.push((at.clone(), edit::literal(s, at, ty)));
            } else {
                let field = format!(
                    "{}.{}.label: {}",
                    self.nodes[port.node].id,
                    quoted_text(name),
                    quoted_text(ty)
                );
                let draft = patches(s, changes);
                return Some(insert(&draft, draft.len(), &field));
            }
        }
        (!changes.is_empty()).then(|| patches(s, changes))
    }

    pub(super) fn member_panel(
        &mut self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        port: Port,
    ) -> Option<String> {
        let p = panel.palette;
        let s = panel.source;
        let row = port.row?;
        let mut enter = false;
        let locked = self.endpoint(port).fixed_label;
        if ui
            .link(short(&self.nodes[port.node].name, 28))
            .on_hover_text("Select the owner")
            .clicked()
        {
            self.focus(Some(Pick::from(port.node)));
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Name");
            enter = text_field(ui, &mut self.d2.member_key, "Name", &mut false, 204., 128);
        });
        if locked {
            ui.weak("Change the computed type in Source.");
            self.native.rename_focus = false;
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label("Type   ");
                enter |= text_field(
                    ui,
                    &mut self.rename,
                    "Type",
                    &mut self.native.rename_focus,
                    204.,
                    144,
                );
            });
        }
        let accept = ui
            .horizontal_wrapped(|ui| {
                self.board.connect_button(ui, port);
                let field = &self.nodes[port.node].members[row];
                let current = if field.span.is_some() {
                    &field.name
                } else {
                    ""
                };
                let changed =
                    self.d2.member_key.trim() != field.key || self.rename.trim() != current;
                action(ui, p, "Apply", changed) || changed && enter
            })
            .inner;
        if accept {
            let next = self.edit_member(s, port, self.d2.member_key.trim(), self.rename.trim());
            if next.is_none() {
                self.note = Some(
                    "Check the field name, spelling and type. Indirect references require Source."
                        .into(),
                );
            }
            panel.view.field_focus = next.as_ref().map(|_| port);
            return next;
        }
        if let Some(next) = self.constraint_buttons(ui, s, port) {
            panel.view.field_focus = Some(port);
            return Some(next);
        }
        let edit = self.row_actions(ui, panel, port);
        if panel.view.docked {
            self.neighbors(ui, port);
        }
        edit
    }

    pub(super) fn constraint(&self, s: &str, port: Port, key: &str) -> Option<String> {
        let item = self.endpoint(port);
        port.row?;
        let shape = Properties::text(s, &self.nodes[port.node].props.shape);
        let key = match shape {
            "sql-table" => key.replace('_', "-"),
            "sql_table" => key.to_owned(),
            _ => return None,
        };
        match self.d2.constraints.get(&item.id) {
            Some(None) => None,
            Some(Some(span)) => Some(replace(s, span.clone(), &key)),
            None => Some(insert(
                s,
                self.end,
                &format!("{}.constraint: {key}", item.id),
            )),
        }
    }

    fn constraint_buttons(&self, ui: &mut Ui, s: &str, port: Port) -> Option<String> {
        if !matches!(
            Properties::text(s, &self.nodes[port.node].props.shape),
            "sql_table" | "sql-table"
        ) {
            return None;
        }
        let item = self.endpoint(port);
        if matches!(self.d2.constraints.get(&item.id), Some(None)) {
            ui.weak("Edit compound constraints in Source.");
            return None;
        }
        let value = if item.constraint.is_empty() {
            "null"
        } else {
            item.constraint.as_str()
        };
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            for (label, key) in [
                ("None", "null"),
                ("Primary", "primary_key"),
                ("Foreign", "foreign_key"),
                ("Unique", "unique"),
            ] {
                if ui.selectable_label(key == value, label).clicked() && key != value {
                    next = self.constraint(s, port, key);
                }
            }
        });
        next
    }

    pub(super) fn adjacent_rows(
        &self,
        s: &str,
        port: Port,
        delta: isize,
    ) -> Option<[Range<usize>; 2]> {
        let table = &self.nodes[port.node];
        let i = port.row?;
        let j = i.checked_add_signed(delta)?;
        let a = table.members.get(i.min(j))?;
        let b = table.members.get(i.max(j))?;
        if Properties::text(s, &table.props.shape) == "class"
            && a.key.contains('(') != b.key.contains('(')
        {
            return None;
        }
        let first = standalone(s, a.line.as_ref()?)?;
        let second = standalone(s, b.line.as_ref()?)?;
        (first.end == second.start).then_some([first, second])
    }

    fn row_actions(
        &self,
        ui: &mut Ui,
        panel: &mut drawing::Inspector<'_>,
        port: Port,
    ) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let p = panel.palette;
            let s = panel.source;
            for (delta, label) in [(-1, "Up"), (1, "Down")] {
                let pair = self.adjacent_rows(s, port, delta);
                if ui
                    .add_enabled(
                        pair.is_some(),
                        ButtonRole::Secondary.button(label, p).compact(),
                    )
                    .on_disabled_hover_text("Reorder adjacent field declarations on separate lines")
                    .clicked()
                    && let Some(ranges) = pair
                {
                    panel.view.field_focus = Some(Port {
                        node: port.node,
                        row: port.row.and_then(|i| i.checked_add_signed(delta)),
                    });
                    edit = Some(swap(s, ranges));
                }
            }
            let line = self.removable_d2(s, port);
            if ui
                .add_enabled(
                    line.is_some(),
                    ButtonRole::Destructive.button("Remove field", p).compact(),
                )
                .on_disabled_hover_text(
                    "Remove references first. The field needs a line of its own.",
                )
                .clicked()
                && let Some(line) = line
            {
                panel.view.focus = Some(self.nodes[port.node].id.clone());
                edit = Some(replace(s, line, ""));
            }
        });
        edit
    }
}
