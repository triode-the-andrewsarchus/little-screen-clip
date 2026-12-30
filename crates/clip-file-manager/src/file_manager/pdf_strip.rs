//! Bounded previews and page selection for visible PDF rows.
mod groups;
pub(super) mod render;
mod selection;
pub(super) mod summary;
use super::{
    filesystem::Entry,
    media::PreviewData,
    preview_copy,
    shelf::preview::{HoverRaster, Previews, Source},
};
use crate::{file_source::FileSource, icons::Icon, ui_appearance::WorkbenchColors};
pub(super) use selection::focus_id;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(super) struct Pages {
    pub(in crate::file_manager) context: super::search::PreviewContext,
    cache: Previews,
    pub(super) selection: selection::Selection,
    hover: HoverRaster,
    files: BTreeMap<PathBuf, groups::File>,
    summaries: BTreeMap<PathBuf, uuid::Uuid>,
}
impl Pages {
    #[cfg(feature = "docs")]
    pub(super) fn benchmark_busy(&self) -> bool {
        self.cache.has_pending() || self.files.values().any(groups::File::pending)
    }

    #[cfg(feature = "docs")]
    pub(super) fn benchmark_counts(&self, path: &Path) -> Option<[usize; 2]> {
        let file = self.files.get(path)?;
        let rendered = file
            .pages
            .values()
            .filter(|id| {
                self.cache
                    .get(**id)
                    .is_some_and(|ready| ready.texture.is_some())
            })
            .count();
        Some([rendered, file.pages.len()])
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        self.cache.poll(ctx);
        for file in self.files.values_mut() {
            file.poll(ctx, &mut self.cache);
        }
        self.hover.poll(ctx);
    }
    pub fn clear(&mut self) {
        self.cache.clear();
        self.hover.clear();
        self.files.clear();
        self.summaries.clear();
        self.selection = Default::default();
    }
    pub fn retain(&mut self, paths: &BTreeSet<PathBuf>) {
        self.files.retain(|path, _| paths.contains(path));
        self.summaries.retain(|path, _| paths.contains(path));
        self.hover
            .retain(|source| self.files.values().any(|file| file.identity == source));
        self.cache.retain(
            &self
                .files
                .values()
                .flat_map(|file| file.pages.values().copied())
                .chain(self.summaries.values().copied())
                .collect(),
        );
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The strip owns rendering and shares the enclosing row response"
    )]
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        row: egui::Rect,
        entry: &Entry,
        identity: uuid::Uuid,
        page_count: Option<usize>,
        colors: WorkbenchColors,
        response: &mut egui::Response,
    ) -> (Option<usize>, bool) {
        let strip = super::ui::strip_body(ui, row, Icon::Pdf, colors);
        if !strip.is_positive() {
            return (None, false);
        }
        ui.painter().rect_filled(strip, 3.0, colors.recessed);
        let Some(page_count) = page_count else {
            let label = if little_clip_core::document::is_office_document(&entry.path) {
                self.request_summary(entry, identity);
                if let Some(ready) = self.summary(&entry.path) {
                    summary::paint(ui, strip, ready, colors);
                    return (None, false);
                }
                "Document preview unavailable or loading…"
            } else {
                "PDF preview unavailable or loading…"
            };
            ui.painter().text(
                strip.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(14.0),
                colors.text_secondary,
            );
            return (None, false);
        };
        let slots = super::previews::strip_slots(
            page_count,
            ((strip.width() / 56.0).floor() as usize).clamp(3, 64),
        );
        let layout = selection::Layout {
            rect: strip,
            slots: &slots,
            count: page_count,
        };
        let width = layout.width();
        let can_select = page_count > 0 && little_clip_core::pdf::is_pdf_path(&entry.path);
        let engaged = can_select && self.selection.interact(ui, &layout, entry, response);
        let body = self.selection_body(ui, &layout, entry, colors);
        let page = self.paint_pages(ui, body, entry, (identity, slots, width), colors, engaged);
        (page, engaged)
    }

    fn selection_body(
        &mut self,
        ui: &mut egui::Ui,
        layout: &selection::Layout<'_>,
        entry: &Entry,
        colors: WorkbenchColors,
    ) -> egui::Rect {
        let mut body = layout.rect;
        let Some(selected) = self
            .selection
            .selected
            .as_ref()
            .filter(|selected| selected.matches(entry))
        else {
            return body;
        };
        if body.height() <= preview_copy::RANGE_FOOTER_HEIGHT {
            return body;
        }
        body.max.y -= preview_copy::RANGE_FOOTER_HEIGHT;
        ui.painter_at(body).rect_filled(
            layout.highlight(&selected.range, body),
            2.0,
            colors.accent.gamma_multiply(0.35),
        );
        if preview_copy::paint_range_footer(ui, layout.rect, &selected.label(), "Copy pages") {
            self.selection.requested = Some(selected.clone());
            ui.memory_mut(|memory| memory.request_focus(focus_id()));
        }
        body
    }

    fn request_pages(
        &mut self,
        ctx: &egui::Context,
        entry: &Entry,
        identity: uuid::Uuid,
        slots: &[Option<usize>],
    ) {
        let edge = (128.0 * ctx.pixels_per_point()).ceil().clamp(64.0, 256.0) as u32;
        let available = self.files.values().filter(|file| file.pending()).count() < 4;
        let record = self
            .files
            .entry(entry.path.clone())
            .or_insert_with(|| groups::File::new(identity, edge));
        if record.identity != identity || record.edge != edge {
            for id in record.pages.values() {
                self.cache.invalidate(*id);
            }
            *record = groups::File::new(identity, edge);
        }
        record.sync(slots, &mut self.cache);
        if record.grouped(&entry.path, &self.context, &self.cache, available) {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            return;
        }
        for (&page, &id) in &record.pages {
            if self.cache.needs(id) {
                self.cache.request(
                    id,
                    Source::PdfPage {
                        path: entry.path.clone(),
                        page,
                        edge,
                    }
                    .checked(&entry.path, &self.context),
                );
            }
        }
    }

    fn paint_pages(
        &mut self,
        ui: &mut egui::Ui,
        strip: egui::Rect,
        entry: &Entry,
        (identity, slots, width): (uuid::Uuid, Vec<Option<usize>>, f32),
        colors: WorkbenchColors,
        engaged: bool,
    ) -> Option<usize> {
        self.request_pages(ui.ctx(), entry, identity, &slots);
        if let Some(ready) = self.waiting_summary(&entry.path, identity) {
            summary::paint(ui, strip, ready, colors);
            return None;
        }
        let record = &self.files[&entry.path];
        let mut clicked = None;
        for (page, cell) in super::ui::strip_cells(ui, strip, slots, width, colors) {
            let id = record.pages[&page];
            let image_box = egui::Rect::from_min_max(
                cell.min + egui::vec2(2.0, 2.0),
                cell.max - egui::vec2(2.0, 14.0),
            );
            let symbol = image_box.shrink(8.0);
            if let Some(texture) = self.cache.get(id).and_then(|ready| ready.texture.as_ref())
                && let Some(size) = super::ui::fitted_preview_size(
                    image_box.size(),
                    texture.resolution_vec2(),
                    true,
                )
            {
                let image = egui::Rect::from_center_size(image_box.center(), size);
                ui.painter().image(
                    texture.id(),
                    image,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            } else if symbol.is_positive() {
                Icon::Pdf.paint(ui.painter(), symbol, colors.text_secondary);
            }
            ui.painter_at(cell).text(
                egui::pos2(cell.center().x, cell.bottom() - 6.0),
                egui::Align2::CENTER_CENTER,
                page.to_string(),
                egui::FontId::monospace(10.0),
                colors.text_secondary,
            );
            if super::ui::preview_hovered(ui, cell) {
                clicked = Some(page);
            }
        }
        if let Some(page) = clicked.filter(|_| !engaged) {
            let fallback = record
                .pages
                .get(&page)
                .and_then(|id| self.cache.get(*id))
                .and_then(|ready| ready.texture.clone());
            self.hover_page(ui, entry, identity, page, fallback.as_ref());
        }
        clicked
    }

    fn hover_page(
        &mut self,
        ui: &mut egui::Ui,
        entry: &Entry,
        identity: uuid::Uuid,
        page: usize,
        fallback: Option<&egui::TextureHandle>,
    ) {
        let edge = (480.0 * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(256.0, 1024.0) as u32;
        let ready = self.hover.request(
            identity,
            page,
            edge,
            Source::PdfPage {
                path: entry.path.clone(),
                page,
                edge,
            }
            .checked(&entry.path, &self.context),
        );
        let texture = ready.and_then(|ready| ready.texture.as_ref()).or(fallback);
        egui::Tooltip::always_open(
            ui.ctx().clone(),
            ui.layer_id(),
            egui::Id::unique(("pdf_strip_hover", &entry.path)),
            egui::PopupAnchor::Pointer,
        )
        .show(|ui| {
            ui.label(format!("{} · Page {page}", entry.name));
            if little_clip_core::pdf::is_pdf_path(&entry.path) {
                ui.small("Drag to select pages · Right-click to copy a page");
            }
            if let Some(texture) = texture {
                let screen = ui.ctx().content_rect();
                let bounds = egui::vec2(
                    (screen.width() - 40.0).clamp(1.0, 400.0),
                    (screen.height() - 80.0).clamp(1.0, 480.0),
                );
                if let Some(size) =
                    super::ui::fitted_preview_size(bounds, texture.resolution_vec2(), true)
                {
                    ui.add(egui::Image::new(texture).fit_to_exact_size(size));
                }
            } else if let Some(ready) = ready {
                ui.label(&ready.data.text);
            } else {
                ui.spinner();
                ui.label("Loading page preview…");
            }
        });
    }
}

pub(super) fn load_page(
    path: &Path,
    page: usize,
    edge: u32,
    cancelled: &AtomicBool,
) -> PreviewData {
    let mut data = PreviewData::new(String::new(), format!("Page {page}"), Icon::Pdf);
    let result = (|| {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        if !little_clip_core::notebook::is_candidate_path(path) {
            return render::pages(path, page, 1, edge, cancelled)?
                .pop()
                .ok_or_else(|| "Missing document thumbnail".into());
        }
        let source = FileSource::capture(path)?;
        let (png, _, _) = little_clip_core::notebook::render_page(path, page, edge, cancelled)?;
        source.check()?;
        if cancelled.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        little_clip_core::ImageThumbnail::generate_with_mime(&png, Some("image/png"), edge, edge)
            .ok_or_else(|| "Could not decode document page thumbnail".to_string())
    })();
    match result {
        Ok(image) => data.image = Some(image),
        Err(error) => data.text = error,
    }
    data
}
