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

// A sort belongs to the current listing. Only visibility changes are saved.
pub(in crate::file_manager) enum ColumnAction {
    Edit(ColumnEdit),
    Sort(Field),
}

// Stable names keep order changes from remapping user choices. Retain unknown
// names from other versions when changing one column.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(transparent)]
pub(in crate::file_manager) struct Choices(BTreeMap<String, Selection>);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
struct Selection {
    hidden: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    extra: BTreeSet<String>,
    show_empty: bool,
}

impl Choices {
    pub fn edit(&mut self, family: Category, change: ColumnEdit) {
        let key = family.label();
        let selection = self.0.entry(key.into()).or_default();
        match change {
            ColumnEdit::Show(field, enabled) if field.opt_in() => {
                if enabled {
                    selection.extra.insert(field.label().into());
                } else {
                    selection.extra.remove(field.label());
                }
            }
            ColumnEdit::Show(field, true) => {
                selection.hidden.remove(field.label());
            }
            ColumnEdit::Show(field, false) => {
                selection.hidden.insert(field.label().into());
            }
            ColumnEdit::ShowEmpty(enabled) => selection.show_empty = enabled,
            ColumnEdit::Reset => *selection = Selection::default(),
        }
        if selection.hidden.is_empty() && selection.extra.is_empty() && !selection.show_empty {
            self.0.remove(key);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn extras(&self, family: Category) -> Option<&BTreeSet<String>> {
        self.0
            .get(family.label())
            .map(|s| &s.extra)
            .filter(|e| !e.is_empty())
    }

    pub(super) fn has_attributes(&self, family: Category) -> bool {
        self.extras(family).is_some_and(|extra| {
            Field::UNIVERSAL
                .iter()
                .any(|key| extra.contains(key.label()))
        })
    }

    pub(super) fn enabled(&self, family: Category, field: Field) -> bool {
        if field.opt_in() {
            return self
                .extras(family)
                .is_some_and(|e| e.contains(field.label()));
        }
        self.0
            .get(family.label())
            .is_none_or(|s| !s.hidden.contains(field.label()))
    }
}

fn analysis_hint(family: Category, field: Field) -> &'static str {
    match family {
        Category::Medical => {
            "Off by default. Shows the selected DICOM field in all folders. It may contain \
            identifying information."
        }
        Category::IqCapture => {
            "Estimates power in the strongest narrow tone relative to the rest of the spectrum \
            over the first 8,192 I/Q pairs. Includes interference in the noise."
        }
        Category::Audio | Category::Video => {
            "Optional estimate from up to the first 30 seconds. Decodes a small sample on a \
            background worker."
        }
        Category::Book => {
            "Checks the first 32 PDF or DjVu pages for extractable text without OCR. A longer \
            file stays unknown if the sample is blank."
        }
        Category::Text if field == Field::SchemaCheck => {
            "Checks JSON Schema documents against built-in drafts offline. Other schemas stay \
            unvalidated."
        }
        Category::Text => {
            "Optional syntax-based counts for files up to 256 KiB. Declaration, documentation \
            and decision estimates cover Rust and Python. No code runs."
        }
        Category::Cad => {
            "Runs an isolated Open CASCADE measurement for STEP, IGES and BREP up to 16 MiB and \
            5 seconds. Uses millimetres for STEP and IGES, model units for BREP. Centroids and \
            principal moments assume unit density."
        }
        Category::Scene if Field::SURVEY_STATS.contains(&field) => {
            "LAS and LAZ. Samples up to 32,000 points. GPS times use the file's time basis. \
            Return percentages exclude invalid return numbers."
        }
        Category::Scene if Field::SPLAT_STATS.contains(&field) => {
            "Decodes Gaussian splats in an isolated scene worker without rendering. Skips files \
            over 32 MiB or 5 seconds."
        }
        Category::Scene if matches!(field, Field::ViewportLevels | Field::RenderLevels) => {
            "Maximum subdivision level across Blend modifiers. Skips files over 8 MiB \
            compressed or expanded."
        }
        Category::Scene => {
            "On demand for OBJ and STL up to 8 MiB and 120,000 triangles. Uses model units. \
            Crossing faces compares non-adjacent triangles within a separate work limit."
        }
        Category::Spreadsheet => {
            "Includes hidden sheets when readable. Excel totals scan up to 64 sheets and 4 MiB \
            of worksheet XML."
        }
        _ => "This column is read only when selected.",
    }
}

impl Metadata {
    pub fn set_choices(&mut self, choices: &Choices) -> bool {
        for &family in Category::ALL {
            if self.choices.0.get(family.label()) == choices.0.get(family.label()) {
                continue;
            }
            self.column_focus.remove(&family);
            if let Some(&field) = family
                .fields()
                .iter()
                .chain(Field::UNIVERSAL)
                .find(|&&field| {
                    choices.enabled(family, field) && !self.choices.enabled(family, field)
                })
            {
                self.column_focus.insert(family, field);
            }
            if self.choices.extras(family) != choices.extras(family) {
                self.reload.insert(family);
            }
        }
        if !self.reload.is_empty() {
            self.retire();
        }
        self.choices = std::sync::Arc::new(choices.clone());
        let before = self.sorts.len();
        self.sorts
            .retain(|family, (field, _)| choices.enabled(*family, *field));
        !self.reload.is_empty() || self.sorts.len() < before
    }

    fn settled(&self, family: Category) -> bool {
        self.progress
            .get(&family)
            .is_some_and(|(done, total)| done == total)
    }

