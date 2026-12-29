//! C4-specific controls. The diagram, matrix and side panel use the
//! same node identities, selection and revision as the other architectures.
use super::*;
use mermaid::Native;

pub(super) fn family(kind: &str) -> usize {
    if kind.ends_with("_Boundary") {
        0
    } else if mermaid::scope(kind) {
        1
    } else if kind.starts_with("Person") {
        2
    } else if kind.starts_with("System") {
        3
    } else if kind.starts_with("Container") {
        4
    } else {
        5
    }
}

/// Present the external counterpart alongside each role instead of
/// burying it below a long scrolling list.
pub(super) fn palette(ui: &mut Ui, types: &[&'static str], selected: &mut &'static str) {
    let mut groups = types.iter().copied().filter(|name| mermaid::scope(name));
    let internal = types
        .iter()
        .copied()
        .filter(|name| !mermaid::scope(name) && !name.ends_with("_Ext"));
    egui::Grid::new("c4_types")
        .num_columns(3)
        .spacing(vec2(8., 3.))
        .show(ui, |ui| {
            for title in ["Element", "External", "Boundary or node"] {
                ui.strong(title);
            }
            ui.end_row();
            for kind in internal {
                let other = types
                    .iter()
                    .copied()
                    .find(|name| name.strip_suffix("_Ext") == Some(kind));
                for entry in [Some(kind), other, groups.next()] {
                    if let Some(name) = entry {
                        ui.selectable_value(selected, name, friendly(name));
                    } else {
                        ui.label("");
                    }
                }
                ui.end_row();
            }
        });
}

impl Native {
    pub(super) fn heading(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut level = self.level;
        ui.label("View");
        egui::ComboBox::from_id_salt("c4_level")
            .selected_text(&level[2..])
            .width(108.)
            .show_ui(ui, |ui| {
                for key in mermaid::LEVELS {
                    ui.selectable_value(&mut level, key, &key[2..]);
                }
            })
            .response
            .on_hover_text("Change the C4 view. Dynamic numbers the relationships.");
        if level != self.level {
            let (_, line) = mermaid_header(s)?;
            let start = line.start + s[line.clone()].rfind(self.level)?;
            return Some(replace(s, start..start + self.level.len(), level));
        }
        self.title.show(ui, s, p, 16)
    }

    pub(super) fn properties(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        item: &Element,
        palette: &[&str],
    ) -> Option<String> {
        let s = panel.source;
        let mut next = item.kind.as_str();
        let mut style = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if item.kind == "Boundary" {
                ui.strong("Boundary");
            } else {
                egui::ComboBox::from_id_salt("c4_shape")
                    .width(136.)
                    .selected_text(friendly(&item.kind))
                    .show_ui(ui, |ui| {
                        for &kind in palette
                            .iter()
                            .filter(|kind| family(kind) == family(&item.kind))
                        {
                            ui.selectable_value(&mut next, kind, friendly(kind));
                        }
                    });
            }
            style = self
                .output
                .menu(ui, s, panel.palette, Target::Element(item.key()));
            panel.line(ui, item.header.clone());
        });
        if style.is_some() {
            panel.view.focus = Some(item.key());
            return style;
        }
        let current = item.id.as_deref()?;
        if next != item.kind {
            panel.view.focus = Some(current.into());
            let start = item.header.start;
            return Some(replace(s, start..start + item.kind.len(), next));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Alias");
            let enter = text_field(ui, &mut self.alias, "Identifier", &mut false, 168., 52);
            let enabled = self.alias != current && self.alias_problem().is_none();
            if action(ui, panel.palette, "Rename", enabled) || enter && enabled {
                panel.view.focus = Some(self.alias.clone());
                return self.rename(s, current);
            }
            if current != self.alias
                && let Some(msg) = self.alias_problem()
            {
                ui.colored_label(ui.visuals().warn_fg_color, msg);
            }
            None
        })
        .inner
    }
}

impl Diagram {
    pub(super) fn color_cards(&mut self, s: &str, p: &AppPalette) {
        let palette = std::array::from_fn(|i| drawing::series(p, i));
        if self.inks == Some(palette) {
            return;
        }
        self.inks = Some(palette);
        for (i, n) in self.elements.iter().enumerate() {
            self.board
                .node_feedback(i, n.card(s).detail, Some(n.ink(p)));
        }
    }

    pub(super) fn move_card(
        &mut self,
        s: &str,
        view: &mut View,
        i: usize,
        parent: Option<usize>,
    ) -> Option<String> {
        self.select(s, Some(i.into()));
        if self.elements[i].parent == parent {
            return None;
        }
        self.draft.parent = parent;
        match self.move_to(s, i) {
            Ok(proposal) => {
                view.focus = Some(self.elements[i].key());
                Some(proposal)
            }
            Err(msg) => {
                self.note = Some(msg.into());
                self.draft.parent = self.elements[i].parent;
                None
            }
        }
    }

    fn pick_endpoint(&mut self, ui: &mut Ui, k: usize) {
        egui::ComboBox::from_id_salt(("c4_endpoint", k))
            .width(103.)
            .selected_text(short(&self.elements[self.ends[k]].name, 11))
            .show_ui(ui, |ui| {
                let filter = &mut self.draft.endpoint_filter[k];
                if self.elements.len() > 8 {
                    field(ui, filter, "Find by name or alias", 172.);
                }
                let find = filter.to_lowercase();
                for (j, node) in self.elements.iter().enumerate() {
                    if self.addressable(j) && node.matches(&find) {
                        let label =
                            format!("{}   ·   {}", short(&node.name, 20), short(&node.key(), 18));
                        ui.selectable_value(&mut self.ends[k], j, label);
                    }
                }
            });
    }

    pub(super) fn endpoints(
        &mut self,
        ui: &mut Ui,
        panel: &mut Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let link = &self.links[i];
        let original = [link.from, link.to];
        let direction = link.direction(panel.source, false);
        let changed = ui
            .horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for k in 0..2 {
                    if k == 1 {
                        ui.label(direction);
                    }
                    self.pick_endpoint(ui, k);
                }
                action(ui, panel.palette, "Retarget", self.ends != original)
            })
            .inner;
        if !changed {
            return None;
        }
        self.retarget(panel.source, panel.view, i)
    }

    pub(super) fn retarget(&mut self, s: &str, view: &mut View, i: usize) -> Option<String> {
        let link = &self.links[i];
        if self.ends == [link.from, link.to] {
            return None;
        }
        let result = self.redirect(s, i, self.ends);
        if result.is_some() {
            view.focus = Some(format!("#{i}"));
        }
        if result.is_none() {
            self.note = Some(
                "Choose two different elements without an existing relationship in this direction."
                    .into(),
            );
        }
        result
    }

    pub(super) fn steps(&self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        if !self.native.as_ref()?.dynamic() {
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Step {} of {}", i + 1, self.links.len()));
            for (label, to) in [
                ("Earlier", i.checked_sub(1)),
                ("Later", (i + 1 < self.links.len()).then_some(i + 1)),
            ] {
                let lines = to.and_then(|j| self.step_lines(panel.source, i, j));
                if ui
                    .add_enabled(
                        lines.is_some(),
                        ButtonRole::Secondary.button(label, panel.palette).compact(),
                    )
                    .on_disabled_hover_text("Steps can move beside other relationships in the same boundary. Keep styling next to its step or after all steps.")
                    .clicked()
                {
                    let j = to?;
                    let edit = swap(panel.source, lines?);
                    panel.view.focus = Some(format!("#{j}"));
                    return Some(edit);
                }
            }
            None
        })
        .inner
    }
}
