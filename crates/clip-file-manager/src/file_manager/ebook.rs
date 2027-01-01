//! Chapter navigation and reflowed reading, sharing one bounded publication model with rows.
use super::{media::PreviewData, preview_job::Task};
use crate::{icons::Icon, shell::StudioShell};
use clip_file_formats::ebook::{Block, Book};
use clip_ui::buttons::ButtonRole;
use little_clip_core::{BackgroundJobs, palette::AppPalette};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

mod comic;
pub(super) use comic::page_count as comic_page_count;
mod pages;
enum Publication {
    Text(Book),
    Comic(Arc<comic::Document>),
}
impl Publication {
    fn title(&self) -> &str {
        match self {
            Self::Text(book) => &book.title,
            Self::Comic(_) => "Comic",
        }
    }
    fn authors(&self) -> &[String] {
        match self {
            Self::Text(book) => &book.authors,
            Self::Comic(_) => &[],
        }
    }
    fn chapters(&self) -> &[clip_file_formats::ebook::Chapter] {
        match self {
            Self::Text(book) => &book.chapters,
            Self::Comic(comic) => &comic.chapters,
        }
    }
    fn cover(&self) -> Option<&str> {
        match self {
            Self::Text(book) => book.cover.as_deref(),
            Self::Comic(comic) => comic.chapters.first().map(|c| c.resource.as_str()),
        }
    }
    fn unit(&self) -> &str {
        match self {
            Self::Text(_) => "Chapter",
            Self::Comic(_) => "Page",
        }
    }
    fn image(&self, path: &str, token: &AtomicBool) -> Result<Vec<u8>, String> {
        match self {
            Self::Text(book) => book.image(path),
            Self::Comic(comic) => comic.image(path, token),
        }
    }
    fn chapter(&self, index: usize) -> Result<Vec<Block>, String> {
        match self {
            Self::Text(book) => book.chapter(index),
            Self::Comic(comic) => {
                let page = comic.chapters.get(index).ok_or("Unknown comic page")?;
                Ok(vec![Block::Image(
                    page.resource.clone(),
                    page.title.clone(),
                )])
            }
        }
    }
}

