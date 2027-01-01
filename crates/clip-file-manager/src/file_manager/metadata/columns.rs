//! Category-wide preferences and the visible subset for a single listing.
use super::{Category, Field, Metadata};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug)]
pub(in crate::file_manager) enum ColumnEdit {
    Show(Field, bool),
    ShowEmpty(bool),
    Reset,
}

// Stable names keep order changes from remapping user choices. Retain unknown
// names from other versions when changing one column.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub(in crate::file_manager) struct Choices(BTreeMap<String, Selection>);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Selection {
    hidden: BTreeSet<String>,
    show_empty: bool,
}

impl Choices {
    pub fn edit(&mut self, family: Category, change: ColumnEdit) {
        let key = family.label();
        let selection = self.0.entry(key.into()).or_default();
        match change {
            ColumnEdit::Show(field, true) => {
                selection.hidden.remove(field.label());
            }
            ColumnEdit::Show(field, false) => {
                selection.hidden.insert(field.label().into());
            }
            ColumnEdit::ShowEmpty(enabled) => selection.show_empty = enabled,
            ColumnEdit::Reset => *selection = Selection::default(),
        }
        if selection.hidden.is_empty() && !selection.show_empty {
            self.0.remove(key);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn enabled(&self, family: Category, field: Field) -> bool {
        self.0
            .get(family.label())
            .is_none_or(|s| !s.hidden.contains(field.label()))
    }
}

impl Metadata {
    pub fn set_choices(&mut self, choices: &Choices) -> bool {
        self.column_focus.retain(|family, _| {
            self.choices.0.get(family.label()) == choices.0.get(family.label())
        });
        self.choices.clone_from(choices);
        let before = self.sorts.len();
        self.sorts
            .retain(|family, (field, _)| choices.enabled(*family, *field));
        self.sorts.len() < before
    }

    // Don't move headings every time a tag arrives. Collapse empty columns
    // together once the family settles. Always keep the active sort visible.
    pub fn visible_fields(&self, family: Category) -> impl Iterator<Item = Field> + '_ {
        let selection = self.choices.0.get(family.label());
        let settled = self
            .progress
            .get(&family)
            .is_some_and(|(done, total)| done == total);
        let hide_empty = settled && !selection.is_some_and(|s| s.show_empty);
        let sort = self.sort(family).map(|s| s.0);
        family.fields().iter().copied().filter(move |&field| {
            self.choices.enabled(family, field)
                && (!hide_empty || sort == Some(field) || self.present.contains(&(family, field)))
        })
    }

    pub fn column_menu(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        family: Category,
    ) -> Option<ColumnEdit> {
        let response = ui
            .place(rect, egui::Button::new("Columns").small())
            .on_hover_text(format!(
                "Choose columns for {} in every folder",
                family.label()
            ));
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.strong(family.label());
                let mut action = None;
                egui::ScrollArea::vertical()
                    .id_salt(("column_options", family))
                    .max_height((ui.ctx().content_rect().height() * 0.55).max(64.0))
                    .show(ui, |ui| {
                        for &field in family.fields() {
                            let mut visible = self.choices.enabled(family, field);
                            if ui.checkbox(&mut visible, field.label()).changed() {
                                action = Some(ColumnEdit::Show(field, visible));
                            }
                        }
                    });
                ui.separator();
                let mut hide = !self
                    .choices
                    .0
                    .get(family.label())
                    .is_some_and(|s| s.show_empty);
                if ui.checkbox(&mut hide, "Hide empty columns").changed() {
                    action = Some(ColumnEdit::ShowEmpty(!hide));
                }
                if ui.button("Reset columns").clicked() {
                    action = Some(ColumnEdit::Reset);
                    ui.close();
                }
                action
            })
            .and_then(|response| response.inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_columns_stay_still_and_empty_columns_are_recoverable() {
        let family = Category::Image;
        let mut metadata = Metadata::default();
        metadata.progress.insert(family, (1, 2));
        metadata.present.insert((family, Field::Width));
        assert_eq!(
            metadata.visible_fields(family).count(),
            family.fields().len()
        );
        metadata.progress.insert(family, (2, 2));
        assert_eq!(
            metadata.visible_fields(family).collect::<Vec<_>>(),
            [Field::Width]
        );
        metadata.toggle_sort(family, Field::Height);
        assert!(metadata.visible_fields(family).any(|f| f == Field::Height));
        metadata.choices.edit(family, ColumnEdit::ShowEmpty(true));
        assert!(
            metadata
                .visible_fields(family)
                .eq(family.fields().iter().copied())
        );
    }
}
