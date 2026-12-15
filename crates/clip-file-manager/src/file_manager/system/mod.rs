//! Desktop adapters for kernel-interface previews and inspection.
mod inspector;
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
        ready.map_or("System interface", |r| r.data.detail.as_str()),
        columns,
        colors,
    );
    let icon = egui::Rect::from_min_size(body.min, egui::vec2(body.height(), body.height()));
    crate::icons::Icon::Eye.paint(ui.painter(), icon.shrink(15.0), colors.text_secondary);
    if !super::ui::popup_open(ui.ctx()) {
        ui.interact(
            icon,
            egui::Id::unique(("system-inspection-icon", &entry.path)),
            egui::Sense::hover(),
        )
        .on_hover_text("Inspect system object");
    }
    let text = egui::Rect::from_min_max(egui::pos2(icon.right() + 10.0, body.top()), body.max);
    let mut summary = ready
        .and_then(|r| r.data.system.as_ref())
        .map(|document| document.summary())
        .unwrap_or_else(|| {
            ready
                .map_or("Inspecting metadata…", |r| r.data.detail.as_str())
                .into()
        });
    if let Some(document) = ready.and_then(|r| r.data.system.as_ref()) {
        let age = model::now_ms().saturating_sub(document.observed_ms) / 1000;
        if let Some(status) = document.observation_status(
            std::time::Duration::from_secs(age),
            std::time::Duration::from_secs(10),
        ) {
            summary = format!("{status} ({age}s old) · {summary}");
        }
    }
    if let Some(storage) = ready
        .and_then(|ready| ready.data.system.as_ref())
        .and_then(|document| document.storage.as_ref())
    {
        let strip = egui::Rect::from_min_max(egui::pos2(text.left(), text.top() + 25.0), text.max);
        storage::paint(ui, strip, storage, palette);
    }
    if let Some(data) = ready
        .and_then(|ready| ready.data.system.as_ref())
        .and_then(|document| document.telemetry.as_ref())
    {
        telemetry::paint(
            ui,
            egui::Rect::from_min_max(egui::pos2(text.left(), text.top() + 25.0), text.max),
            data,
            colors,
            palette,
        );
    }
    if let Some(cpu) = ready
        .and_then(|ready| ready.data.system.as_ref())
        .and_then(|document| document.cpu.as_ref())
    {
        cpu::paint(
            ui,
            egui::Rect::from_min_max(egui::pos2(text.left(), text.top() + 25.0), text.max),
            cpu,
            colors,
            palette,
        );
    }
    if let Some(topology) = ready
        .and_then(|ready| ready.data.system.as_ref())
        .and_then(|document| document.topology.as_ref())
    {
        buses::paint(
            ui,
            egui::Rect::from_min_max(egui::pos2(text.left(), text.top() + 25.0), text.max),
            topology,
            colors,
        );
    }
    if let Some(data) = ready
        .and_then(|ready| ready.data.system.as_ref())
        .and_then(|document| document.numa.as_ref())
    {
        numa::paint(
            ui,
            egui::Rect::from_min_max(egui::pos2(text.left(), text.top() + 25.0), text.max),
            data,
            colors,
            palette,
        );
    }
    let label_y = if ready
        .and_then(|ready| ready.data.system.as_ref())
        .is_some_and(|document| {
            document.storage.is_some()
                || document.topology.is_some()
                || document.cpu.is_some()
                || document.telemetry.is_some()
                || document.numa.is_some()
        }) {
        text.top() + 10.0
    } else {
        text.center().y
    };
    ui.painter()
        .with_clip_rect(text.intersect(ui.clip_rect()))
        .text(
            egui::pos2(text.left(), label_y),
            egui::Align2::LEFT_CENTER,
            summary,
            egui::FontId::proportional(13.0),
            colors.text_secondary,
        );
}
