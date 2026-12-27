use super::Cpu;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, FontId, Rect, Sense, Ui, pos2, vec2};
pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    cpu: &Cpu,
    colors: WorkbenchColors,
    palette: &little_clip_core::palette::AppPalette,
) {
    membership_map(ui, rect, cpu, cpu.focus, colors, palette);
}

fn membership_map(
    ui: &mut Ui,
    rect: Rect,
    cpu: &Cpu,
    membership: Option<usize>,
    colors: WorkbenchColors,
    palette: &little_clip_core::palette::AppPalette,
) {
    let missing = cpu.bins.is_empty().then_some("CPU membership unavailable");
    let Some(painter) = super::super::strip::map_panel(ui, rect, colors, missing) else {
        return;
    };
    let max_rows = (rect.height() / 8.0).floor().max(1.0) as usize;
    let columns = ((rect.width() / 25.0).floor() as usize).max(cpu.bins.len().div_ceil(max_rows));
    let rows = cpu.bins.len().div_ceil(columns);
    let columns = cpu.bins.len().div_ceil(rows);
    for (index, bin) in cpu.bins.iter().enumerate() {
        let width = rect.width() / columns.min(cpu.bins.len()) as f32;
        let height = rect.height() / rows as f32;
        let cell = Rect::from_min_size(
            pos2(
                rect.left() + (index % columns) as f32 * width,
                rect.top() + (index / columns) as f32 * height,
            ),
            vec2(width, height),
        )
        .shrink(width.min(height).min(4.0) * 0.25);
        let online = bin.counts.first().copied().flatten();
        let focus = membership.and_then(|index| bin.counts.get(index).copied().flatten());
        let color = match (focus, online) {
            (Some(count), _) if count > 0 => colors
                .accent
                .gamma_multiply(0.25 + 0.75 * count as f32 / bin.total.max(1) as f32),
            (_, Some(0)) => colors.recessed,
            (_, Some(count)) => colors
                .text_secondary
                .gamma_multiply(0.25 + 0.75 * count as f32 / bin.total.max(1) as f32),
            _ => colors.text_secondary.gamma_multiply(0.2),
        };
        let fill = if cpu.retained {
            color.gamma_multiply(0.5)
        } else {
            color
        };
        painter.rect_filled(cell, 2.0, fill);
        let foreground = clip_ui::ui_ext::contrast_text_c32_on(
            fill,
            colors.panel,
            Some(colors.text_primary),
            palette,
        );
        if bin.selected {
            painter.rect_stroke(
                cell,
                2.0,
                egui::Stroke::new(2.0_f32, foreground),
                egui::StrokeKind::Middle,
            );
        }
        if bin.total == 1
            && cell.height() >= 13.0
            && cell.width() > 6.5 * bin.first.to_string().len() as f32
        {
            painter.text(
                cell.center(),
                Align2::CENTER_CENTER,
                bin.first.to_string(),
                FontId::monospace(10.0),
                foreground,
            );
        }
        let mut tooltip = format!(
            "CPUs {}–{} · {} logical IDs in this cell",
            bin.first, bin.last, bin.total
        );
        for (label, count) in cpu.memberships.iter().zip(&bin.counts) {
            tooltip.push_str(&format!(
                "\n{label}: {}",
                count.map_or_else(
                    || "unavailable".into(),
                    |count| format!("{count}/{}", bin.total)
                )
            ));
        }
        tooltip.push_str(&format!(
            "\nCoverage: {}{}",
            cpu.coverage,
            if cpu.retained {
                " · last observation"
            } else {
                ""
            }
        ));
        if !clip_ui::ui_ext::popup_open(ui.ctx()) {
            ui.interact(
                cell,
                ui.scope_id().with(("cpu-membership", index)),
                Sense::hover(),
            )
            .on_hover_text(tooltip);
        }
    }
}
pub fn inspector(
    ui: &mut Ui,
    cpu: &Cpu,
    colors: WorkbenchColors,
    palette: &little_clip_core::palette::AppPalette,
) {
    ui.heading("CPU membership");
    ui.label(&cpu.summary);
    let choice = ui.make_persistent_id(("cpu-membership-set", &cpu.memberships));
    let mut selected = ui
        .data(|data| data.get_temp::<usize>(choice))
        .or(cpu.focus)
        .or(Some(0));
    ui.horizontal_wrapped(|ui| {
        for (index, label) in cpu.memberships.iter().enumerate() {
            let count = (!cpu.bins.is_empty()).then(|| cpu.count(index)).flatten();
            let number = count.map_or_else(|| "—".into(), |n| n.to_string());
            let response = ui.add_enabled(
                count.is_some(),
                clip_ui::buttons::selection_button(
                    None,
                    format!("{label}  {number}"),
                    selected == Some(index),
                    palette,
                ),
            );
            if response
                .on_disabled_hover_text("Membership unavailable")
                .clicked()
            {
                selected = Some(index);
                ui.data_mut(|data| data.insert_temp(choice, index));
            }
        }
    });
    let rows = (cpu.bins.len() as f32 / (ui.available_width() / 25.0).floor().max(1.0)).ceil();
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), (rows * 25.0).clamp(40.0, 200.0)),
        Sense::hover(),
    );
    membership_map(ui, rect, cpu, selected, colors, palette);
    ui.horizontal_wrapped(|ui| {
        clip_ui::ui_ext::legend_item(ui, colors.accent, "Highlighted set");
        clip_ui::ui_ext::legend_item(ui, colors.text_secondary, "Other online CPUs");
        clip_ui::ui_ext::legend_item(ui, colors.recessed, "Offline");
        if cpu.bins.iter().any(|b| b.selected) {
            ui.small("Outline · selected CPU");
        }
        if cpu.bins.iter().any(|b| b.total > 1) {
            ui.small("Grouped IDs · hover for counts");
        }
        ui.small(format!(
            "Coverage · {}{}",
            cpu.coverage,
            if cpu.retained {
                " · last observation"
            } else {
                ""
            }
        ));
    });
}
