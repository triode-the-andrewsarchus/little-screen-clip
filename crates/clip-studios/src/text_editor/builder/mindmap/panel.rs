use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Tree {
    fn cancel(&mut self) {
        self.drag = None
    }
    fn selected(&self) -> Option<Pick> {
        Some(Pick::from(self.selected))
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(index) = view.take_index(self.topics.len()) {
            self.select(index);
            self.reveal = true;
        }
        ui.add_space(6.);
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.name, "New topic", 164.);
            let valid = plain(&self.name) && self.topics.len() < 256;
            if action(ui, p, "Add child", valid) {
                edit = Some(self.add(s, view, false));
            }
            if ui
                .add_enabled(
                    valid && self.selected != 0,
                    Secondary.button("Add sibling", p).compact(),
                )
                .clicked()
            {
                edit = Some(self.add(s, view, true));
            }
            let folded = self.topics.iter().any(|n| n.folded);
            if ui
                .add_enabled(folded, Secondary.button("Expand all", p).compact())
                .clicked()
            {
                for topic in &mut self.topics {
                    topic.folded = false;
                }
                view.reset();
            }
            view.controls(ui, p);
        });
        ui.add_space(4.);
        edit = self.canvas(ui, s, p, view).or(edit);
        if let Some(e) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        } else {
            ui.small(
                "Drag a branch onto a new parent · Double-click to fold or expand · Scroll to zoom",
            );
        }
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let i = self.selected;
        let topic = &self.topics[i];
        ui.horizontal_wrapped(|ui| {
            ui.strong(if i == 0 { "Root" } else { "Topic" });
            if !topic.id.is_empty() {
                ui.monospace(short(&topic.id, 14));
            }
            panel.line(ui, topic.body.clone());
        });
        if let Some(text) = topic.text.clone() {
            if panel.rename(ui, &mut self.rename, &topic.name) {
                panel.view.focus = Some(i.to_string());
                return Some(replace(panel.source, text, self.rename.trim()));
            }
            if let Some(form) = Self::shapes(ui, topic) {
                panel.view.focus = Some(i.to_string());
                return Some(self.reshape(panel.source, form));
            }
        } else {
            ui.small("Edit rich topic text in Source.");
        }
        let edit = self.branch_controls(ui, panel);
        ui.separator();
        self.outline(ui);
        edit
    }
}

impl Tree {
    fn shapes(ui: &mut Ui, topic: &Topic) -> Option<usize> {
        let mut form = None;
        ui.horizontal_wrapped(|ui| {
            for (i, (name, ..)) in FORMS.iter().enumerate() {
                if i == 0 && !topic.id.is_empty() {
                    continue;
                }
                if ui.selectable_label(topic.form == i, *name).clicked() && i != topic.form {
                    form = Some(i);
                }
            }
        });
        form
    }
    pub(super) fn fold(&mut self, i: usize) {
        if !self.topics[i].children.is_empty() {
            self.topics[i].folded = !self.topics[i].folded;
        }
    }
    pub(super) fn move_to(
        &mut self,
        s: &str,
        i: usize,
        to: usize,
        view: &mut View,
    ) -> Option<String> {
        match self.graft(s, i, to, view) {
            Ok(draft) => Some(draft),
            Err(e) => {
                self.note = Some(e.into());
                None
            }
        }
    }
    fn branch_controls(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let i = self.selected;
        let p = panel.palette;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let topic = &self.topics[i];
            if !topic.children.is_empty() {
                let label = if topic.folded { "Expand" } else { "Fold" };
                if ui.add(Secondary.button(label, p).compact()).clicked() {
                    self.fold(i);
                    panel.view.reset();
                }
            }
            for (label, later) in [("Earlier", false), ("Later", true)] {
                let Some(j) = self.neighbor(later) else {
                    continue;
                };
                if ui.add(Secondary.button(label, p).compact()).clicked() {
                    edit = Some(self.reorder(panel.source, panel.view, j));
                }
            }
            if i != 0
                && self.topics[i].children.is_empty()
                && ui.add(Destructive.button("Remove", p).compact()).clicked()
            {
                panel.view.focus = self.topics[i].parent.map(|j| j.to_string());
                edit = Some(replace(panel.source, self.topics[i].branch.clone(), ""));
            }
        });
        if let Some(to) = self.parent_choice(ui) {
            edit = self.move_to(panel.source, i, to, panel.view)
        }
        edit
    }

    fn parent_choice(&self, ui: &mut Ui) -> Option<usize> {
        let i = self.selected;
        let parent = self.topics[i].parent?;
        let mut dest = parent;
        ui.horizontal_wrapped(|ui| {
            ui.label("Parent");
            egui::ComboBox::from_id_salt("map_parent")
                .selected_text(short(&self.topics[parent].name, 19))
                .show_ui(ui, |ui| {
                    for (j, n) in self.topics.iter().enumerate() {
                        if j == parent || self.target(i, j).is_ok() {
                            ui.selectable_value(&mut dest, j, short(&n.name, 28));
                        }
                    }
                });
        });
        (dest != parent).then_some(dest)
    }
    fn outline(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Outline");
            ui.small(units(self.topics.len(), "topic"));
        });
        let mut selected = None;
        let mut depths = vec![0usize; self.topics.len()];
        for (i, t) in self.topics.iter().enumerate() {
            if let Some(j) = t.parent {
                depths[i] = depths[j] + 1
            }
            ui.horizontal(|ui| {
                ui.add_space(13. * depths[i].min(6) as f32);
                if ui
                    .selectable_label(self.selected == i, short(&t.name, 26))
                    .clicked()
                {
                    selected = Some(i)
                }
                if !t.children.is_empty() {
                    ui.weak(t.children.len().to_string());
                }
            });
        }
        if let Some(i) = selected {
            self.select(i);
            self.reveal = true;
        }
    }
}
