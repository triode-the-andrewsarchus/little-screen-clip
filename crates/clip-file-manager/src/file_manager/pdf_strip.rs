//! Bounded previews and page selection for visible PDF rows.
mod groups;
pub(super) mod render;
mod selection;
pub(super) mod summary;
use super::{
    filesystem::Entry,
    media::PreviewData,
    preview_copy,
    shelf::preview::{
        FrameQueue, HoverRaster, PREVIEW_WORKERS, Previews, Source, gallery_preview_jobs,
    },
};
use crate::{icons::Icon, ui_appearance::WorkbenchColors};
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
    requests: FrameQueue<(PathBuf, uuid::Uuid), PREVIEW_WORKERS>,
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
        self.requests = FrameQueue::default();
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
        let busy = self.cache.pending_on(gallery_preview_jobs())
            + self.files.values().filter(|file| file.pending()).count();
        for (path, identity) in self.requests.drain_free(busy) {
            if let Some(file) = self.files.get_mut(&path)
                && file.identity == identity
            {
                file.request(&path, &self.context, &mut self.cache);
            }
        }
    }

    // Page headers use a separate executor. Do not put slow photo analysis
    // in front of the first page between header and thumbnail delivery.
    pub(super) fn first_pages(&self) -> usize {
        self.files
            .iter()
            .filter(|(path, file)| {
                self.summary(path).is_none()
                    && !file.has_picture(&self.cache)
                    && file.unfinished(&self.cache)
            })
            .count()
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
        let has_summary = self.summary(&entry.path).is_some();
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
        if record.unfinished(&self.cache) {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
            if !record.pending() && record.pages.values().any(|id| self.cache.needs(*id)) {
                let first = !has_summary
                    && !record.has_picture(&self.cache)
                    && !record.pages.values().any(|id| self.cache.is_pending(*id));
                self.requests
                    .offer(first, || (entry.path.clone(), identity));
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
        render::pages(path, page, 1, edge, cancelled)?
            .pop()
            .ok_or_else(|| "Missing document thumbnail".into())
    })();
    match result {
        Ok(image) => data.image = Some(image),
        Err(error) => data.text = error,
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::filesystem;
    use uuid::Uuid;

    #[test]
    fn first_pages_and_single_page_fallbacks_share_slots_before_later_groups() {
        let root = tempfile::tempdir().unwrap();
        for i in 0..=PREVIEW_WORKERS {
            std::fs::write(root.path().join(format!("{i}.pdf")), b"").unwrap();
        }
        let rows = filesystem::read_directory(root.path(), &AtomicBool::new(false))
            .unwrap()
            .entries;
        let ctx = egui::Context::default();
        let mut pages = Pages::default();
        let id = Uuid::new_v4();
        let first = &rows[0].path;
        let mut file = groups::File::new(id, 128);
        let slots = [Some(1), None, Some(4), Some(5)];
        file.sync(&slots, &mut pages.cache);
        let mut data = PreviewData::new(String::new(), String::new(), Icon::Pdf);
        data.image = Some(little_clip_core::ImageThumbnail::from_rgba(
            image::RgbaImage::new(3, 4),
        ));
        pages.cache.complete(&ctx, file.pages[&1], Ok(data));
        pages.files.insert(first.clone(), file);

        pages.request_pages(&ctx, &rows[0], id, &slots);
        for (index, entry) in rows.iter().enumerate().skip(1) {
            let count = if index == 1 { 1 } else { 2 };
            pages.request_pages(&ctx, entry, Uuid::new_v4(), &[Some(1), Some(2)][..count]);
        }
        let visible = rows.iter().map(|row| row.path.clone()).collect();
        assert_eq!(pages.first_pages(), PREVIEW_WORKERS);
        pages.retain(&visible);
        assert!(!pages.files[first].pending());
        assert!(pages.cache.is_pending(pages.files[&rows[1].path].pages[&1]));
        assert!(
            rows[2..]
                .iter()
                .all(|entry| pages.files[&entry.path].pending())
        );

        // Still-visible requests are resubmitted by the next paint. The
        // hidden rows lose their slots before remaining work is admitted.
        pages.request_pages(&ctx, &rows[0], id, &slots);
        pages.retain(&BTreeSet::from([first.clone()]));
        assert!(pages.files[first].pending());
        assert_eq!(pages.first_pages(), 0);
        assert!(!pages.cache.has_pending());
        assert!(pages.requests.is_empty());
    }
}
