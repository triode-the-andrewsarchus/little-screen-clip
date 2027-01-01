//! Comic reading uses the PDF page camera. Keep one low-resolution read
//! in flight, only when the selected page is no longer waiting on the archive.
use super::{Display, comic::Document};
use clip_studios::{
    page_view::{self, PageViewport},
    shell::StudioPanelLayout,
};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Align2, Color32, FontId, Rect, Sense, TextureHandle, Ui, vec2};
use little_clip_core::{
    BackgroundJobs, JobError,
    jobs::task::{AsyncSlot, Task},
    palette::AppPalette,
};
use std::{collections::BTreeMap, ops::Range, sync::Arc, time::Duration};

type Thumbnail = AsyncSlot<usize, Result<egui::ColorImage, String>>;
type Page<'a> = Result<Option<&'a Display>, &'a str>;

#[derive(Default)]
pub(super) struct Reader {
    viewport: PageViewport,
    reveal: bool,
    visible: Range<usize>,
    textures: BTreeMap<usize, Result<TextureHandle, String>>,
    pending: Option<Thumbnail>,
}

impl Reader {
    pub fn change_page(&mut self) {
        self.pending = None;
        self.reveal = true;
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        comic: &Arc<Document>,
        selected: usize,
        page: Page<'_>,
    ) -> Option<usize> {
        let layout = StudioPanelLayout {
            left: true,
            left_width: 220.,
            ..Default::default()
        }
        .allocate_resizable(ui, palette, "comic-navigation");
        let mut next = None;
        if let Some(left) = layout.left {
            page_view::pane(ui, left, palette, |ui| {
                next = self.index(ui, palette, comic, selected);
                if next.is_none() && !matches!(page, Ok(None)) {
                    self.update_thumbnails(ui.ctx(), comic);
                }
            });
        }
        page_view::pane(ui, layout.center, palette, |ui| {
            self.viewport.select_page(selected + 1);
            self.canvas(ui, palette, page);
        });
        next
    }

