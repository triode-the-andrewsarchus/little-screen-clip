use super::{Point, Series, Telemetry};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Rect, Sense, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;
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
fn position(point: &Point, range: (f64, f64), rect: Rect) -> Option<f32> {
    point.value.filter(|value| value.is_finite()).map(|value| {
        rect.left()
            + (((value - range.0) / (range.1 - range.0)).clamp(0.0, 1.0) as f32) * rect.width()
    })
}
fn caption(point: &Point, series: &str) -> String {
    let status = if point.retained { "Last · " } else { "" };
    if point.label == series || point.label == "Full/design estimate" {
        format!("{status}{}", point.display)
    } else {
        format!("{status}{}: {}", point.label, point.display)
    }
}

fn scale(ui: &Ui, rect: Rect, row: &Series, colors: WorkbenchColors) {
    let Some(range) = row
        .range
        .filter(|(min, max)| min.is_finite() && max.is_finite() && min < max)
    else {
        return;
    };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let bar = rect.shrink2(vec2(4.0, 4.0));
    if !bar.is_positive() {
        return;
    }
    painter.rect_filled(bar, 2.0, colors.recessed);
    for marker in row
        .markers
        .iter()
        .filter(|marker| marker.unit == row.current.unit)
    {
        if let Some(x) = position(marker, range, bar) {
            let color = if marker.retained {
                colors.text_muted
            } else {
                colors.text_secondary
            };
            painter.vline(x, bar.y_range().expand(2.0), (1.5, color));
        }
    }
    if let Some(x) = position(&row.current, range, bar) {
        let color = if row.alarm {
            colors.danger
        } else {
            colors.accent
        };
        let color = if row.current.retained {
            color.gamma_multiply(0.5)
        } else {
            color
        };
        let point = pos2(x, bar.center().y);
        painter.circle_filled(point, 4.0, color);
        painter.circle_stroke(point, 4.0, (1.0, colors.text_primary));
    }
}

fn cell(ui: &mut Ui, rect: Rect, row: &Series, index: usize, colors: WorkbenchColors) {
    use super::super::strip::line;
    ui.painter().rect_filled(rect, 3.0, colors.panel);
    let body = rect.shrink2(vec2(6.0, 0.0));
    let (name, rest) = body.split_top_bottom_at_fraction(0.32);
    let (value, plot) = rest.split_top_bottom_at_fraction(0.51);
    let color = if row.alarm {
        colors.danger
    } else {
        colors.text_secondary
    };
    let label = if row.alarm {
        format!("Alarm · {}", row.label)
    } else {
        row.label.clone()
    };
    line(ui, name, &label, 11.0, color);
    let display = caption(&row.current, &row.label);
    if row.current.value.is_none() && !row.markers.is_empty() {
        line(ui, value, &display, 12.0, colors.text_primary);
        let states = row
            .markers
            .iter()
            .map(|point| caption(point, &row.label))
            .collect::<Vec<_>>()
            .join(" · ");
        line(ui, plot, &states, 11.0, colors.text_secondary);
    } else if row.range.is_some() {
        line(ui, value, &display, 12.0, colors.text_primary);
        scale(ui, plot, row, colors);
    } else {
        line(ui, rest, &display, 14.0, colors.text_primary);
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
        });
    }
}

pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    data: &Telemetry,
    colors: WorkbenchColors,
    _palette: &AppPalette,
) {
    let count = data
        .series
        .len()
        .min(((rect.width() / 165.0) as usize).clamp(1, 4));
    if count == 0 {
        super::super::strip::line(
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
        cell(
            ui,
            Rect::from_min_size(
                pos2(rect.left() + index as f32 * width, rect.top()),
                vec2(width - 4.0, rect.height()),
            ),
            row,
            index,
            colors,
        );
    }
}

pub fn inspector(ui: &mut Ui, data: &Telemetry, colors: WorkbenchColors, _palette: &AppPalette) {
    ui.heading("Measurements and limits");
    ui.label(&data.summary);
    ui.horizontal_wrapped(|ui| {
        ui.small(format!("{} series · {}", data.series.len(), data.coverage));
        if data.series.iter().any(|s| s.range.is_some()) {
            clip_ui::ui_ext::legend_item(ui, colors.accent, "Reading");
            clip_ui::ui_ext::legend_item(
                ui,
                colors.text_secondary,
                "Reference values · individual scales",
            );
        }
    });
    for (index, row) in data.series.iter().enumerate() {
        ui.push_id((&row.current.source, index), |ui| {
            egui::Frame::NONE
                .fill(colors.panel)
                .inner_margin(7)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        if row.alarm {
                            ui.colored_label(colors.danger, "Reported alarm");
                        }
                        ui.strong(&row.label).on_hover_ui(|ui| {
                            ui.label(tooltip(row));
                        });
                        let color = if row.current.retained {
                            colors.warning
                        } else {
                            colors.text_primary
                        };
                        ui.label(
                            egui::RichText::new(caption(&row.current, &row.label))
                                .size(16.0)
                                .color(color),
                        );
                    });
                    if let Some((min, max)) = row.range {
                        let (rect, response) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                        scale(ui, rect, row, colors);
                        response.on_hover_ui(|ui| {
                            ui.label(tooltip(row));
                        });
                        let min = super::super::attributes::decimal(min);
                        let max = super::super::attributes::decimal(max);
                        ui.small(format!("Display span  {min} – {max} {}", row.current.unit));
                    }
                    if !row.markers.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for marker in &row.markers {
                                ui.label(caption(marker, &row.label))
                                    .on_hover_text(marker.source.display().to_string());
                            }
                        });
                    }
                    for note in &row.notes {
                        ui.colored_label(colors.text_secondary, note);
                    }
                });
        });
    }
}
