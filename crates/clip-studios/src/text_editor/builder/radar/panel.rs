//! Inspector and creation forms. Grid controls describe Mermaid options,
//! while the selected series and table view are local working state.
use super::*;
use clip_ui::icons::Icon;

pub(super) struct GridDraft {
    min: String,
    max: String,
    rings: String,
    polygon: bool,
    legend: bool,
}

impl From<&RadarOptions> for GridDraft {
    fn from(options: &RadarOptions) -> Self {
        Self {
            min: options.min.to_string(),
            max: options.max.map(|v| v.to_string()).unwrap_or_default(),
            rings: options.ticks.to_string(),
            polygon: options.graticule == "polygon",
            legend: options.show_legend,
        }
    }
}

impl GridDraft {
    fn options(&self, auto: f64) -> Option<RadarOptions> {
        let min = edit::score(&self.min)?;
        let max = if self.max.trim().is_empty() {
            None
        } else {
            Some(edit::score(&self.max)?)
        };
        let ticks = edit::score(&self.rings)?;
        if min >= max.unwrap_or(auto) || !(0.0..=32.0).contains(&ticks) {
            return None;
        }
        Some(RadarOptions {
            min,
            max,
            ticks,
            graticule: if self.polygon { "polygon" } else { "circle" }.into(),
            show_legend: self.legend,
        })
    }

