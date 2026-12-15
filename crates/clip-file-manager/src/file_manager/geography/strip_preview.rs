//! Bounded geography loading and painting for file-list previews.

use super::{
    labels::show_position,
    overlay::{self, Hit},
    strips::{self, Strips},
};
use crate::{
    file_manager::{filesystem::Entry, media::PreviewData, shelf::preview::Ready, ui},
    icons::Icon,
    ui_appearance::WorkbenchColors,
};
use little_clip_core::geography::Document;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) fn read(path: &Path, token: &AtomicBool) -> Result<Document, String> {
    if token.load(Ordering::Relaxed) {
        return Err("Geography opening cancelled".into());
    }
    let result = Document::from_path(path);
    if token.load(Ordering::Relaxed) {
        return Err("Geography opening cancelled".into());
    }
    result
}

pub(in crate::file_manager) struct Preview {
    pub(super) document: Document,
    overlay: overlay::Overlay,
    context: Option<little_clip_core::geography::preview::Context>,
}

pub(in crate::file_manager) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "Geography".into(), Icon::Image);
    match read(path, token) {
        Ok(mut document) => {
            data.detail = format!(
                "{} shapes · {} positions",
                document.shape_count(),
                document.points
            );
            // Keep source-order indices while retaining only bounded drawing data in row caches.
            document.features.truncate(32);
            let mut remaining = 512;
            for feature in &mut document.features {
                feature.name = feature.name.chars().take(80).collect();
                feature.properties.clear();
                feature.paths.truncate(32);
                for path in &mut feature.paths {
                    let step = path.len().div_ceil(remaining.max(1)).max(1);
                    *path = path
                        .iter()
                        .step_by(step)
                        .take(remaining)
                        .cloned()
                        .map(|mut sample| {
                            sample.point.time = String::new();
                            sample
                        })
                        .collect();
                    remaining = remaining.saturating_sub(path.len());
                }
                feature.paths.retain(|path| !path.is_empty());
            }
            document.samples = document
                .features
                .iter()
                .flat_map(|feature| &feature.paths)
                .map(Vec::len)
                .sum();
            document.title = String::new();
            document.notes.clear();
            data.payload =
                crate::file_manager::media::PreviewPayload::Geography(Arc::new(Preview {
                    overlay: overlay::Overlay::prepare(&document, false),
                    context: document
                        .geographic_bounds
                        .map(little_clip_core::geography::preview::Context::new),
                    document,
                }));
        }
        Err(error) => data.detail = error,
    }
    data
}

fn paint_strip_map(
    ui: &egui::Ui,
    rect: egui::Rect,
    preview: &Preview,
    maps: &mut Strips,
    colors: WorkbenchColors,
) -> Option<Hit> {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 3.0, colors.recessed);
    let context = preview.context.filter(|_| rect.is_positive())?;
    let camera = context.camera([rect.width(), rect.height()]);
    maps.paint(ui, rect, camera, context.city.is_none());
    let pointer = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|_| ui::preview_hovered(ui, rect));
    let projection = overlay::Projection {
        camera: &camera,
        rect,
        offset: 0.0,
        draped: None,
    };
    let hit = preview
        .overlay
        .paint_copy(&painter, projection, None, colors, pointer);
    if let Some(city) = context.city {
        strips::paint_city(&painter, rect, camera, city);
    }
    let hit = hit?.sample;
    let sample = &preview.document.features[hit.feature].paths[hit.path][hit.point];
    show_position(ui, &preview.document.features[hit.feature].name, sample);
    Some(hit)
}

pub(in crate::file_manager) fn show_list(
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
    let map = egui::Rect::from_min_max(
        rect.min,
        egui::pos2(rect.left() + rect.width().min(240.0), rect.bottom()),
    );
    let mut hovered = paint_strip_map(ui, map, preview, maps, colors).map(|hit| hit.feature);
    let mut x = map.right() + 4.0;
    for (index, feature) in preview.document.features.iter().enumerate().take(4) {
        let width = 180.0;
        if x + width > rect.right() {
            break;
        }
        let card = egui::Rect::from_min_size(
            egui::pos2(x, rect.top() + 4.0),
            egui::vec2(width, rect.height() - 8.0),
        );
        let painter = ui.painter().with_clip_rect(card);
        painter.rect_filled(card, 3.0, colors.accent.gamma_multiply(0.18));
        painter.text(
            card.left_top() + egui::vec2(5.0, 3.0),
            egui::Align2::LEFT_TOP,
            &feature.name,
            egui::TextStyle::Body.resolve(ui.style()),
            colors.text_primary,
        );
        painter.text(
            card.left_top() + egui::vec2(5.0, 26.0),
            egui::Align2::LEFT_TOP,
            format!("{} positions", feature.points),
            egui::TextStyle::Small.resolve(ui.style()),
            colors.text_secondary,
        );
        if ui::preview_hovered(ui, card) {
            hovered = Some(index);
        }
        x += width + 4.0;
    }
    hovered
}