fn read(path: &Path, token: &AtomicBool) -> Result<Publication, String> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(extension.as_deref(), Some("cbz" | "cbt" | "cbr" | "cb7")) {
        return comic::Document::load(path, token)
            .map(Arc::new)
            .map(Publication::Comic);
    }
    let source = crate::file_source::FileSource::capture(path)?;
    let fiction = extension.as_deref() == Some("fb2");
    let limit = if fiction { 16 } else { 64 };
    let bytes = crate::file_source::read_file_bytes(path, limit * 1024 * 1024, true, true)
        .map_err(|e| e.to_string())?;
    if token.load(Ordering::Relaxed) {
        return Err("Book opening cancelled".into());
    }
    let book = if fiction {
        Book::fiction_book(&bytes)?
    } else {
        Book::parse(bytes)?
    };
    source.check()?;
    Ok(Publication::Text(book))
}
pub(super) struct Summary {
    pub chapters: Vec<String>,
    comic_pages: Vec<usize>,
}
pub(super) fn load(path: &Path, token: &AtomicBool) -> PreviewData {
    let mut data = PreviewData::new(String::new(), "Book".into(), Icon::Text);
    match read(path, token) {
        Ok(book) => {
            let mut details = vec![book.title().to_string()];
            if !book.authors().is_empty() {
                details.push(book.authors().join(", "));
            }
            details.push(format!(
                "{} {}s",
                book.chapters().len(),
                book.unit().to_ascii_lowercase()
            ));
            data.detail = details.join(" · ");
            let mut summary = Summary {
                chapters: book.chapters().iter().map(|c| c.title.clone()).collect(),
                comic_pages: Vec::new(),
            };
            if let Publication::Comic(comic) = &book {
                let count = book.chapters().len();
                summary.comic_pages = if count <= 8 {
                    (0..count).collect()
                } else {
                    (0..6).chain(count - 2..count).collect()
                };
                let mut sheet = image::RgbaImage::new(summary.comic_pages.len() as u32 * 120, 160);
                for (cell, index) in summary.comic_pages.iter().enumerate() {
                    if token.load(Ordering::Relaxed) {
                        return data;
                    }
                    if let Ok(image) = comic.thumbnail(&comic.chapters[*index].resource, token) {
                        image::imageops::overlay(
                            &mut sheet,
                            image.as_ref(),
                            (cell as u32 * 120 + (120 - image.width()) / 2) as i64,
                            ((160 - image.height()) / 2) as i64,
                        );
                    }
                }
                data.image = Some(little_clip_core::ImageThumbnail::from_rgba(sheet));
            } else if let Some(cover) = book.cover().and_then(|p| book.image(p, token).ok()) {
                data.image = thumbnail(&cover, 160)
                    .ok()
                    .map(little_clip_core::ImageThumbnail::from_rgba);
            }
            data.payload = crate::file_manager::media::PreviewPayload::Book(Arc::new(summary));
        }
        Err(e) => data.detail = e,
    }
    data
}
fn decode_image(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    let mut reader =
        little_clip_core::item::image_reader(bytes, None).map_err(|e| e.to_string())?;
    let mut limits = little_clip_core::item::raster_preview_limits();
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().map_err(|e| e.to_string())
}
fn thumbnail(bytes: &[u8], edge: u32) -> Result<image::RgbaImage, String> {
    let img = decode_image(bytes)?;
    if img.width() > edge || img.height() > edge {
        Ok(img.thumbnail(edge, edge).into_rgba8())
    } else {
        Ok(img.into_rgba8())
    }
}
enum Element {
    Heading(u8, String),
    Text(String),
    Image(egui::ColorImage, String),
}
fn prepare(
    book: &Publication,
    index: usize,
    edge: u32,
    token: &AtomicBool,
) -> Result<Vec<Element>, String> {
    let mut output = Vec::new();
    let mut image_bytes = 0usize;
    for block in book.chapter(index)? {
        if token.load(Ordering::Relaxed) {
            return Err("Chapter loading cancelled".into());
        }
        output.push(match block {
            Block::Heading(level, text) => Element::Heading(level, text),
            Block::Text(text) => Element::Text(text),
            Block::Image(path, alt) => {
                if image_bytes >= 32 * 1024 * 1024 {
                    Element::Text(format!("Image omitted: {alt}"))
                } else {
                    match book
                        .image(&path, token)
                        .and_then(|bytes| thumbnail(&bytes, edge))
                    {
                        Ok(image) => {
                            image_bytes += image.len();
                            Element::Image(
                                egui::ColorImage::from_rgba_unmultiplied(
                                    [image.width() as usize, image.height() as usize],
                                    &image,
                                ),
                                alt,
                            )
                        }
                        Err(error) => Element::Text(format!("Image unavailable: {alt} ({error})")),
                    }
                }
            }
        });
    }
    Ok(output)
}
enum Display {
    Heading(u8, String),
    Text(String),
    Image(egui::TextureHandle, String),
}
pub(super) struct Viewer {
    book: Arc<Publication>,
    selected: usize,
    loaded_chapter: Option<usize>,
    loaded: bool,
    task: Option<Task<Result<Vec<Element>, String>>>,
    content: Vec<Display>,
    error: Option<String>,
    font_size: f32,
    pages: Option<Box<pages::Reader>>,
    scroll_top: bool,
}
impl Viewer {
    pub fn load(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        Ok(Self {
            book: Arc::new(read(path, token)?),
            selected: 0,
            loaded_chapter: None,
            loaded: false,
            task: None,
            content: Vec::new(),
            error: None,
            font_size: 19.0,
            pages: None,
            scroll_top: true,
        })
    }
    pub fn relocate_file(&mut self, source: crate::file_source::FileSource) {
        if let Publication::Comic(comic) = &*self.book {
            comic.relocate(source);
            self.pages = None;
            self.task = None;
            self.loaded = false;
            self.error = None;
        }
    }
    pub fn select(&mut self, index: usize) {
        if index < self.book.chapters().len() && index != self.selected {
            self.selected = index;
            if let Some(reader) = &mut self.pages {
                reader.change_page();
            }
            self.loaded = false;
            self.task = None;
            self.error = None;
            self.scroll_top = false;
        }
    }
    pub(in crate::file_manager) fn poll(&mut self, ctx: &egui::Context) {
        if self.loaded {
            return;
        }
        if self.task.is_none() {
            let book = self.book.clone();
            let index = self.selected;
            let limit = if matches!(&*book, Publication::Comic(_)) {
                4096
            } else {
                1200
            };
            let edge = ctx.input(|i| i.max_texture_side).clamp(1, limit) as u32;
            self.task = Some(Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(15),
                move |token| prepare(&book, index, edge, token),
            ));
        }
        let result = self.task.as_ref().and_then(Task::poll);
        ctx.request_repaint_after(Duration::from_millis(40));
        let Some(result) = result else { return };
        self.task = None;
        if matches!(result, Err(little_clip_core::JobError::QueueFull)) {
            return;
        }
        self.loaded = true;
        match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(elements) => {
                self.loaded_chapter = Some(self.selected);
                self.scroll_top = true;
                self.content = elements
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| match e {
                        Element::Heading(level, text) => Display::Heading(level, text),
                        Element::Text(text) => Display::Text(text),
                        Element::Image(image, alt) => Display::Image(
                            ctx.load_texture(
                                format!("book-{}-{i}", self.selected),
                                image,
                                egui::TextureOptions::LINEAR,
                            ),
                            alt,
                        ),
                    })
                    .collect()
            }
            Err(error) => {
                self.error = Some(error);
                if self.loaded_chapter != Some(self.selected) {
                    self.content.clear();
                }
            }
        }
    }
    pub fn ui(&mut self, ui: &mut egui::Ui, close: &mut bool, palette: &AppPalette) {
        let is_comic = matches!(&*self.book, Publication::Comic(_));
        if is_comic
            && ui.is_enabled()
            && !clip_ui::ui_ext::popup_open(ui.ctx())
            && let Some(page) = clip_studios::page_view::page_destination(
                ui.ctx(),
                self.selected + 1,
                self.book.chapters().len(),
            )
        {
            self.select(page - 1);
        }
        self.header(ui, close, palette, is_comic);
        if let Publication::Comic(comic) = &*self.book {
            let page = match &self.error {
                Some(error) => Err(error.as_str()),
                None if self.loaded && self.loaded_chapter == Some(self.selected) => {
                    Ok(self.content.first())
                }
                None => Ok(None),
            };
            let reader = self.pages.get_or_insert_with(Box::default);
            if let Some(index) = reader.show(ui, palette, comic, self.selected, page) {
                self.select(index);
            }
        } else {
            self.text_reader(ui, palette);
        }
    }

    fn header(
        &mut self,
        ui: &mut egui::Ui,
        close: &mut bool,
        palette: &AppPalette,
        is_comic: bool,
    ) {
        let unit = self.book.unit();
        let unit_lower = unit.to_ascii_lowercase();
        let selected = self.selected;
        let count = self.book.chapters().len();
        let task_active = self.task.is_some();
        let mut nav_target = None;
        let (title, icon) = if is_comic {
            ("Comic", Icon::Book)
        } else {
            ("Book", Icon::Text)
        };
        let mut shell = StudioShell::new(title, icon, palette, close)
            .with_badge(format!("{unit} {} / {count}", selected + 1), None);
        if !is_comic {
            shell = shell.with_badge(
                [
                    self.book.title().to_string(),
                    self.book.authors().join(", "),
                ]
                .into_iter()
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
                None,
            );
        }
        shell.render_header(ui, |ui| {
            clip_ui::ui_ext::loading_icon_slot(
                ui,
                ui.scope_id().with("ebook-chapter-load"),
                task_active,
                "Loading…",
            );
            if ui
                .add_enabled(
                    selected + 1 < count,
                    ButtonRole::Secondary.button(format!("Next {unit_lower}"), palette),
                )
                .clicked()
            {
                nav_target = Some(selected + 1);
            }
            if ui
                .add_enabled(
                    selected > 0,
                    ButtonRole::Secondary.button(format!("Previous {unit_lower}"), palette),
                )
                .clicked()
            {
                nav_target = Some(selected - 1);
            }
        });
        if let Some(target) = nav_target {
            self.select(target);
        }
    }

    fn text_reader(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("book-chapters")
                .selected_text(
                    self.book.chapters()[self.selected]
                        .title
                        .chars()
                        .take(44)
                        .collect::<String>(),
                )
                .width(260.0)
                .show_ui(ui, |ui| {
                    let mut selected = self.selected;
                    for (index, chapter) in self.book.chapters().iter().enumerate() {
                        ui.selectable_value(&mut selected, index, &chapter.title);
                    }
                    self.select(selected);
                });
            let font_resp = ui
                .add(egui::Slider::new(&mut self.font_size, 14.0..=30.0).text("Text size"))
                .on_hover_text("Text size (double-click to reset)");
            if clip_ui::sliders::slider_double_clicked(ui, &font_resp) {
                self.font_size = 19.0;
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(
                crate::ui_appearance::WorkbenchColors::from_palette(palette).danger,
                error,
            );
        }
        let mut scroll = egui::ScrollArea::both()
            .id_salt("book-reading")
            .auto_shrink([false, false]);
        if self.scroll_top {
            scroll = scroll.vertical_scroll_offset(0.0);
            self.scroll_top = false;
        }
        let show_initial = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("ebook-initial-load"),
            self.content.is_empty() && self.task.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        scroll.show(ui, |ui| {
            ui.set_max_width(900.0_f32.min(ui.available_width()));
            if show_initial {
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE));
                });
            }
            for item in &self.content {
                match item {
                    Display::Heading(level, text) => {
                        ui.add_space(10.0);
                        ui.label(
                            egui::RichText::new(text)
                                .size(self.font_size + (7 - level) as f32 * 2.0)
                                .strong(),
                        );
                    }
                    Display::Text(text) => {
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).size(self.font_size)).wrap(),
                        );
                        ui.add_space(8.0);
                    }
                    Display::Image(texture, alt) => {
                        let image = egui::Image::new(texture);
                        ui.add(
                            image
                                .max_width(ui.available_width())
                                .maintain_aspect_ratio(true),
                        )
                        .on_hover_text(alt);
                    }
                }
            }
        });
    }
}
pub(super) fn show_list(
    ui: &mut egui::Ui,
    row: egui::Rect,
    entry: &super::filesystem::Entry,
    columns: super::ui::ListColumns,
    ready: Option<&super::shelf::preview::Ready>,
    colors: crate::ui_appearance::WorkbenchColors,
) -> Option<usize> {
    let mut strip = super::ui::information_strip(
        ui,
        row,
        entry,
        ready.map_or("Book chapters", |r| &r.data.detail),
        Some(columns),
        colors,
    );
    ui.painter().rect_filled(strip, 2.0, colors.recessed);
    let summary = ready.and_then(|r| r.data.book())?;
    if !summary.comic_pages.is_empty() {
        return comic_strip(
            ui,
            strip,
            summary,
            ready.and_then(|r| r.texture.as_ref()),
            colors,
        );
    }
    if let Some(texture) = ready.and_then(|r| r.texture.as_ref()) {
        let natural = texture.resolution_vec2();
        let size = natural * (strip.height() / natural.y).min(80.0 / natural.x);
        let image = egui::Rect::from_min_size(
            egui::pos2(strip.left(), strip.center().y - size.y * 0.5),
            size,
        );
        ui.painter().image(
            texture.id(),
            image,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        strip.min.x += size.x + 8.0;
    }
    let count = summary.chapters.len().min(128);
    let width = strip.width() / count as f32;
    let mut hovered = None;
    for i in 0..count {
        let index = i * summary.chapters.len() / count;
        let cell = egui::Rect::from_min_size(
            egui::pos2(strip.left() + i as f32 * width, strip.top()),
            egui::vec2((width - 2.0).max(1.0), strip.height()),
        );
        ui.painter()
            .rect_filled(cell, 2.0, colors.accent.gamma_multiply(0.25));
        if width > 26.0 {
            let label = if width > 90.0 {
                format!(
                    "{} · {}",
                    index + 1,
                    summary.chapters[index].chars().take(40).collect::<String>()
                )
            } else {
                (index + 1).to_string()
            };
            ui.painter().with_clip_rect(cell.shrink(3.0)).text(
                cell.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(12.0),
                colors.text_primary,
            );
        }
        if super::ui::preview_hovered(ui, cell) {
            hovered = Some(index);
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique(("book-chapter", index)),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(&summary.chapters[index]);
            });
        }
    }
    hovered
}

