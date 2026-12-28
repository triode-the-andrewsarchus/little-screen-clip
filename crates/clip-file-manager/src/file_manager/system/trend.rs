//! One optional, inspector-local chart built exclusively from accepted refreshes.
use super::{Document, overview::Comparison};
use crate::{file_manager::display_path, ui_appearance::WorkbenchColors};
use egui::{RichText, Ui};
use little_clip_core::palette::AppPalette;

pub(super) fn selector(ui: &mut Ui, doc: &Document, comparison: &mut Comparison) -> bool {
    if comparison.numeric_rows.is_empty() {
        return false;
    }
    let mut selected = None;
    ui.menu_button("Track", |ui| {
        ui.set_max_width(385.0);
        ui.weak("Choose a reading to follow during refreshes");
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                for &index in &comparison.numeric_rows {
                    let fact = &doc.facts[index];
                    let label = format!("{}  ·  {}", fact.label, fact.display_value());
                    if ui
                        .button(label)
                        .on_hover_text(display_path(&fact.source))
                        .clicked()
                    {
                        selected = Some(index);
                        ui.close();
                    }
                }
            });
    })
    .response
    .on_hover_text("Follow one reading over time without making additional requests");
    if let Some(index) = selected {
        comparison.track(doc, index);
    }
    selected.is_some()
}

pub(super) fn panel(ui: &mut Ui, comparison: &mut Comparison, palette: &AppPalette) {
    let Some(trend) = &comparison.trend else {
        return;
    };
    let Some(latest) = trend.samples.back() else {
        return;
    };
    let colors = WorkbenchColors::from_palette(palette);
    let mut low = latest;
    let mut high = latest;
    for point in &trend.samples {
        if point.value < low.value {
            low = point;
        }
        if point.value > high.value {
            high = point;
        }
    }
    let mut stop = false;
    ui.horizontal_wrapped(|ui| {
        stop = ui.small_button("Stop tracking").clicked();
        ui.strong(&trend.field.label).on_hover_text(display_path(&trend.field.source));
        if trend.unavailable {
            ui.colored_label(colors.warning, "Current reading unavailable");
        } else {
            ui.label(RichText::new(&latest.display).strong().color(colors.accent));
        }
        let count = trend.samples.len();
        if count == 1 {
            ui.weak("Waiting for more readings");
        } else {
            ui.weak(format!("Low {}   High {}   ·   {count} readings", low.display, high.display))
                .on_hover_text("The chart scales to the last 60 readings. Breaks mark pauses or unavailable samples.");
        }
    });
    if stop {
        comparison.trend = None;
    } else if ui.available_height() > 165.0 {
        trend.chart(ui, colors, low.value, high.value);
    }
}
