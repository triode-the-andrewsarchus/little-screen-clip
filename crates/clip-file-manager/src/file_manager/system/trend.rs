//! One optional, inspector-local chart built exclusively from accepted refreshes.
use super::{
    Document,
    details::local_time,
    overview::{Comparison, Trend},
};
use crate::{file_manager::display_path, ui_appearance::WorkbenchColors};
use egui::{RichText, Sense, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;

pub(super) fn selector(ui: &mut Ui, doc: &Document, comparison: &mut Comparison) {
    if comparison.numeric_rows.is_empty() {
        return;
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
        draw(ui, trend, low.value, high.value, colors);
    }
}

fn draw(ui: &mut Ui, trend: &Trend, low: f64, high: f64, colors: WorkbenchColors) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 72.0), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 4.0, colors.panel);
    let start = trend.samples[0].time;
    let span = (trend.samples.back().unwrap().time - start).max(1);
    let mut plot = rect.shrink2(vec2(9.0, 8.0));
    plot.max.y -= 16.0;
    for y in [plot.top(), plot.bottom()] {
        painter.hline(plot.x_range(), y, (1.0, colors.border_subtle));
    }
    let mut previous = None;
    let mut nearest = None;
    let mut distance = f32::INFINITY;
    for sample in &trend.samples {
        let x = (sample.time - start) as f32 / span as f32;
        let y = if high > low {
            ((high - sample.value) / (high - low)) as f32
        } else {
            0.5
        };
        let point = plot.lerp_inside(vec2(x, y));
        if let Some(from) = previous
            && !sample.gap_before
        {
            painter.line_segment([from, point], (1.6, colors.accent));
        }
        painter.circle_filled(point, 2.5, colors.accent);
        if let Some(cursor) = response.hover_pos() {
            let dx = (point.x - cursor.x).abs();
            if dx < distance {
                nearest = Some((point, sample));
                distance = dx;
            }
        }
        previous = Some(point);
    }
    for (x, anchor, time) in [
        (plot.left(), egui::Align2::LEFT_BOTTOM, start),
        (plot.right(), egui::Align2::RIGHT_BOTTOM, start + span),
    ]
    .into_iter()
    .take(trend.samples.len())
    {
        painter.text(
            pos2(x, rect.bottom() - 2.0),
            anchor,
            local_time(time),
            egui::FontId::monospace(11.0),
            colors.text_secondary,
        );
    }
    if let Some((point, sample)) = nearest {
        painter.vline(point.x, plot.y_range(), (1.0, colors.text_secondary));
        painter.circle_filled(point, 4.0, colors.text_primary);
        response.on_hover_text(format!("{} · {}", local_time(sample.time), sample.display));
    }
}
