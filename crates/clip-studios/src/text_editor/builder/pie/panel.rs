use super::*;
use clip_ui::buttons::ButtonRole::{Destructive, Secondary};

impl Surface for Pie {
    fn cancel(&mut self) {
        self.drag = None;
        self.live = None;
    }
    fn selected(&self) -> Option<Pick> {
        self.selected.map(Pick::from)
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
        }
        if let Some(i) = view.take_index(self.sections.len()) {
            self.select(i);
        }
        let mut edit = None;
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            if !self.title.is_empty() {
                ui.strong(short(&self.title, 26));
            }
            field(ui, &mut self.new_label, "Slice name", 139.);
            field(ui, &mut self.new_value, "Value", 71.);
            let valid = self.valid_label(&self.new_label)
                && amount(&self.new_value).is_some()
                && self.sections.len() < 128;
            if action(ui, p, "Add slice", valid) {
                edit = Some(self.append(s));
                view.focus = Some(self.sections.len().to_string());
            }
            if ui
                .selectable_label(!self.toggle.is_empty(), "Show values")
                .on_hover_text("Include amounts in the rendered legend")
                .clicked()
            {
                edit = Some(self.show_values(s));
                view.focus = self.selected.map(|i| i.to_string());
            }
        });
        ui.add_space(4.);
        edit = self.wheel(ui, s, p, view).or(edit);
        if !self.new_label.is_empty() && !self.valid_label(&self.new_label) {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "Use a unique plain-text slice name.",
            );
        } else {
            ui.small("Drag a divider to redistribute a fixed total · Drag a value bar to change the total");
        }
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let i = self.selected?;
        let entry = &self.sections[i];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Slice");
            ui.label(short(&entry.name, 19));
            panel.line(ui, entry.label.clone());
        });
        if panel.rename(ui, &mut self.rename, &entry.name) {
            if self.valid_label(&self.rename) {
                edit = Some(replace(
                    panel.source,
                    entry.label.clone(),
                    self.rename.trim(),
                ));
            } else {
                ui.colored_label(ui.visuals().warn_fg_color, "That label is already in use.");
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("Amount");
            field(ui, &mut self.number, "Value", 91.);
            if action(
                ui,
                panel.palette,
                "Set",
                amount(&self.number).is_some_and(|v| v != entry.amount),
            ) {
                edit = Some(replace(
                    panel.source,
                    entry.value.clone(),
                    &amount(&self.number).unwrap().to_string(),
                ));
            }
        });
        if edit.is_some() {
            panel.view.focus = Some(i.to_string());
            return edit;
        }
        self.order(ui, panel, i).or_else(|| self.bars(ui, panel))
    }
}

impl Pie {
    fn order(&self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let line = self.sections[i].line.clone()?;
        let p = panel.palette;
        ui.horizontal_wrapped(|ui| {
            for (name, j) in [
                ("Earlier", i.checked_sub(1)),
                ("Later", (i + 1 < self.sections.len()).then_some(i + 1)),
            ] {
                let Some(j) = j else { continue };
                if ui
                    .add_enabled(
                        self.sections[j].line.is_some(),
                        Secondary.button(name, p).compact(),
                    )
                    .clicked()
                {
                    return self.reorder(panel.source, panel.view, i, j);
                }
            }
            if ui
                .add_enabled(
                    self.sections.len() > 1,
                    Destructive.button("Remove slice", p).compact(),
                )
                .clicked()
            {
                panel.view.focus = Some(i.saturating_sub(1).to_string());
                return Some(replace(panel.source, line, ""));
            }
            None
        })
        .inner
    }
}
