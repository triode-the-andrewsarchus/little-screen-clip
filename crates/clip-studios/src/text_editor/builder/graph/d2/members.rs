//! D2 uses ordinary dotted keys for both containers and table columns.
//! Classify them after parsing so a shape declared after a link works too.
use super::super::surface::commit_label;
use super::*;
use clip_ui::buttons::ButtonRole;

impl Node {
    pub(in crate::text_editor::builder::graph) fn table(&self, s: &str) -> bool {
        matches!(
            Properties::text(s, &self.props.shape),
            "sql_table" | "class"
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
        for link in &mut self.links {
            let (a, b) = (ports[link.from], ports[link.to]);
            link.from = a.node;
            link.to = b.node;
            link.rows = [a.row, b.row];
        }
        Ok(())
    }

    pub(super) fn new_field(&self, s: &str, i: usize) -> Option<String> {
        let parent = &self.nodes[i];
        let name = self.d2.field_name.trim();
        let kind = self.d2.field_type.trim();
        if !simple_identifier(name)
            || !plain(kind)
            || parent
                .members
                .iter()
                .any(|n| n.key.eq_ignore_ascii_case(name))
        {
            return None;
        }
        Some(insert(
            s,
            self.end,
            &format!("{}.\"{name}\": \"{kind}\"", parent.id),
        ))
    }

    pub(in crate::text_editor::builder::graph) fn member_form(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        view: &mut View,
    ) -> Option<String> {
        ui.separator();
        let mut result = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.d2.field_name, "New field", 115.);
            field(ui, &mut self.d2.field_type, "Type", 83.);
            let next = self.new_field(s, i);
            if ui
                .add_enabled(
                    next.is_some(),
                    ButtonRole::Secondary.button("Add field", p).compact(),
                )
                .on_disabled_hover_text("Enter an unused identifier and its type")
                .clicked()
            {
                view.field_focus = Some(Port {
                    node: i,
                    row: Some(self.nodes[i].members.len()),
                });
                result = next;
            }
        });
        ui.small("Select a field to change its type or drag between two fields to connect them.");
        result
    }

    pub(in crate::text_editor::builder::graph) fn member_panel(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        port: Port,
        reveal: &mut Option<Range<usize>>,
    ) -> Option<String> {
        let item = &self.nodes[port.node].members[port.row?];
        ui.strong(format!("{}.{}", self.nodes[port.node].name, item.key));
        let mut edit = None;
        if !item.fixed_label {
            ui.horizontal_wrapped(|ui| {
                ui.label("Type");
                let current = if item.span.is_some() {
                    item.name.as_str()
                } else {
                    ""
                };
                if commit_label(ui, p, &mut self.rename, current) {
                    edit = item.d2_label(s, self.rename.trim());
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            if !item.constraint.is_empty() {
                ui.monospace(&item.constraint);
            }
            self.board.connect_button(ui, port);
            if let Some(r) = &item.line {
                show_source(ui, p, s, r.clone(), reveal);
            }
        });
        edit
    }
}
