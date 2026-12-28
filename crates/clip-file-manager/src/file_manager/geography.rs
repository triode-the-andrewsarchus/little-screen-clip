//! Files adapts shared geography previews to browser rows.
use super::{
    filesystem::Entry,
    media::{PreviewData, PreviewPayload},
    shelf::preview::Ready,
    ui,
};
use crate::{icons::Icon, ui_appearance::WorkbenchColors};
pub(super) use clip_studios::geography::{Preview, Strips, Viewer};
use std::{
    path::Path,
    sync::{Arc, atomic::AtomicBool},
};

pub(super) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "Geography".into(), Icon::Image);
    match clip_studios::geography::load(path, token) {
        Ok((detail, preview)) => {
            data.detail = detail;
            data.payload = PreviewPayload::Geography(Arc::new(preview));
        }
        Err(error) => data.detail = error,
    }
    data
}

pub(super) fn show_list(
    ui: &mut egui::Ui,
    row: egui::Rect,
    entry: &Entry,
    columns: ui::ListColumns,
    ready: Option<&Ready>,
    maps: &mut Strips,
    colors: WorkbenchColors,
) -> Option<usize> {
    let rect = ui::information_strip(
        ui,
        row,
        entry,
        ready.map_or("Geographic paths", |r| &r.data.detail),
        Some(columns),
        colors,
    );
    ui.painter().rect_filled(rect, 3.0, colors.recessed);
    let preview = ready.and_then(|r| r.data.geography())?;
    clip_studios::geography::show_list(ui, rect, preview, maps, colors)
}