    fn index(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        comic: &Document,
        selected: usize,
    ) -> Option<usize> {
        ui.label("Pages");
        ui.separator();
        let colors = WorkbenchColors::from_palette(palette);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("comic-pages")
            .auto_shrink([false; 2]);
        let height = (ui.available_height() - 6.).clamp(80., 166.);
        let stride = height + ui.spacing().item_spacing.y;
        let reveal = std::mem::take(&mut self.reveal);
        if reveal && !self.visible.contains(&selected) {
            let top = selected as f32 * stride - (ui.available_height() - height) * 0.5;
            scroll = scroll.vertical_scroll_offset(top.max(0.));
        }
        let mut target = None;
        scroll.show_rows(ui, height, comic.chapters.len(), |ui, range| {
            self.visible = range.clone();
            for index in range {
                let label = &comic.chapters[index].title;
                let (rect, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
                self.paint_cell(ui, rect, index, selected == index, colors);
                if reveal && selected == index {
                    response.scroll_to_me(None);
                }
                let error = self
                    .textures
                    .get(&index)
                    .and_then(|result| result.as_ref().err());
                if response.on_hover_text(error.unwrap_or(label)).clicked() {
                    target = Some(index);
                }
            }
        });
        target
    }

    fn paint_cell(&self, ui: &Ui, rect: Rect, index: usize, selected: bool, c: WorkbenchColors) {
        let p = ui.painter_at(rect);
        let border = if selected {
            (2., c.accent)
        } else {
            (1., c.panel)
        };
        p.rect_filled(
            rect,
            4.,
            if ui.rect_contains_pointer(rect) {
                c.hover
            } else {
                c.canvas
            },
        );
        p.rect_stroke(rect, 4., border, egui::StrokeKind::Inside);
        let mut frame = rect.shrink(7.);
        frame.max.y -= 22.;
        match self.textures.get(&index) {
            Some(Ok(texture)) => {
                let [w, h] = texture.resolution();
                let picture = page_view::fitted_page_rect(frame, (w as u32, h as u32));
                p.image(
                    texture.id(),
                    picture,
                    Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            result => {
                let message = if result.is_some() {
                    "Unavailable"
                } else {
                    "…"
                };
                p.text(
                    frame.center(),
                    Align2::CENTER_CENTER,
                    message,
                    FontId::proportional(12.),
                    c.text_secondary,
                );
            }
        }
        p.text(
            rect.center_bottom() - vec2(0., 6.),
            Align2::CENTER_BOTTOM,
            format!("Page {}", index + 1),
            FontId::proportional(14.),
            if selected { c.accent } else { c.text_primary },
        );
    }

    fn update_thumbnails(&mut self, ctx: &egui::Context, comic: &Arc<Document>) {
        self.textures.retain(|i, _| self.visible.contains(i));
        if self
            .pending
            .as_ref()
            .is_some_and(|read| !self.visible.contains(&read.key))
        {
            self.pending = None;
        }
        if let Some((index, result)) = AsyncSlot::take_ready(&mut self.pending)
            && !matches!(result, Err(JobError::QueueFull))
        {
            let texture = result
                .map_err(|e| e.to_string())
                .and_then(|r| r)
                .map(|img| {
                    ctx.load_texture(
                        format!("comic-thumb-{index}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    )
                });
            self.textures.insert(index, texture);
            ctx.request_repaint();
        }
        if self.pending.is_none()
            && let Some(index) = self
                .visible
                .clone()
                .find(|i| !self.textures.contains_key(i))
        {
            let book = Arc::clone(comic);
            self.pending = Some(AsyncSlot::new(
                index,
                Task::start(
                    BackgroundJobs::global(),
                    Duration::from_secs(15),
                    move |token| {
                        let image = book.thumbnail(&book.chapters[index].resource, token)?;
                        Ok(egui::ColorImage::from_rgba_unmultiplied(
                            [image.width() as usize, image.height() as usize],
                            &image,
                        ))
                    },
                ),
            ));
        }
        if self.pending.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    fn canvas(&mut self, ui: &mut Ui, palette: &AppPalette, page: Page<'_>) {
        let button = ui.horizontal_wrapped(|ui| {
            self.viewport.zoom_controls(ui, palette);
            ui.add_enabled(
                matches!(page, Ok(Some(Display::Image(..)))),
                clip_ui::buttons::ButtonRole::Secondary.button("Fit width", palette),
            )
            .clicked()
        });
        ui.separator();
        let loading = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("comic-page-load"),
            matches!(page, Ok(None)),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        match page {
            Ok(Some(Display::Image(texture, _))) => {
                let [w, h] = texture.resolution();
                let dimensions = (w as u32, h as u32);
                if button.inner {
                    self.viewport
                        .fit_width(ui.available_rect_before_wrap(), dimensions);
                }
                self.viewport.show(ui, texture.id(), dimensions);
            }
            Ok(None) if loading => {
                ui.centered_and_justified(|ui| ui.spinner());
            }
            Ok(Some(Display::Text(text) | Display::Heading(_, text))) => {
                ui.label(text);
            }
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            Ok(None) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::ebook::{Publication, Viewer};
    use std::path::Path;

    fn comic_path() -> &'static Path {
        Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/comic.cbz"
        ))
    }

    #[test]
    fn index_is_virtualized_and_reveals_keyboard_selection() {
        let mut book = Document::load(comic_path(), &false.into()).unwrap();
        book.chapters.resize(200, book.chapters[0].clone());
        let mut reader = Reader::default();
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        for selected in [0, 199, 17] {
            reader.change_page();
            clip_ui::test_support::run_ui(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(200., 580.))),
                    ..Default::default()
                },
                |ui| {
                    reader.index(ui, &palette, &book, selected);
                },
            );
            assert!(
                reader.visible.contains(&selected),
                "{:?} should include {selected}",
                reader.visible
            );
            assert!(reader.visible.len() <= 6);
        }
    }

    #[test]
    fn thumbnail_work_is_retired_before_a_page_change() {
        let mut viewer = Viewer::load(comic_path(), &false.into()).unwrap();
        let ctx = egui::Context::default();
        let Publication::Comic(book) = &*viewer.book else {
            panic!("Expected a comic")
        };
        let mut reader = Box::<Reader>::default();
        reader.visible = 1..3;
        reader.textures.insert(0, Err("Obsolete".into()));
        reader.update_thumbnails(&ctx, book);
        assert!(reader.textures.is_empty());
        assert_eq!(reader.pending.as_ref().unwrap().key, 1);
        viewer.pages = Some(reader);
        viewer.loaded = true;
        viewer.loaded_chapter = Some(0);
        let frame = clip_ui::test_support::key(egui::Key::PageDown, egui::Modifiers::NONE);
        clip_ui::test_support::run_ui(&ctx, frame, |ui| {
            viewer.ui(ui, &mut false, &AppPalette::default());
        });
        assert_eq!(viewer.selected, 1);
        assert!(!viewer.loaded);
        assert!(viewer.pages.unwrap().pending.is_none());
    }
}
