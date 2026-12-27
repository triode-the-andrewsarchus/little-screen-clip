//! Desktop adapters for kernel-interface previews and inspection.
mod details;
mod inspector;
mod trend;
use super::{filesystem::Entry, shelf::preview::Ready};
use crate::ui_appearance::WorkbenchColors;
pub(crate) use clip_system::*;
pub(super) use inspector::{BrowserTarget, Inspector};
use std::path::Path;

pub(super) fn load(
    path: &Path,
    token: &std::sync::atomic::AtomicBool,
) -> super::media::PreviewData {
    let mut data = super::media::PreviewData::new(
        String::new(),
        "System interface".into(),
        crate::icons::Icon::Settings,
    );
    match cache::preview(path, token) {
        Ok(document) => {
            data.detail = document.title.clone();
            data.system = Some(document);
        }
        Err(error) => data.detail = error,
    }
    data
}
pub(super) fn show(
    ui: &mut egui::Ui,
    row: egui::Rect,
    entry: &Entry,
    columns: Option<super::ui::ListColumns>,
    ready: Option<&Ready>,
    colors: WorkbenchColors,
    palette: &little_clip_core::palette::AppPalette,
) {
    let body = super::ui::information_strip(
        ui,
        row,
        entry,
        ready
            .filter(|r| r.data.system.is_some())
            .map_or("System interface", |r| r.data.detail.as_str()),
        columns,
        colors,
    );
    let icon = egui::Rect::from_min_size(body.min, egui::vec2(body.height(), body.height()));
    let hovered = !super::ui::popup_open(ui.ctx()) && ui.rect_contains_pointer(icon);
    if hovered {
        ui.painter()
            .rect_filled(icon.shrink(4.0), 5.0, colors.hover);
    }
    crate::icons::Icon::Eye.paint(
        ui.painter(),
        icon.shrink(18.0),
        if hovered {
            colors.link
        } else {
            colors.text_secondary
        },
    );
    if !super::ui::popup_open(ui.ctx()) {
        ui.interact(
            icon,
            egui::Id::unique(("system-inspection-icon", &entry.path)),
            egui::Sense::hover(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Inspect system object");
    }
    let text = egui::Rect::from_min_max(egui::pos2(icon.right() + 10.0, body.top()), body.max);
    if let Some(document) = ready.and_then(|r| r.data.system.as_ref()) {
        let mut strip_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(("system-strip", &entry.path))
                .max_rect(text),
        );
        strip_ui.shrink_clip_rect(text);
        strip::paint(&mut strip_ui, text, document, colors, palette);
    } else {
        ui.painter()
            .with_clip_rect(text.intersect(ui.clip_rect()))
            .text(
                text.left_center(),
                egui::Align2::LEFT_CENTER,
                ready.map_or("Inspecting metadata…", |r| r.data.detail.as_str()),
                egui::FontId::proportional(13.0),
                if ready.is_some() {
                    colors.warning
                } else {
                    colors.text_secondary
                },
            );
    }
}
