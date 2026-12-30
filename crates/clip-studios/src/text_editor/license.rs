//! The rule columns always belong to a catalog template. Differences are
//! prepared from the saved source on the same worker as the text preview.
use crate::ui_appearance::WorkbenchColors;
use clip_file_formats::license::{Comparison, Hunk, License, Quality, Side, compare};
use egui::{
    Color32, Ui,
    text::{LayoutJob, TextFormat},
};
use little_clip_core::palette::AppPalette;
use std::path::Path;

pub fn groups(
    license: &License,
    c: WorkbenchColors,
) -> [(&'static str, Color32, &[&'static str]); 3] {
    [
        ("Permissions", c.success, &license.permissions),
        ("Conditions", c.warning, &license.conditions),
        ("Limitations", c.danger, &license.limitations),
    ]
}

pub(super) struct Review {
    pub(super) data: Comparison,
    current: usize,
}

impl Review {
    pub(super) fn new(path: &Path, text: &str) -> Option<Self> {
        let mut data = compare(path, text)?;
        for part in data.hunks.iter_mut().flat_map(|h| &mut h.fragments) {
            if part.side != Side::Equal {
                part.text = visible_change(&part.text);
            }
        }
        Some(Self { data, current: 0 })
    }

    pub(super) fn show(&mut self, ui: &mut Ui, palette: &AppPalette, source: &str, draft: bool) {
        let colors = WorkbenchColors::from_palette(palette);
        let license = self.data.matched.template;
        let quality = self.data.matched.quality;
        egui::ScrollArea::vertical()
            .id_salt("license-summary")
            .show(ui, |ui| {
                ui.add_space(10.);
                ui.heading(&license.title);
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(license.id);
                    ui.separator();
                    ui.hyperlink_to(
                        "Choose a License",
                        format!("https://choosealicense.com/licenses/{}/", license.slug),
                    );
                    match quality {
                        Quality::Exact => ui.weak("Exact template match"),
                        Quality::Formatting => ui.weak("Formatting or capitalization differs"),
                        Quality::Notice => ui.weak("Copyright notice or heading differs"),
                        Quality::Similar(percent) => ui.colored_label(
                            colors.warning,
                            format!("Closest template · {percent}% phrase overlap"),
                        ),
                    };
                });
                if draft {
                    ui.colored_label(
                        colors.warning,
                        "Showing the last saved version. Edit text contains unsaved changes.",
                    );
                }
                if matches!(quality, Quality::Notice | Quality::Similar(_)) {
                    ui.colored_label(
                        colors.warning,
                        "The saved text differs. These rules describe the reference template only.",
                    );
                }
                if !self.data.hunks.is_empty() {
                    self.changes(ui, colors);
                }
                ui.add_space(10.);
                ui.strong("Template summary");
                ui.add_space(6.);
                summary(ui, license, colors);
                ui.add_space(16.);
                ui.separator();
                ui.strong("Full saved license");
                ui.add(egui::Label::new(source).selectable(true).wrap());
            });
    }

    fn changes(&mut self, ui: &mut Ui, colors: WorkbenchColors) {
        let count = self.data.hunks.len();
        ui.add_space(10.);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Changes from template");
            if count > 1 {
                if ui
                    .add_enabled(self.current > 0, egui::Button::new("Previous"))
                    .clicked()
                {
                    self.current -= 1;
                }
                ui.label(format!("{} of {count}", self.current + 1));
                if ui
                    .add_enabled(self.current + 1 < count, egui::Button::new("Next"))
                    .clicked()
                {
                    self.current += 1;
                }
            }
        });
        let chunk = &self.data.hunks[self.current];
        egui::Frame::new()
            .fill(colors.recessed)
            .inner_margin(10.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if ui.available_width() >= 660. {
                    ui.columns(2, |columns| {
                        side(&mut columns[0], chunk, true, colors);
                        side(&mut columns[1], chunk, false, colors);
                    });
                } else {
                    side(ui, chunk, true, colors);
                    ui.separator();
                    side(ui, chunk, false, colors);
                }
            });
    }
}

fn side(ui: &mut Ui, chunk: &Hunk, original: bool, colors: WorkbenchColors) {
    let (label, line, tint, omitted) = if original {
        (
            "− Template",
            chunk.template_line,
            colors.danger,
            Side::Insert,
        )
    } else {
        (
            "+ Saved file",
            chunk.saved_line,
            colors.success,
            Side::Delete,
        )
    };
    ui.colored_label(tint, format!("{label} · line {line}"));
    let font_id = egui::TextStyle::Body.resolve(ui.style());
    let mut job = LayoutJob::default();
    for part in chunk.fragments.iter().filter(|p| p.side != omitted) {
        let mut format = TextFormat {
            font_id: font_id.clone(),
            color: colors.text_secondary,
            ..Default::default()
        };
        if part.side != Side::Equal {
            format.background = colors.recessed.lerp_to_gamma(tint, 0.24);
            format.color = colors.text_primary;
        }
        job.append(&part.text, 0., format);
    }
    ui.add(egui::Label::new(job).selectable(true).wrap());
}

fn visible_change(text: &str) -> String {
    let escaped = text
        .replace('\r', "␍")
        .replace('\n', "↵\n")
        .replace('\t', "⇥")
        .replace('\u{feff}', "⟨BOM⟩");
    if text.trim().is_empty() {
        escaped.replace(' ', "·")
    } else {
        escaped
    }
}

fn summary(ui: &mut Ui, license: &License, colors: WorkbenchColors) {
    ui.columns(3, |cols| {
        for (column, (label, tint, items)) in cols.iter_mut().zip(groups(license, colors)) {
            let width = column.available_width();
            let (bar, _) = column.allocate_exact_size(egui::vec2(width, 3.), egui::Sense::hover());
            column.painter().rect_filled(bar, 2., tint);
            column.strong(label);
            if items.is_empty() {
                column.weak("None listed");
            }
            for rule in items {
                column.horizontal_top(|ui| {
                    ui.colored_label(tint, "●");
                    ui.add(egui::Label::new(*rule).wrap());
                });
            }
        }
    });
}
