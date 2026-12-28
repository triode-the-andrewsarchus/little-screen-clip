mod controls;
mod levels;
mod scale;

use super::{Document, Kind, Point, Series, Telemetry};
use crate::system::overview::{Comparison, Focus, visual};
use crate::system::{
    model::Outcome,
    strip::{line, map_panel},
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Sense, Ui, pos2, vec2};
use levels::Levels;
use little_clip_core::palette::AppPalette;
use scale::Scale;

impl Telemetry {
    // Match native units so a derived percentage never receives a raw PWM trace.
    pub(in crate::system) fn sensor_fields<'a>(
        &'a self,
        doc: &'a Document,
        indices: &'a [usize],
    ) -> impl Iterator<Item = &'a super::Fact> {
        indices.iter().map(|&i| &doc.facts[i]).filter(|fact| {
            if !matches!(self.kind, Kind::Hwmon | Kind::Thermal) {
                return false;
            }
            let Some(super::Value::Measurement { value, unit }) = &fact.semantic else {
                return false;
            };
            self.series.iter().any(|row| {
                let point = &row.current;
                fact.source == point.source && point.unit == *unit && point.value == Some(*value)
            })
        })
    }
}

fn tooltip(row: &Series) -> String {
    let mut text = row.label.clone();
    for point in std::iter::once(&row.current).chain(&row.markers) {
        text.push_str(&format!(
            "\n{}: {} · {}{}\n{} · observed {} ms ago",
            point.label,
            point.display,
            point.outcome,
            if point.retained {
                " (last observation)"
            } else {
                ""
            },
            point.source.display(),
            super::super::model::now_ms().saturating_sub(point.observed_ms)
        ));
    }
    for note in &row.notes {
        text.push_str(&format!("\n{note}"));
    }
    text
}

fn cell(ui: &mut Ui, rect: Rect, data: &Telemetry, row: &Series, index: usize, c: WorkbenchColors) {
    map_panel(ui, rect, c, None);
    let body = rect.shrink2(vec2(7.0, 0.0));
    let color = if row.alarm {
        c.danger
    } else {
        c.text_secondary
    };
    let label = if row.alarm {
        format!("Alarm · {}", row.label)
    } else {
        row.label.clone()
    };
    let display = row.current.caption(Some(&row.label));
    let scale = Scale::for_row(data, row);
    if let Some(value) = capacity(row) {
        let (caption, bar) = body.split_top_bottom_at_fraction(0.44);
        line(ui, caption, &display, 13.0, c.text_primary);
        battery(ui, bar, c, value);
    } else if rect.width() >= 380.0
        && let Some(scale) = scale
    {
        let (reading, diagram) = body.split_left_right_at_fraction(0.32);
        let (name, value) = reading.split_top_bottom_at_fraction(0.42);
        line(ui, name, &label, 11.5, color);
        line(ui, value, &display, 15.5, c.text_primary);
        let (legend, plot) = diagram.split_top_bottom_at_fraction(0.46);
        let markers = if row.markers.is_empty() {
            scale.caption(&row.current.unit)
        } else {
            marker_text(row)
        };
        line(ui, legend, &markers, 12.0, c.text_secondary);
        scale.draw(ui, plot, row, c);
    } else if row.current.value.is_none() && !row.markers.is_empty() {
        let (name, rest) = body.split_top_bottom_at_fraction(0.32);
        let (value, plot) = rest.split_top_bottom_at_fraction(0.51);
        line(ui, name, &label, 11.0, color);
        line(ui, value, &display, 12.0, c.text_primary);
        line(ui, plot, &marker_text(row), 11.0, c.text_secondary);
    } else {
        let (name, rest) = body.split_top_bottom_at_fraction(0.37);
        line(ui, name, &label, 11.5, color);
        if !scale.is_some_and(|scale| scale.compact(ui, rest, row, &display, c)) {
            line(ui, rest, &display, 15.0, c.text_primary);
        }
    }
    if !clip_ui::ui_ext::popup_open(ui.ctx()) {
        ui.interact(
            rect,
            ui.scope_id()
                .with(("telemetry-series", index, &row.current.source)),
            Sense::hover(),
        )
        .on_hover_ui(|ui| {
            ui.label(tooltip(row));
            if let Some(scale) = scale {
                ui.weak(scale.caption(&row.current.unit));
            }
        });
    }
}

