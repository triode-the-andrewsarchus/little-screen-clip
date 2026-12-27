use super::*;
use crate::text_editor::FILLS;
use canvas::View;
use clip_ui::buttons::toggle;

impl Regions {
    pub(in crate::text_editor::builder::graph) fn lookup(&self, id: &str) -> Option<Pick> {
        let i: usize = id.strip_prefix("#area")?.parse().ok()?;
        self.areas.get(i).map(|_| Pick::from(i + self.owners.len()))
    }

    pub(in crate::text_editor::builder::graph) fn focus(&mut self, port: Port) -> Option<String> {
        let i = port.node.checked_sub(self.owners.len())?;
        self.active = Some(i);
        Some(self.areas[i].title.clone())
    }

    pub(in crate::text_editor::builder::graph) fn header(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        g: &Graph,
        v: &mut View,
    ) -> Option<String> {
        let label = if self.lanes { "Add lane" } else { "Add group" };
        if ui
            .add_enabled(
                self.areas.len() < 32 && plain(&g.name),
                ButtonRole::Secondary.button(label, p).compact(),
            )
            .on_disabled_hover_text("Enter a name in the field on the left")
            .clicked()
        {
            let (i, text) = self.create(s, &g.name);
            v.focus = Some(format!("#area{i}"));
            return Some(text);
        }
        if !self.areas.is_empty() && !v.matrix {
            toggle(ui, &mut v.moving, "Assign")
                .on_hover_text("Drag a node anywhere inside its new group or lane");
        }
        None
    }

    pub(in crate::text_editor::builder::graph) fn assignment(
        &self,
        ui: &mut Ui,
        i: usize,
    ) -> Option<Option<usize>> {
        if self.areas.is_empty() {
            return None;
        }
        let owner = &self.owners[i];
        let name = if self.lanes { "Lane" } else { "Group" };
        let default = if self.lanes { "Automatic" } else { "Ungrouped" };
        let label = owner.area.map_or(default, |n| &self.areas[n].title);
        let inferred = matches!(owner.origin, Origin::Inferred);
        if matches!(owner.origin, Origin::Shared) {
            ui.label(format!("{name}    {}", short(label, 20)));
            ui.weak("Use Source to split this shared statement.");
            return None;
        }
        let attr = matches!(owner.origin, Origin::Attribute(_));
        let mut chosen = (!inferred).then_some(owner.area).flatten();
        let before = chosen;
        egui::ComboBox::from_id_salt("node_membership")
            .width(184.)
            .selected_text(format!("{name}    {}", short(label, 18)))
            .show_ui(ui, |ui| {
                if !attr {
                    ui.selectable_value(&mut chosen, None, default);
                }
                for (j, a) in self.areas.iter().enumerate() {
                    if !attr || !a.key.is_empty() {
                        ui.selectable_value(&mut chosen, Some(j), short(&a.title, 32));
                    }
                }
            });
        if inferred && self.lanes {
            ui.weak("Automatic placement");
        }
        (chosen != before).then_some(chosen)
    }

    fn list(&self, ui: &mut Ui, nodes: &[Node], area: Option<usize>) -> Option<Pick> {
        let mut pick = None;
        for (i, node) in nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| self.owners[*i].area == area)
        {
            ui.horizontal(|ui| {
                if area.is_some() {
                    ui.add_space(12.);
                }
                if ui.selectable_label(false, short(&node.name, 26)).clicked() {
                    pick = Some(Pick::from(i));
                }
                if !node.id.eq_ignore_ascii_case(&node.name) {
                    ui.weak(short(&node.id, 12));
                }
            });
        }
        pick
    }

    pub(in crate::text_editor::builder::graph) fn outline(
        &self,
        ui: &mut Ui,
        nodes: &[Node],
    ) -> Option<Pick> {
        let mut pick = self.list(ui, nodes, None);
        for (j, a) in self.areas.iter().enumerate() {
            ui.separator();
            if ui
                .selectable_label(false, egui::RichText::new(short(&a.title, 28)).strong())
                .clicked()
            {
                pick = Some(Pick::from(j + nodes.len()));
            }
            pick = self.list(ui, nodes, Some(j)).or(pick);
        }
        pick
    }

    fn order(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        s: &str,
        i: usize,
        focus: &mut Option<usize>,
    ) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            for (step, title) in [(-1, "Earlier"), (1, "Later")] {
                let other = self.sibling(i, step);
                if ui
                    .add_enabled(
                        other.is_some(),
                        ButtonRole::Secondary.button(title, p).compact(),
                    )
                    .clicked()
                    && let Some(j) = other
                {
                    edit = Some(self.exchange(s, i, j));
                    *focus = Some(if j < i {
                        j
                    } else {
                        // Nested sections move with their parent.
                        let selected = self.doc.sections[self.areas[i].section.unwrap()].span();
                        let other = self.doc.sections[self.areas[j].section.unwrap()].span();
                        let count = |r: &Range<usize>| {
                            self.doc
                                .sections
                                .iter()
                                .filter(|sec| r.contains(&sec.heading.span.start))
                                .count()
                        };
                        j + count(&other) - count(&selected)
                    });
                }
            }
            if let Some(span) = self.empty(s, i)
                && ui
                    .add(ButtonRole::Destructive.button("Remove", p).compact())
                    .clicked()
            {
                edit = Some(replace(s, span, ""));
                *focus = None;
            }
        });
        edit
    }
}

impl Graph {
    pub(in crate::text_editor::builder::graph) fn area_edit(
        &mut self,
        ui: &mut Ui,
        i: usize,
        panel: drawing::Inspector<'_>,
    ) -> Option<String> {
        let drawing::Inspector {
            palette: p,
            source: s,
            view,
            reveal,
        } = panel;
        let m = self.regions.as_ref()?;
        let a = &m.areas[i];
        let mut selected = Some(i);
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(if m.lanes { "Lane" } else { "Group" });
            if !a.key.is_empty() {
                ui.monospace(short(&a.key, 16));
            }
            if let Some(k) = a.section {
                show_source(ui, p, s, m.doc.sections[k].heading.span.clone(), reveal);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if surface::commit_label(ui, p, &mut self.rename, &a.title) {
                edit = Some(m.set(s, i, "label", self.rename.trim()));
            }
        });
        if let Some(color) = drawing::paint_picker(ui, "Fill", Properties::text(s, &a.color), FILLS)
        {
            edit = Some(m.set(s, i, "color", &color));
        }
        edit = m.order(ui, p, s, i, &mut selected).or(edit);
        ui.separator();
        ui.strong("Members");
        let pick = m.list(ui, &self.nodes, Some(i));
        if !m.owners.iter().any(|o| o.area == Some(i)) {
            ui.weak(if m.lanes {
                "Empty lanes appear in Rendered once they have a task."
            } else {
                "This group is empty."
            });
        }
        ui.small("Add a node here or drag an existing node to this heading.");
        if let Some(pick) = pick {
            self.focus(Some(pick));
            self.board.reveal = true;
        }
        if edit.is_some() {
            view.focus = selected.map(|n| format!("#area{n}"));
        }
        edit
    }

    pub(in crate::text_editor::builder::graph) fn assign(
        &mut self,
        s: &str,
        i: usize,
        target: Option<usize>,
    ) -> Option<String> {
        let m = self.regions.as_ref()?;
        match m.move_to(s, &self.nodes[i].id, i, target) {
            Ok(text) => Some(text),
            Err(message) => {
                self.note = Some(message.to_owned());
                None
            }
        }
    }
}