fn comic_strip(
    ui: &mut egui::Ui,
    strip: egui::Rect,
    summary: &Summary,
    texture: Option<&egui::TextureHandle>,
    colors: crate::ui_appearance::WorkbenchColors,
) -> Option<usize> {
    let texture = texture?;
    let count = summary.comic_pages.len();
    let width = strip.width() / count as f32;
    let mut hovered = None;
    for (cell, index) in summary.comic_pages.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            egui::pos2(strip.left() + cell as f32 * width, strip.top()),
            egui::vec2(width, strip.height()),
        );
        let scale = (width / 120.0).min(strip.height() / 160.0);
        let page = egui::Rect::from_center_size(rect.center(), egui::vec2(120.0, 160.0) * scale);
        let uv = egui::Rect::from_min_max(
            egui::pos2(cell as f32 / count as f32, 0.0),
            egui::pos2((cell + 1) as f32 / count as f32, 1.0),
        );
        ui.painter()
            .image(texture.id(), page, uv, egui::Color32::WHITE);
        if page.width() > 26.0 {
            let size = egui::vec2(page.width().min(34.0), 16.0);
            let badge = egui::Rect::from_min_size(page.right_bottom() - size, size);
            ui.painter().rect_filled(badge, 2.0, colors.recessed);
            ui.painter().text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                index + 1,
                egui::FontId::proportional(12.0),
                colors.text_primary,
            );
        }
        if super::ui::preview_hovered(ui, rect) {
            hovered = Some(*index);
            egui::Tooltip::always_open(
                ui.ctx().clone(),
                ui.layer_id(),
                egui::Id::unique(("comic-page", index)),
                egui::PopupAnchor::Pointer,
            )
            .show(|ui| {
                ui.label(&summary.chapters[*index]);
            });
        }
    }
    hovered
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../little-clip-core/tests/fixtures/ebooks/journey.epub")
    }
    #[test]
    fn chapter_selection_retires_previous_work_and_prepares_local_images() {
        let mut viewer = Viewer::load(&fixture(), &AtomicBool::new(false)).unwrap();
        let first = prepare(&viewer.book, 0, 1200, &AtomicBool::new(false)).unwrap();
        assert!(
            first
                .iter()
                .any(|e| matches!(e, Element::Image(image, _) if image.width() == 320))
        );
        viewer.loaded = true;
        viewer.content.push(Display::Text("old".into()));
        viewer.select(1);
        assert_eq!(viewer.selected, 1);
        assert!(!viewer.loaded);
        assert_eq!(viewer.content.len(), 1);
        let second = prepare(&viewer.book, 1, 1200, &AtomicBool::new(false)).unwrap();
        assert!(
            second
                .iter()
                .any(|e| matches!(e, Element::Text(text) if text.contains("harbor")))
        );
        assert!(prepare(&viewer.book, 0, 1200, &AtomicBool::new(true)).is_err());
        viewer.select(usize::MAX);
        assert_eq!(viewer.selected, 1);
    }
    #[test]
    fn fictionbook_includes_embedded_cover_and_navigable_notes() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/harbor.fb2");
        let token = AtomicBool::new(false);
        let preview = load(&path, &token);
        assert!(preview.image.is_some());
        assert!(preview.detail.contains("Ada Bay"));
        let viewer = Viewer::load(&path, &token).unwrap();
        let second = prepare(&viewer.book, 1, 1200, &token).unwrap();
        assert!(
            second
                .iter()
                .any(|e| matches!(e,Element::Text(text) if text=="Calm sea"))
        );
    }

    #[test]
    fn comic_contact_sheet_and_reader_share_natural_page_order() {
        for extension in ["cbz", "cbt", "cb7", "cbr"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/comic.{extension}"));
            let preview = load(&path, &AtomicBool::new(false));
            let summary = preview.book().unwrap();
            assert_eq!(summary.chapters, ["page1.png", "page2.png", "page10.png"]);
            assert_eq!(summary.comic_pages, [0, 1, 2]);
            let sheet = preview.image.unwrap();
            for (x, color) in [
                (60, [220, 60, 40, 255]),
                (180, [30, 170, 70, 255]),
                (300, [40, 80, 220, 255]),
            ] {
                let offset = (65 * sheet.width as usize + x) * 4;
                assert_eq!(&sheet.premultiplied_rgba[offset..offset + 4], color);
            }
            let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
            viewer.select(1);
            assert_eq!(viewer.book.unit(), "Page");
            assert!(prepare(&viewer.book,1,4096,&AtomicBool::new(false)).unwrap().iter().any(|element|
            matches!(element,Element::Image(image,_) if image[(100, 100)].to_array() == [30,170,70,255])));
        }
    }
    #[test]
    fn list_summary_shares_order_and_cover_with_the_reader() {
        let preview = load(&fixture(), &AtomicBool::new(false));
        assert_eq!(preview.book().unwrap().chapters, ["Departure", "Arrival"]);
        assert!(preview.detail.contains("Example Author"));
        assert!(preview.image.is_some());
        assert!(
            (little_clip_core::file_format::Format::for_path(Path::new("BOOK.EPUB"))
                == Some(little_clip_core::file_format::Format::Book))
        );
    }
}