fn marker_text(row: &Series) -> String {
    row.markers
        .iter()
        .map(|point| point.caption(Some(&row.label)))
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    data: &Telemetry,
    colors: WorkbenchColors,
    _palette: &AppPalette,
    doc: &Document,
) {
    if let Some(levels) = Levels::read(doc, data) {
        levels.strip(ui, rect, colors);
        return;
    }
    if controls::strip(ui, rect, doc, data, colors) {
        return;
    }
    let count = data
        .series
        .len()
        .min(((rect.width() / 165.0) as usize).clamp(1, 4));
    if count == 0 {
        line(
            ui,
            rect,
            "No measurement available",
            12.0,
            colors.text_secondary,
        );
        return;
    }
    let width = rect.width() / count as f32;
    let alarms = data.series.iter().filter(|row| row.alarm);
    let others = data.series.iter().filter(|row| !row.alarm);
    for (index, row) in alarms.chain(others).take(count).enumerate() {
        let cell_rect = Rect::from_min_size(
            pos2(rect.left() + index as f32 * width, rect.top()),
            vec2(width - 4.0, rect.height()),
        );
        cell(ui, cell_rect, data, row, index, colors);
    }
}

pub fn inspector(
    ui: &mut Ui,
    data: &Telemetry,
    c: WorkbenchColors,
    _palette: &AppPalette,
    doc: &Document,
    focus: &mut Focus,
    comparison: &Comparison,
) -> bool {
    let supply = matches!(data.kind, Kind::Power) && doc.selected_fact().is_none();
    ui.horizontal_wrapped(|ui| {
        if supply {
            ui.heading(&data.summary);
        } else {
            ui.heading("Measurements and limits");
        }
        if data.coverage != Outcome::Observed {
            ui.colored_label(c.warning, format!("Partial · {}", data.coverage));
        }
    });
    if let Some(levels) = Levels::read(doc, data) {
        visual::panel(ui, c, |ui| levels.inspector(ui, c, focus));
        return true;
    }
    if !controls::inspector(ui, doc, data, c, focus) {
        if data.series.is_empty() {
            if !supply {
                ui.weak(&data.summary);
            }
            return false;
        }
        if matches!(data.kind, Kind::Hwmon) && doc.selected_fact().is_none() {
            ui.label(&data.summary);
        }
    }
    channels(ui, data, doc, c, focus, comparison, supply);
    true
}

/// Compact the supply's instantaneous readings above the per-channel plots.
/// Individual attribute viewers keep their selected reading and references.
fn channels(
    ui: &mut Ui,
    data: &Telemetry,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
    comparison: &Comparison,
    supply: bool,
) {
    let meter = |row: &Series| supply && controls::electrical_reading(row);
    if supply {
        let values = data
            .series
            .iter()
            .filter(|row| meter(row))
            .map(|row| {
                (
                    row.label.as_str(),
                    row.current.display.as_str(),
                    row.label.as_str(),
                )
            })
            .collect::<Vec<_>>();
        if !values.is_empty() {
            visual::panel(ui, c, |ui| visual::metrics(ui, c, focus, &values));
        }
    }
    for (index, row) in data
        .series
        .iter()
        .enumerate()
        .filter(|(_, row)| !meter(row))
    {
        ui.push_id((&row.current.source, index), |ui| {
            visual::panel(ui, c, |ui| {
                measurement(ui, data, row, doc, c, focus);
                for note in &row.notes {
                    if note.starts_with("Trigger/choices") || note.starts_with("Source attribute") {
                        continue;
                    }
                    ui.colored_label(c.text_secondary, note);
                }
                history(ui, row, c, comparison);
            });
        });
    }
}
fn measurement(
    ui: &mut Ui,
    data: &Telemetry,
    row: &Series,
    doc: &Document,
    c: WorkbenchColors,
    focus: &mut Focus,
) {
    if let Some(fields) = controls::supply_fields(doc, data, row) {
        visual::metrics(ui, c, focus, &fields);
        return;
    }
    let selected = doc
        .selected_fact()
        .is_some_and(|fact| fact.source == row.current.source);
    if !selected || row.markers.is_empty() {
        reading(ui, row, c, focus);
    } else if row.alarm {
        ui.colored_label(c.danger, "Reported alarm");
    }
    if !power_plot(ui, row, c) {
        reference_plot(ui, data, row, c);
    }
}

