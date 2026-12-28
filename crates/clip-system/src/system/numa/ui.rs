use super::{Document, Numa, Row, resources};
use crate::system::overview::{Focus, visual};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};

impl Numa {
    pub(super) fn local_row(&self) -> Option<&Row> {
        match self.rows.as_slice() {
            [row] if self.columns.is_empty() || self.columns.as_slice() == [row.id] => Some(row),
            _ => None,
        }
    }
}
pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    data: &Numa,
    colors: WorkbenchColors,
    palette: &little_clip_core::palette::AppPalette,
    doc: &Document,
) {
    if let Some(row) = data.local_row() {
        resources::strip(ui, rect, doc, data, row, colors);
        return;
    }
    let missing = (!data.verified_mapping || data.columns.is_empty() || data.rows.is_empty())
        .then_some("NUMA distance mapping unavailable");
    let Some(painter) = super::super::strip::map_panel(ui, rect, colors, missing) else {
        return;
    };
    if rect.width() < 60.0 || rect.height() < 12.0 {
        return;
    }
    let width = (rect.width() - 42.0).max(1.0) / data.columns.len() as f32;
    let height = (rect.height() - 10.0).max(1.0) / data.rows.len() as f32;
    let scale = distance_range(data);
    for (r, row) in data.rows.iter().enumerate() {
        let y = rect.top() + 10.0 + r as f32 * height;
        if height >= 10.0 {
            painter
                .with_clip_rect(
                    Rect::from_min_size(pos2(rect.left(), y), vec2(41.0, height)).intersect(rect),
                )
                .text(
                    pos2(rect.left() + 2.0, y + height / 2.0),
                    Align2::LEFT_CENTER,
                    format!("N{}", row.id),
                    FontId::monospace(10.0),
                    colors.text_primary,
                );
        }
        for (c, id) in data.columns.iter().enumerate() {
            let value = row.values.as_ref().and_then(|v| v.get(c));
            let cell = Rect::from_min_size(
                pos2(rect.left() + 42.0 + c as f32 * width, y),
                vec2(width, height),
            )
            .intersect(rect)
            .shrink(width.min(height).min(1.0) * 0.25);
            let shade = value
                .zip(scale)
                .map(|(n, (lo, hi))| {
                    let span = hi.saturating_sub(lo).max(1);
                    let weight = f32::from(n.saturating_sub(lo)) / f32::from(span);
                    colors.accent.lerp_to_gamma(colors.warning, weight)
                })
                .unwrap_or(colors.recessed);
            distance_cell(ui, cell, row, *id, value, shade, (colors, palette));
            if r != 0 {
                continue;
            }
            let label = format!("N{id}");
            let label_width = ui.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap(label.clone(), FontId::monospace(9.0), colors.text_secondary)
                    .size()
                    .x
            });
            if width >= label_width + 2.0 {
                painter.text(
                    pos2(cell.center().x, rect.top() + 5.0),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::monospace(9.0),
                    colors.text_secondary,
                );
            }
        }
    }
}
pub fn inspector(
    ui: &mut Ui,
    data: &Numa,
    colors: WorkbenchColors,
    palette: &little_clip_core::palette::AppPalette,
    doc: &Document,
    focus: &mut Focus,
) {
    if data.local_row().is_none() {
        visual::panel(ui, colors, |ui| {
            ui.heading("NUMA distance matrix");
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Source rows → online destinations · {}",
                    data.coverage
                ));
                if data.verified_mapping
                    && let Some((lo, hi)) = distance_range(data)
                {
                    clip_ui::ui_ext::legend_item(ui, colors.accent, &format!("Near {lo}"));
                    if lo != hi {
                        clip_ui::ui_ext::legend_item(ui, colors.warning, &format!("Far {hi}"));
                    }
                }
                if data.rows.iter().any(|r| r.retained) {
                    ui.colored_label(colors.warning, "Dimmed rows · last observation");
                }
            });
            let (rect, _) = ui.allocate_exact_size(
                vec2(
                    ui.available_width(),
                    (data.rows.len() as f32 * 30.0 + 18.0).clamp(58.0, 390.0),
                ),
                Sense::hover(),
            );
            paint(ui, rect, data, colors, palette, doc);
            ui.weak("Relative distances use the kernel’s scale. Lower values mean closer nodes.");
        });
        ui.add_space(4.0);
    }
    resources::inspector(ui, doc, data, colors, focus);
}

fn distance_range(data: &Numa) -> Option<(u16, u16)> {
    let values = data
        .rows
        .iter()
        .filter_map(|row| row.values.as_ref())
        .flatten();
    Some((*values.clone().min()?, *values.max()?))
}

fn distance_cell(
    ui: &mut Ui,
    cell: Rect,
    row: &super::Row,
    column: u32,
    value: Option<&u16>,
    color: egui::Color32,
    (colors, palette): (WorkbenchColors, &little_clip_core::palette::AppPalette),
) {
    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
    let fill = if row.retained {
        color.gamma_multiply(0.5)
    } else {
        color
    };
    painter.rect_filled(cell, 1.0, fill);
    let label = value.map_or_else(|| "?".into(), u16::to_string);
    let label_width = ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(label.clone(), FontId::monospace(10.0), colors.text_primary)
            .size()
            .x
    });
    if cell.width() >= label_width + 2.0 && cell.height() >= 12.0 {
        painter.text(
            cell.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(10.0),
            clip_ui::ui_ext::contrast_text_c32_on(
                fill,
                colors.panel,
                Some(colors.text_primary),
                palette,
            ),
        );
    }
    if !clip_ui::ui_ext::popup_open(ui.ctx()) {
        ui.interact(cell,ui.scope_id().with(("numa-distance",row.id,column)),Sense::hover()).on_hover_text(format!("node{} → node{column}: {} · {}{}\nRelative distance, not measured latency · observed {} ms ago",row.id,value.map_or_else(||"unavailable".into(),u16::to_string),row.outcome,if row.retained {" · last observation"} else {""},super::super::model::now_ms().saturating_sub(row.observed_ms)));
    }
}