    fn controls(&mut self, ui: &mut Ui, p: &AppPalette, auto: f64) -> Option<Edit> {
        ui.set_min_width(250.);
        ui.strong("Chart scale");
        ui.horizontal(|ui| {
            ui.label("Min");
            field(ui, &mut self.min, "Min", 56.);
            ui.label("Max");
            field(ui, &mut self.max, "Auto", 58.);
            if ui.add(Secondary.button("Auto", p).compact()).clicked() {
                self.max.clear();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Rings");
            field(ui, &mut self.rings, "5", 45.);
            for (shape, polygon) in [("Circle", false), ("Polygon", true)] {
                if ui
                    .add(selection_button(None, shape, self.polygon == polygon, p))
                    .clicked()
                {
                    self.polygon = polygon;
                }
            }
        });
        ui.checkbox(&mut self.legend, "Show legend in rendered chart");
        let options = self.options(auto);
        if options.is_none() {
            ui.small("Use 0–32 rings and a maximum above the minimum.");
        }
        if action(ui, p, "Apply scale", options.is_some()) {
            ui.close();
            return options.map(Edit::Grid);
        }
        None
    }
}

impl Radar {
    pub(super) fn toolbar(
        &mut self,
        ui: &mut Ui,
        p: &AppPalette,
        table: &mut bool,
    ) -> Option<Edit> {
        ui.add_space(5.);
        let mut edit = None;
        let limit = if ui.available_width() < 550. { 14 } else { 24 };
        ui.horizontal_wrapped(|ui| {
            edit = self
                .heading
                .show(ui, &self.doc.source, p, limit)
                .map(Edit::Heading);
            ui.separator();
            for part in [Part::Axis, Part::Series] {
                if let Some(add) = self.add_popup(ui, p, part) {
                    edit = Some(add);
                }
            }
            let response = ui.add(Secondary.button("Scale", p).compact());
            if response.clicked() {
                self.grid = GridDraft::from(&self.doc.data.options);
            }
            if let Some(result) = egui::Popup::menu(&response)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    let auto = self
                        .doc
                        .data
                        .curves
                        .iter()
                        .flat_map(|c| &c.entries)
                        .copied()
                        .fold(0., f64::max);
                    self.grid.controls(ui, p, auto)
                })
            {
                edit = result.inner.or(edit.take());
            }
            toggle(ui, table, "Table")
                .on_hover_text("Select and edit scores in a comparison table");
        });
        if !*table {
            self.legend(ui, p);
        }
        ui.add_space(4.);
        edit
    }

    fn legend(&mut self, ui: &mut Ui, p: &AppPalette) {
        let mut selected = self.selected.series;
        let list = &self.doc.data.curves;
        let compact = list.len() > 4 || ui.available_width() < 420.;
        let mut rename = false;
        ui.horizontal_wrapped(|ui| {
            if compact {
                ui.colored_label(drawing::series(p, selected), "●");
                egui::ComboBox::from_id_salt("series")
                    .selected_text(short(&list[selected].label, 25))
                    .show_ui(ui, |ui| {
                        for (i, curve) in list.iter().enumerate() {
                            ui.selectable_value(&mut selected, i, short(&curve.label, 32));
                        }
                    });
            } else {
                for (i, curve) in list.iter().enumerate() {
                    ui.colored_label(drawing::series(p, i), "●");
                    let label = short(&curve.label, 16);
                    let button = ui
                        .add(selection_button(None, label, i == selected, p))
                        .on_hover_text(&curve.label);
                    if button.clicked() {
                        selected = i;
                        rename = button.double_clicked();
                    }
                }
            }
            ui.separator();
            ui.small(format!(
                "{} to {}",
                compact_number(self.doc.data.options.min, 65.),
                compact_number(self.doc.maximum, 65.)
            ));
        });
        if selected != self.selected.series || rename {
            self.select(Point {
                series: selected,
                ..self.selected
            });
            self.fields.rename = rename.then_some(Part::Series);
        }
    }

    fn add_popup(&mut self, ui: &mut Ui, p: &AppPalette, part: Part) -> Option<Edit> {
        let (label, available) = match part {
            Part::Axis => ("Axis", self.doc.axes.len() < MAX_AXES),
            Part::Series => ("Series", self.doc.curves.len() < MAX_SERIES),
        };
        let response = ui.add_enabled(
            available,
            Secondary
                .button_with_icon(Some(Icon::Plus), label, p)
                .compact(),
        );
        if response.clicked() {
            self.add = NewItem {
                score: self.doc.extent.value(0.5).to_string(),
                ..Default::default()
            };
        }
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(232.);
                ui.strong(format!("Add {}", label.to_ascii_lowercase()));
                let submit = text_field(
                    ui,
                    &mut self.add.label,
                    "Display name",
                    &mut response.clicked(),
                    232.,
                    120,
                );
                ui.horizontal(|ui| {
                    ui.label("Initial score");
                    ui.add_enabled_ui(!self.add.copy, |ui| {
                        field(ui, &mut self.add.score, "Score", 94.);
                    });
                });
                let copy = match part {
                    Part::Axis => "Copy selected axis scores",
                    Part::Series => "Copy selected series scores",
                };
                ui.checkbox(&mut self.add.copy, copy);
                let base = edit::score(&self.add.score);
                let valid = !self.add.label.trim().is_empty() && (self.add.copy || base.is_some());
                if action(ui, p, "Create", valid) || submit && valid {
                    ui.close();
                    let value = if self.add.copy { None } else { base };
                    return Some(Edit::Add(part, self.add.label.clone(), value));
                }
                None
            })?
            .inner
    }

    pub(super) fn inspector(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<Edit> {
        let p = panel.palette;
        let point = self.selected;
        let curve = &self.doc.data.curves[point.series];
        let axis = &self.doc.data.axes[point.axis];
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(drawing::series(p, point.series), "●");
            ui.strong(short(&curve.label, 14))
                .on_hover_text(&curve.label);
            ui.label(short(&axis.label, 14)).on_hover_text(&axis.label);
            panel.line(
                ui,
                self.doc.curves[point.series].entries[point.axis]
                    .value
                    .clone(),
            );
        });
        let mut edit = self.score_field(ui, p);
        for part in [Part::Axis, Part::Series] {
            ui.separator();
            if let Some(rename) = self.caption_field(ui, p, part) {
                edit = Some(rename);
            }
            if part == Part::Axis {
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!(
                        "Axis {} of {}",
                        self.selected.axis + 1,
                        self.doc.axes.len()
                    ));
                    if let Some(next) = self.axis_buttons(ui, p) {
                        edit = Some(next);
                    }
                });
            }
        }
        edit
    }

    fn axis_buttons(&self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        let i = self.selected.axis;
        let n = self.doc.axes.len();
        let neighbors = [
            (Icon::RotateCcw, "Move counterclockwise", (i + n - 1) % n),
            (Icon::RotateCw, "Move clockwise", (i + 1) % n),
        ];
        for (icon, hint, axis) in neighbors {
            if ui
                .add(Secondary.button_with_icon(Some(icon), "", p).compact())
                .on_hover_text(hint)
                .clicked()
            {
                return Some(Edit::Swap(axis));
            }
        }
        None
    }

    fn score_field(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Edit> {
        ui.horizontal_wrapped(|ui| {
            ui.label("Score");
            if let Some(Drag::Score { value, .. }) = self.drag {
                ui.strong(value.to_string());
                ui.small("Release to apply");
                return None;
            }
            let enter = text_field(
                ui,
                &mut self.fields.score,
                "Value",
                &mut self.fields.focus_score,
                94.,
                34,
            );
            let value = edit::score(&self.fields.score);
            let changed = value.is_some_and(|v| v != self.doc.score(self.selected));
            if action(ui, p, "Set", changed) || enter && changed {
                return value.map(Edit::Score);
            }
            match value {
                None => {
                    ui.small("Use 0 to 10¹².");
                }
                Some(v) if !(self.doc.data.options.min..=self.doc.maximum).contains(&v) => {
                    ui.colored_label(ui.visuals().warn_fg_color, "Outside scale");
                }
                _ => (),
            }
            None
        })
        .inner
    }

    fn caption_field(&mut self, ui: &mut Ui, p: &AppPalette, part: Part) -> Option<Edit> {
        let (label, text, old) = match part {
            Part::Axis => (
                "Axis",
                &mut self.fields.axis,
                &self.doc.data.axes[self.selected.axis].label,
            ),
            Part::Series => (
                "Series",
                &mut self.fields.series,
                &self.doc.data.curves[self.selected.series].label,
            ),
        };
        let mut focus = self.fields.rename == Some(part);
        if focus {
            self.fields.rename = None;
        }
        let (tip, valid) = match part {
            Part::Axis => ("Remove axis from every series", self.doc.axes.len() > 3),
            Part::Series => ("Remove series", self.doc.curves.len() > 1),
        };
        let compact = ui.available_width() < 278.;
        let label_width = if compact { 38. } else { 48. };
        let width = (ui.available_width() - if compact { 144. } else { 182. }).clamp(65., 160.);
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([label_width, 27.], egui::Label::new(label));
            let enter = text_field(ui, text, label, &mut focus, width, 120);
            let changed = !text.trim().is_empty() && text.trim() != old;
            let rename = if compact {
                ui.add_enabled(
                    changed,
                    ButtonRole::Primary
                        .button_with_icon(Some(Icon::Check), "", p)
                        .compact(),
                )
                .on_hover_text("Rename")
                .clicked()
            } else {
                action(ui, p, "Rename", changed)
            };
            if ui
                .add_enabled(
                    valid,
                    Destructive
                        .button_with_icon(Some(Icon::Trash), "", p)
                        .compact(),
                )
                .on_hover_text(tip)
                .on_disabled_hover_text("Keep at least three axes and one series")
                .clicked()
            {
                return Some(Edit::Remove(part));
            }
            (rename || enter && changed).then(|| Edit::Rename(part, text.clone()))
        })
        .inner
    }
}
