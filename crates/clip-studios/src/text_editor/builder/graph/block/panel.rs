use super::*;
use crate::text_editor::FILLS;
use canvas::View;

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
        let label = if self.lanes {
            "Add lane"
        } else if self.active.is_some_and(|i| self.areas[i].section.is_some()) {
            "Add subgroup"
        } else {
            "Add group"
        };
        if ui
            .add_enabled(
                self.areas.len() < 32 && valid(&g.name) && (self.lanes || !g.nodes.is_empty()),
                ButtonRole::Secondary.button(label, p).compact(),
            )
            .on_disabled_hover_text(if self.areas.len() >= 32 {
                "Edit larger groups in Source."
            } else if !self.lanes && g.nodes.is_empty() {
                "Create a node before adding a group."
            } else {
                "Enter a name in the field on the left."
            })
            .clicked()
        {
            let (i, text) = self.create(s, &g.name);
            v.focus = Some(format!("#area{i}"));
            // The native engine omits empty containers. Show the new target
            // immediately so nodes can be added or assigned to it.
            v.schematic = true;
            v.matrix = false;
            v.reset();
            return Some(text);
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

    fn list(
        &self,
        ui: &mut Ui,
        nodes: &[Node],
        area: Option<usize>,
        filter: &str,
        indent: f32,
    ) -> Option<Pick> {
        let mut pick = None;
        for (i, node) in nodes.iter().enumerate().filter(|(i, n)| {
            self.owners[*i].area == area
                && (filter.is_empty()
                    || n.name.to_lowercase().contains(filter)
                    || n.id.to_lowercase().contains(filter))
        }) {
            ui.horizontal(|ui| {
                ui.add_space(indent);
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
        filter: &str,
    ) -> Option<Pick> {
        let mut pick = self.list(ui, nodes, None, filter, 0.);
        for (j, a) in self.areas.iter().enumerate() {
            ui.separator();
            let depth = std::iter::successors(a.parent, |&k| self.areas[k].parent)
                .count()
                .min(5);
            let inset = depth as f32 * 12.;
            ui.horizontal(|ui| {
                ui.add_space(inset);
                let label = egui::RichText::new(short(&a.title, 28)).strong();
                if ui
                    .selectable_label(false, label)
                    .on_hover_text(&a.title)
                    .clicked()
                {
                    pick = Some(Pick::from(j + nodes.len()));
                }
            });
            pick = self.list(ui, nodes, Some(j), filter, inset + 12.).or(pick);
        }
        pick
    }

    fn members(&self, ui: &mut Ui, nodes: &[Node], i: usize) -> Option<Pick> {
        let mut pick = None;
        let mut area_link = |ui: &mut Ui, j: usize, label: &str| {
            let title = &self.areas[j].title;
            if ui
                .selectable_label(false, format!("{label}    {}", short(title, 24)))
                .on_hover_text(title)
                .clicked()
            {
                pick = Some(Pick::from(nodes.len() + j));
            }
        };
        if let Some(j) = self.areas[i].parent {
            area_link(ui, j, "Parent");
        }
        ui.strong("Members");
        for (j, area) in self.areas.iter().enumerate() {
            if area.parent == Some(i) {
                area_link(ui, j, "Group");
            }
        }
        if self.member_count(i) == 0 {
            ui.weak(if self.lanes {
                "Empty lanes appear in Artwork once they have a task."
            } else {
                "This group is empty."
            });
        }
        self.list(ui, nodes, Some(i), "", 12.).or(pick)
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
            ..
        } = panel;
        let title = self.regions.as_ref()?.areas[i].title.clone();
        let rename = self.title_form(ui, p, false, &title);
        let m = self.regions.as_ref()?;
        let a = &m.areas[i];
        let mut selected = Some(i);
        let mut edit = rename.then(|| m.set(s, i, "label", self.rename.trim()));
        let style = a.section.and_then(|k| m.doc.property(s, k, "shape"));
        let outline = Properties::text(s, &style).eq_ignore_ascii_case("line");
        if !m.lanes {
            ui.horizontal(|ui| {
                ui.label("Group");
                let mut line = outline;
                ui.selectable_value(&mut line, false, "Filled");
                ui.selectable_value(&mut line, true, "Outline");
                if line != outline {
                    edit = Some(m.set(s, i, "shape", if line { "line" } else { "box" }));
                }
            });
        }
        let channel = if outline { "Line" } else { "Fill" };
        if let Some(color) =
            drawing::paint_picker(ui, channel, Properties::text(s, &a.color), FILLS)
        {
            edit = Some(m.set(s, i, "color", &color));
        }
        edit = m.order(ui, p, s, i, &mut selected).or(edit);
        ui.separator();
        let pick = m.members(ui, &self.nodes, i);
        ui.small("Add here or use Assign to drag a node into this area.");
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