    // Don't move headings every time a tag arrives. Collapse empty columns
    // together once the family settles. Always keep the active sort visible.
    pub fn visible_fields(&self, family: Category) -> impl Iterator<Item = Field> + '_ {
        let selection = self.choices.0.get(family.label());
        let hide_empty = self.settled(family) && !selection.is_some_and(|s| s.show_empty);
        let sort = self.sort(family).map(|s| s.0);
        family
            .fields()
            .iter()
            .chain(Field::UNIVERSAL)
            .copied()
            .filter(move |&field| {
                self.choices.enabled(family, field)
                    && (!hide_empty
                        || sort == Some(field)
                        || self.present.contains(&(family, field)))
            })
    }

    fn column_row(
        &self,
        ui: &mut egui::Ui,
        family: Category,
        field: Field,
        filtered: bool,
    ) -> Option<ColumnAction> {
        let mut enabled = self.choices.enabled(family, field);
        let response = ui.checkbox(&mut enabled, field.label());
        if response.changed() {
            return Some(ColumnAction::Edit(ColumnEdit::Show(field, enabled)));
        }
        if field.optional_analysis() {
            response.on_hover_text(analysis_hint(family, field));
        } else if field == Field::Sha256 {
            response.on_hover_text(
                "Reads the whole file on a background worker. Skips links and files over 256 MiB.",
            );
        }

        if !filtered || !enabled {
            return None;
        }
        if self.settled(family) && !self.present.contains(&(family, field)) {
            ui.weak("Empty");
            return None;
        }
        let reverse = self.sort(family).is_some_and(|(key, _)| key == field);
        let label = if reverse { "Reverse" } else { "Sort" };
        if ui
            .small_button(label)
            .on_hover_text(format!("{label} by {}", field.label()))
            .clicked()
        {
            ui.close();
            return Some(ColumnAction::Sort(field));
        }
        None
    }

    fn column_list(
        &self,
        ui: &mut egui::Ui,
        family: Category,
        search: &str,
    ) -> Option<ColumnAction> {
        let mut action = None;
        let mut found = false;
        for fields in [family.fields(), Field::UNIVERSAL] {
            for (index, &field) in fields.iter().filter(|f| f.matches(search)).enumerate() {
                found = true;
                if index == 0 && fields == Field::UNIVERSAL {
                    ui.separator();
                    ui.strong("File attributes");
                }
                let row =
                    ui.horizontal(|ui| self.column_row(ui, family, field, !search.is_empty()));
                action = row.inner.or(action);
            }
        }
        if !found {
            ui.weak("No matching columns");
        }
        action
    }

    pub fn column_menu(
        &self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        family: Category,
    ) -> Option<ColumnAction> {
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
                let id = ui.scope_id().with(("column_filter", family));
                let mut search = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
                let filter = egui::TextEdit::singleline(&mut search)
                    .id(id)
                    .desired_width(174.)
                    .hint_text("Find a column");
                if ui.add(filter).changed() {
                    ui.data_mut(|d| d.insert_temp(id, search.clone()));
                }
                let search = search.trim().to_ascii_lowercase();
                let mut action = egui::ScrollArea::vertical()
                    .id_salt(("column_options", family))
                    .max_height((ui.ctx().content_rect().height() * 0.55).max(64.0))
                    .show(ui, |ui| self.column_list(ui, family, &search))
                    .inner;
                ui.separator();
                let mut hide = !self
                    .choices
                    .0
                    .get(family.label())
                    .is_some_and(|s| s.show_empty);
                if ui.checkbox(&mut hide, "Hide empty columns").changed() {
                    action = Some(ColumnAction::Edit(ColumnEdit::ShowEmpty(!hide)));
                }
                if ui.button("Reset columns").clicked() {
                    action = Some(ColumnAction::Edit(ColumnEdit::Reset));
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
    fn find_column_accepts_heading_or_familiar_terms() {
        assert!(Field::Permissions.matches("mode"));
        assert!(Field::Permissions.matches("permissions"));
        assert!(Field::Sha256.matches("sha256"));
        assert!(Field::SamplePeak.matches("peak sample"));
        assert!(Field::Tempo.matches("tempo"));
        assert!(!Field::SamplePeak.matches("peak time"));
        assert!(!Field::Owner.matches("permissions"));
    }

    #[test]
    fn optional_fields_reload_only_the_edited_group_and_can_be_restored() {
        let family = Category::Folder;
        let mut state = Metadata::default();
        let mut choices = Choices::default();
        assert!(state.visible_fields(family).next().is_none());
        choices.edit(family, ColumnEdit::Show(Field::Permissions, true));
        assert!(state.set_choices(&choices));
        assert_eq!(state.reload, std::collections::HashSet::from([family]));
        assert_eq!(state.column_focus[&family], Field::Permissions);
        assert!(state.visible_fields(family).eq([Field::Permissions]));
        assert!(
            !state
                .visible_fields(Category::Audio)
                .any(|f| f == Field::Permissions)
        );
        state.toggle_sort(family, Field::Permissions);
        choices.edit(family, ColumnEdit::Reset);
        assert!(choices.is_empty());
        assert!(state.set_choices(&choices));
        assert!(state.sort(family).is_none());
    }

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
        std::sync::Arc::make_mut(&mut metadata.choices).edit(family, ColumnEdit::ShowEmpty(true));
        assert!(
            metadata
                .visible_fields(family)
                .eq(family.fields().iter().copied())
        );
    }
}