fn reading(ui: &mut Ui, row: &Series, c: WorkbenchColors, focus: &mut Focus) {
    let point = &row.current;
    ui.horizontal_wrapped(|ui| {
        if row.alarm {
            ui.colored_label(c.danger, "Reported alarm");
        }
        let label = if row.label == "Capacity" {
            &point.label
        } else {
            &row.label
        };
        ui.strong(label).on_hover_ui(|ui| {
            ui.label(tooltip(row));
        });
        let color = if point.retained || point.outcome != Outcome::Observed {
            c.warning
        } else {
            c.text_primary
        };
        ui.label(
            egui::RichText::new(point.caption(Some(label)))
                .size(22.0)
                .color(color),
        );
        if let Some(name) = point.source.file_name().and_then(|n| n.to_str())
            && ui
                .small_button("Show field")
                .on_hover_text(point.source.to_string_lossy())
                .clicked()
        {
            focus.query = name.into();
        }
    });
}

fn reference_plot(ui: &mut Ui, data: &Telemetry, row: &Series, c: WorkbenchColors) {
    if let Some(scale) = Scale::for_row(data, row) {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        scale.draw(ui, rect, row, c);
        response.on_hover_ui(|ui| {
            ui.label(tooltip(row));
        });
        ui.horizontal_wrapped(|ui| {
            ui.small(scale.caption(&row.current.unit));
            clip_ui::ui_ext::legend_item(ui, c.accent, "Reading");
            if row.references().next().is_some() {
                clip_ui::ui_ext::legend_item(ui, c.text_secondary, "Reference");
            }
        });
    }
    if row.markers.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        for marker in &row.markers {
            if matches!(data.kind, Kind::Powercap)
                && marker.source.ends_with("max_energy_range_uj")
                && !marker.retained
                && marker.outcome == Outcome::Observed
            {
                continue;
            }
            let display = marker.caption(Some(&row.label));
            if let Some(distance) = scale::distance(&row.current, marker) {
                ui.vertical(|ui| {
                    ui.strong(display)
                        .on_hover_text(marker.source.to_string_lossy());
                    ui.small(distance);
                });
            } else {
                ui.label(display)
                    .on_hover_text(marker.source.to_string_lossy());
            }
        }
    });
}

fn capacity(row: &Series) -> Option<f64> {
    if row.label != "Capacity" || row.current.unit != "%" {
        return None;
    }
    row.current
        .fresh_value()
        .filter(|v| (0.0..=100.0).contains(v))
}

fn battery(ui: &Ui, rect: Rect, c: WorkbenchColors, value: f64) {
    let bar = rect.shrink2(vec2(4.0, 3.0));
    if bar.width() > 9.0 && bar.height() > 8.0 {
        ui.painter()
            .rect_stroke(bar, 4.0, (1.5, c.text_secondary), egui::StrokeKind::Inside);
        let inner = bar.shrink(3.0);
        let fill = inner.split_left_right_at_fraction(value as f32 / 100.0).0;
        if fill.is_positive() {
            ui.painter().rect_filled(fill, 2.0, c.accent);
        }
        ui.painter().vline(
            bar.right() + 2.0,
            bar.y_range().shrink(bar.height() * 0.32),
            (3.0, c.text_secondary),
        );
    }
}

fn power_plot(ui: &mut Ui, row: &Series, c: WorkbenchColors) -> bool {
    if let Some(value) = capacity(row) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        battery(ui, rect, c, value);
        return true;
    }
    if !matches!(row.current.unit.as_str(), "Wh" | "Ah") || row.markers.is_empty() {
        return false;
    }
    let points = std::iter::once(&row.current).chain(&row.markers);
    let readings: Option<Vec<_>> = points
        .map(|point| {
            if point.unit != row.current.unit {
                return None;
            }
            let value = point.fresh_value().filter(|v| *v >= 0.0)?;
            Some((point.label.as_str(), value, point.display.as_str()))
        })
        .collect();
    let Some(values) = readings else {
        return false;
    };
    let max = values.iter().map(|v| v.1).fold(0.0, f64::max);
    visual::measures(ui, c, &values, max);
    true
}

fn history(ui: &mut Ui, row: &Series, c: WorkbenchColors, comparison: &Comparison) {
    let Some(trend) = comparison
        .recent
        .iter()
        .find(|t| t.field.source == row.current.source)
    else {
        return;
    };
    if trend.samples.len() < 2 {
        return;
    }
    let min = trend
        .samples
        .iter()
        .min_by(|a, b| a.value.total_cmp(&b.value))
        .unwrap();
    let max = trend
        .samples
        .iter()
        .max_by(|a, b| a.value.total_cmp(&b.value))
        .unwrap();
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Recent readings");
        ui.weak(format!("Low {}   ·   High {}", min.display, max.display));
        if trend.unavailable {
            ui.colored_label(c.warning, "Last observation");
        }
    });
    trend.chart(ui, c, min.value, max.value);
}
