use super::{presets, project::Project};
use crate::tools::science::accent;
use egui::{Color32, RichText, Stroke, Ui, vec2};

pub(super) struct PresetEntry {
    pub group: usize,
    pub index: usize,
    pub group_name: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub parts: usize,
    pub full_field: bool,
}

pub(super) enum Action {
    Load {
        group: usize,
        index: usize,
        name: &'static str,
        full_field: bool,
        project: Box<Project>,
    },
    NewBench,
}

pub(super) struct PresetBrowser {
    query: String,
    category: Option<usize>,
    pub active_preset: Option<String>,
    pub section_notice: Option<String>,
    entries: Vec<PresetEntry>,
}

impl Default for PresetBrowser {
    fn default() -> Self {
        let total = presets::GROUPS.iter().map(|(_, items)| items.len()).sum();
        let mut entries = Vec::with_capacity(total);
        for (group, &(group_name, names)) in presets::GROUPS.iter().enumerate() {
            for (index, &name) in names.iter().enumerate() {
                let sample = presets::make(group, index);
                let mut check = sample.imaging;
                check.active = true;
                let full_field = check.check(&sample.scene).is_ok();
                entries.push(PresetEntry {
                    group,
                    index,
                    group_name,
                    name,
                    description: presets::description(group, index),
                    parts: sample.scene.len(),
                    full_field,
                });
            }
        }
        Self {
            query: String::new(),
            category: None,
            active_preset: None,
            section_notice: None,
            entries,
        }
    }
}

impl PresetBrowser {
    pub fn filter(&self) -> Vec<&PresetEntry> {
        let needle = self.query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|entry| {
                if let Some(cat) = self.category
                    && entry.group != cat
                {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                entry.name.to_ascii_lowercase().contains(&needle)
                    || entry.group_name.to_ascii_lowercase().contains(&needle)
                    || entry.description.to_ascii_lowercase().contains(&needle)
            })
            .collect()
    }

    fn filters(&mut self, ui: &mut Ui) -> (bool, bool) {
        let mut reset_scroll = false;
        let previous_category = self.category;
        let new_bench = ui
            .horizontal(|ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(format!("Search {} presets…", self.entries.len()))
                        .desired_width(240.),
                );
                reset_scroll = search.changed();
                if self.query.is_empty() && !ui.ctx().text_edit_focused() {
                    search.request_focus();
                }
                if !self.query.is_empty() && ui.button("×").on_hover_text("Clear search").clicked()
                {
                    self.query.clear();
                    reset_scroll = true;
                }
                ui.button("New bench")
                    .on_hover_text("Reset to blank default 3-part bench")
                    .clicked()
            })
            .inner;
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut self.category,
                None,
                format!("All ({})", self.entries.len()),
            );
            for (g, &(label, items)) in presets::GROUPS.iter().enumerate() {
                ui.selectable_value(
                    &mut self.category,
                    Some(g),
                    format!("{label} ({})", items.len()),
                );
            }
        });
        (
            new_bench,
            reset_scroll || self.category != previous_category,
        )
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Action> {
        let (new_bench, reset_scroll) = self.filters(ui);
        if new_bench {
            return Some(Action::NewBench);
        }
        ui.separator();
        let mut action = None;
        let filtered = self.filter();
        if filtered.is_empty() {
            ui.weak("No presets match your filter.");
            return action;
        }
        let mut list = egui::ScrollArea::vertical().id_salt("preset_browser_list");
        if reset_scroll {
            list = list.vertical_scroll_offset(0.);
        }
        list.auto_shrink([false, true])
            .max_height(350.)
            .show(ui, |ui| {
                for entry in filtered {
                    let is_active = self.active_preset.as_deref() == Some(entry.name);
                    let stroke = if is_active {
                        Stroke::new(1.2, accent(ui))
                    } else {
                        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
                    };
                    let fill = if is_active {
                        accent(ui).gamma_multiply(0.12)
                    } else {
                        Color32::TRANSPARENT
                    };
                    let resp = egui::Frame::new()
                        .inner_margin(vec2(8., 6.))
                        .corner_radius(4.)
                        .fill(fill)
                        .stroke(stroke)
                        .show(ui, |ui| {
                            ui.set_min_width((ui.available_width() - 4.).max(120.));
                            ui.horizontal_wrapped(|ui| {
                                ui.strong(entry.name);
                                if self.category.is_none() {
                                    ui.weak(format!("· {}", entry.group_name));
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if entry.full_field {
                                            ui.label(
                                                RichText::new("Full field")
                                                    .small()
                                                    .color(accent(ui)),
                                            );
                                        } else {
                                            ui.label(
                                                RichText::new("Section")
                                                    .small()
                                                    .color(ui.visuals().weak_text_color()),
                                            );
                                        }
                                        ui.weak(format!("{} parts ·", entry.parts));
                                    },
                                );
                            });
                            if !entry.description.is_empty() {
                                ui.weak(entry.description);
                            }
                        })
                        .response
                        .interact(egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        action = Some(Action::Load {
                            group: entry.group,
                            index: entry.index,
                            name: entry.name,
                            full_field: entry.full_field,
                            project: Box::new(presets::make(entry.group, entry.index)),
                        });
                    }
                }
            });
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_search_filters_across_all_presets() {
        let total: usize = presets::GROUPS.iter().map(|(_, items)| items.len()).sum();
        let mut browser = PresetBrowser::default();
        assert_eq!(browser.entries.len(), total);
        let group_sum: usize = (0..presets::GROUPS.len())
            .map(|g| {
                browser.category = Some(g);
                browser.filter().len()
            })
            .sum();
        assert_eq!(group_sum, total);

        browser.category = None;
        browser.query = "triplet".into();
        let matches = browser.filter();
        assert!(matches.iter().any(|e| e.name == "Cemented triplet"));

        browser.query = "periscope".into();
        let matches = browser.filter();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "Two-mirror periscope");
        assert!(!matches[0].full_field);

        browser.query = "malus".into();
        assert!(
            browser
                .filter()
                .iter()
                .any(|e| e.description.contains("Malus")),
            "search should match description text"
        );
    }
}
