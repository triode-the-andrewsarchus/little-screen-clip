use super::{presets, project::Project};
use crate::tools::science::accent;
use egui::{Color32, Stroke, Ui, vec2};

pub(super) struct PresetEntry {
    pub group: usize,
    pub index: usize,
    pub group_name: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub parts: usize,
    pub photo: bool,
}

pub(super) enum Action {
    Load {
        group: usize,
        index: usize,
        name: &'static str,
        project: Box<Project>,
    },
    NewBench,
}

pub(super) struct PresetBrowser {
    query: String,
    category: Option<usize>,
    pub active_preset: Option<String>,
    entries: Vec<PresetEntry>,
    last_frame: u64,
}

impl Default for PresetBrowser {
    fn default() -> Self {
        let total = presets::GROUPS.iter().map(|(_, items)| items.len()).sum();
        let mut entries = Vec::with_capacity(total);
        for (group, &(group_name, names)) in presets::GROUPS.iter().enumerate() {
            for (index, &name) in names.iter().enumerate() {
                let sample = presets::make(group, index);
                entries.push(PresetEntry {
                    group,
                    index,
                    group_name,
                    name,
                    description: presets::description(group, index),
                    parts: sample.scene.len(),
                    photo: sample.photo(),
                });
            }
        }
        Self {
            query: String::new(),
            category: None,
            active_preset: None,
            entries,
            last_frame: 0,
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

    fn filters(&mut self, ui: &mut Ui) -> (bool, bool, bool) {
        let frame = ui.ctx().cumulative_pass_nr();
        let just_opened = self.last_frame == 0 || frame > self.last_frame + 1;
        self.last_frame = frame;
        let mut reset_scroll = just_opened;
        let previous_category = self.category;
        let (new_bench, enter_pick) = ui
            .horizontal(|ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(format!("Search {} presets…", self.entries.len()))
                        .desired_width(240.),
                );
                if search.changed() {
                    reset_scroll = true;
                }
                if just_opened && !ui.ctx().text_edit_focused() {
                    search.request_focus();
                }
                if !self.query.is_empty() && ui.button("×").on_hover_text("Clear search").clicked()
                {
                    self.query.clear();
                    reset_scroll = true;
                }
                let nb = ui
                    .button("New bench")
                    .on_hover_text("Reset to blank default 3-part bench")
                    .clicked();
                let enter =
                    !self.query.trim().is_empty() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                (nb, enter)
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
            enter_pick,
        )
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<Action> {
        let (new_bench, reset_scroll, enter_pick) = self.filters(ui);
        if new_bench {
            self.query.clear();
            return Some(Action::NewBench);
        }
        ui.separator();
        let mut action = None;
        let filtered = self.filter();
        if filtered.is_empty() {
            ui.weak("No presets match your filter.");
            return action;
        }
        let max_h = (ui.ctx().content_rect().height() * 0.56).clamp(180., 360.);
        let mut list = egui::ScrollArea::vertical().id_salt("preset_browser_list");
        if reset_scroll {
            list = list.vertical_scroll_offset(0.);
        }
        let first = filtered.first().copied();
        list.auto_shrink([false, true])
            .max_height(max_h)
            .show(ui, |ui| {
                for entry in filtered {
                    let is_active = self.active_preset.as_deref() == Some(entry.name);
                    let hover_id = ui.scope_id().with((entry.group, entry.index));
                    let prev_hover = ui
                        .ctx()
                        .data(|d| d.get_temp::<bool>(hover_id))
                        .unwrap_or(false);
                    let stroke = if is_active || prev_hover {
                        Stroke::new(1.2, accent(ui))
                    } else {
                        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color)
                    };
                    let fill = if is_active {
                        accent(ui).gamma_multiply(0.12)
                    } else if prev_hover {
                        ui.visuals().widgets.hovered.bg_fill.gamma_multiply(0.65)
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
                                        ui.weak(format!(
                                            "{} parts · {}",
                                            entry.parts,
                                            if entry.photo { "Image" } else { "Beams" }
                                        ));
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
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(hover_id, resp.hovered()));
                    if resp.clicked() {
                        action = Some(Action::Load {
                            group: entry.group,
                            index: entry.index,
                            name: entry.name,
                            project: Box::new(presets::make(entry.group, entry.index)),
                        });
                    }
                }
            });
        if action.is_none()
            && enter_pick
            && let Some(entry) = first
        {
            action = Some(Action::Load {
                group: entry.group,
                index: entry.index,
                name: entry.name,
                project: Box::new(presets::make(entry.group, entry.index)),
            });
        }
        if action.is_some() {
            self.query.clear();
        }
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
        assert!(!matches[0].photo);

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
