//! Interactive specimens and character coverage, sharing the list strip's font reader.
use super::super::preview_job::Task;
use super::{Document, describe, inspect, metadata, raster};
use crate::{icons::Icon, shell::StudioShell, ui_appearance::WorkbenchColors};
use clip_ui::buttons::ButtonRole;
use egui::{Color32, TextureHandle, Ui, vec2};
use little_clip_core::{BackgroundJobs, ImageThumbnail, palette::AppPalette};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const COLUMNS: usize = 16;
const ROWS: usize = 8;
const CELL: u32 = 48;
const BLOCKS: [(&str, u32); 6] = [
    ("Latin", 0x20),
    ("Latin supplement", 0xA0),
    ("Greek", 0x370),
    ("Cyrillic", 0x400),
    ("Symbols", 0x2600),
    ("CJK", 0x4E00),
];

#[derive(Clone, PartialEq)]
struct Request {
    text: String,
    height: u32,
    width: u32,
    face: u32,
    start: u32,
}
struct Rendered {
    sample: ImageThumbnail,
    glyphs: ImageThumbnail,
    present: Vec<bool>,
    description: String,
    details: Option<Details>,
}

struct Details {
    face: u32,
    names: metadata::Fields,
    layout: metadata::Fields,
}
#[derive(Default, Clone, Copy, PartialEq)]
enum Page {
    #[default]
    Specimen,
    Names,
    Layout,
    Container,
}
pub(in crate::file_manager) struct Viewer {
    document: Arc<Document>,
    request: Request,
    submitted: Option<Request>,
    displayed: Option<Request>,
    task: Option<Task<Result<Rendered, String>>>,
    sample: Option<TextureHandle>,
    glyphs: Option<TextureHandle>,
    present: Vec<bool>,
    description: String,
    page: Page,
    details: Option<Details>,
    error: Option<String>,
    block: usize,
    selected: Option<char>,
}
impl Viewer {
    pub fn load(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        let document = Arc::new(inspect(path, token)?);
        let description = document.description.clone();
        Ok(Self {
            details: None,
            page: Page::Specimen,
            description,
            request: Request {
                text: document.sample.clone(),
                height: 180,
                width: 1000,
                face: 0,
                start: document.start,
            },
            document,
            submitted: None,
            displayed: None,
            task: None,
            sample: None,
            glyphs: None,
            present: Vec::new(),
            error: None,
            block: 0,
            selected: None,
        })
    }
    pub(in crate::file_manager) fn poll(&mut self, ctx: &egui::Context) {
        if self.submitted.as_ref() != Some(&self.request) {
            // Dropping obsolete work cancels its bounded rendering loop.
            self.task = None;
            let document = self.document.clone();
            let request = self.request.clone();
            let need_details = self.details.as_ref().is_none_or(|d| d.face != request.face);
            self.submitted = Some(request.clone());
            self.task = Some(Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(10),
                move |token| render_with_details(&document, &request, token, need_details),
            ));
        }
        let Some(task) = &self.task else { return };
        let Some(result) = task.poll() else {
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        };
        self.task = None;
        if matches!(result, Err(little_clip_core::JobError::QueueFull)) {
            self.submitted = None;
            ctx.request_repaint_after(Duration::from_millis(40));
            return;
        }
        match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(rendered) => {
                self.displayed = self.submitted.clone();
                let texture = |name, image: ImageThumbnail| {
                    ctx.load_texture(
                        name,
                        egui::ColorImage::from_rgba_premultiplied(
                            [image.width as usize, image.height as usize],
                            &image.premultiplied_rgba,
                        ),
                        egui::TextureOptions::LINEAR,
                    )
                };
                self.sample = Some(texture("font-specimen", rendered.sample));
                self.glyphs = Some(texture("font-coverage", rendered.glyphs));
                self.present = rendered.present;
                self.description = rendered.description;
                if let Some(details) = rendered.details {
                    self.selected = None;
                    self.details = Some(details);
                }
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette) {
        let controls_in_header = ui.available_width() >= 680.0;
        let mut shell = StudioShell::new("Font specimen", Icon::Text, palette, close);
        shell.render_header(ui, |ui| {
            if controls_in_header {
                self.specimen_controls(ui);
            }
        });
        let colors = WorkbenchColors::from_palette(palette);
        if !controls_in_header {
            ui.horizontal_wrapped(|ui| self.specimen_controls(ui));
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.page, Page::Specimen, "Specimen");
            ui.selectable_value(&mut self.page, Page::Names, "Names and license");
            ui.selectable_value(&mut self.page, Page::Layout, "OpenType layout");
            if !self.document.container.is_empty() {
                ui.selectable_value(&mut self.page, Page::Container, "Container");
            }
            ui.separator();
            if let Some(title) = self.description.lines().next() {
                ui.weak(title);
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(colors.danger, error);
        }
        if self.page != Page::Specimen {
            self.show_details(ui);
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("specimen")
            .show(ui, |ui| self.specimen(ui, colors, palette));
    }

    fn specimen(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        ui.add(
            egui::TextEdit::multiline(&mut self.request.text)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .char_limit(512),
        );
        self.block_controls(ui, palette);
        self.request.width = (ui.available_width().round() as u32).clamp(160, 4096);

        let specimen_size = vec2(ui.available_width(), self.request.height as f32);
        let show_specimen_spinner = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("font-specimen-initial"),
            self.sample.is_none(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let show_coverage_spinner = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with("font-coverage-initial"),
            self.glyphs.is_none(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if let Some(texture) = &self.sample {
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(specimen_size)
                    .tint(colors.text_primary),
            );
        } else {
            ui.allocate_ui(specimen_size, |ui| {
                if show_specimen_spinner {
                    ui.centered_and_justified(|ui| {
                        ui.add(egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE));
                    });
                }
            });
        }
        ui.separator();
        ui.label("Character coverage · click a glyph to select it");
        if self.glyphs.is_some() {
            self.coverage(
                ui,
                colors.text_primary,
                colors.text_secondary,
                colors.accent,
            );
        } else {
            let width = ui.available_width().min((COLUMNS as u32 * CELL) as f32);
            ui.allocate_ui(vec2(width, width * ROWS as f32 / COLUMNS as f32), |ui| {
                if show_coverage_spinner {
                    ui.centered_and_justified(|ui| {
                        ui.add(egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE));
                    });
                }
            });
        }
        ui.horizontal(|ui| {
            let label = self.selected.map_or_else(
                || "Select a character".to_owned(),
                |character| format!("Selected: {character} · U+{:04X}", character as u32),
            );
            if ui
                .add_enabled(
                    self.selected.is_some(),
                    ButtonRole::Secondary.button("Copy character", palette),
                )
                .clicked()
                && let Some(character) = self.selected
            {
                ui.ctx().copy_text(character.to_string());
            }
            ui.label(label);
        });
        ui.label(
            "Dim cells are missing from this font. Complex scripts are shown as individual glyphs.",
        );
        ui.separator();
        ui.label(&self.description);
    }

    fn specimen_controls(&mut self, ui: &mut Ui) {
        let faces = ttf_parser::fonts_in_collection(&self.document.bytes).unwrap_or(1);
        if faces > 1 {
            ui.label("Face");
            let mut selected = self.request.face + 1;
            if ui
                .add(egui::DragValue::new(&mut selected).range(1..=faces))
                .changed()
            {
                self.request.face = selected.saturating_sub(1);
                self.selected = None;
                self.sample = None;
                self.glyphs = None;
            }
        }
        if self.page == Page::Specimen {
            ui.label("Specimen");
            let size = ui
                .add(egui::Slider::new(&mut self.request.height, 90..=360).suffix(" px"))
                .on_hover_text("Specimen height (double-click to reset)");
            if clip_ui::sliders::slider_double_clicked(ui, &size) {
                self.request.height = 180;
            }
        }
        clip_ui::ui_ext::loading_icon_slot(
            ui,
            ui.scope_id().with("font-render-busy"),
            self.task.is_some(),
            "Rendering font…",
        );
    }
    fn show_details(&self, ui: &mut Ui) {
        let Some(details) = self
            .details
            .as_ref()
            .filter(|d| d.face == self.request.face)
        else {
            return;
        };
        let fields = match self.page {
            Page::Names => &details.names,
            Page::Layout => {
                ui.weak("GSUB substitutes glyphs. GPOS positions them. Each feature lists lookup indices and the scripts that use them.");
                &details.layout
            }
            Page::Container => &self.document.container,
            Page::Specimen => return,
        };
        egui::ScrollArea::vertical()
            .id_salt(("font-fields", self.page as u8))
            .show(ui, |ui| {
                if fields.is_empty() {
                    ui.label("No records found in this face.");
                }
                for (key, value) in fields {
                    ui.separator();
                    ui.horizontal_top(|ui| {
                        ui.add_sized(
                            [ui.available_width().min(190.) * 0.85, 18.],
                            egui::Label::new(egui::RichText::new(key).strong()).wrap(),
                        );
                        let text = egui::RichText::new(value);
                        let mono = self.page == Page::Container || self.page == Page::Layout;
                        ui.add(
                            egui::Label::new(if mono { text.monospace() } else { text })
                                .wrap()
                                .selectable(true),
                        );
                    });
                }
            });
    }
    fn block_controls(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Character range");
            egui::ComboBox::from_id_salt("font-block")
                .selected_text(if self.request.start == BLOCKS[self.block].1 {
                    BLOCKS[self.block].0
                } else {
                    "Custom"
                })
                .show_ui(ui, |ui| {
                    for (index, (name, start)) in BLOCKS.iter().enumerate() {
                        if ui.selectable_value(&mut self.block, index, *name).clicked() {
                            self.request.start = *start;
                        }
                    }
                });
            if ui
                .add_enabled(
                    self.request.start >= 128,
                    ButtonRole::Secondary.button("Previous characters", palette),
                )
                .clicked()
            {
                self.request.start -= 128;
            }
            if ui
                .add_enabled(
                    self.request.start <= 0x10FF7F,
                    ButtonRole::Secondary.button("Next characters", palette),
                )
                .clicked()
            {
                self.request.start = (self.request.start + 128).min(0x10FF80);
            }
            ui.label(format!(
                "U+{:04X}–U+{:04X}",
                self.request.start,
                self.request.start + 127
            ));
        });
    }
    fn coverage(&mut self, ui: &mut Ui, text: Color32, dim: Color32, accent: Color32) {
        let Some(texture) = &self.glyphs else { return };
        let displayed_start = self
            .displayed
            .as_ref()
            .map_or(self.request.start, |r| r.start);
        let width = ui.available_width().min((COLUMNS as u32 * CELL) as f32);
        let (response, painter) = ui.allocate_painter(
            vec2(width, width * ROWS as f32 / COLUMNS as f32),
            egui::Sense::click(),
        );
        let cell = width / COLUMNS as f32;
        painter.image(
            texture.id(),
            response.rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            text,
        );
        for index in 0..COLUMNS * ROWS {
            let rect = egui::Rect::from_min_size(
                response.rect.min
                    + vec2(
                        (index % COLUMNS) as f32 * cell,
                        (index / COLUMNS) as f32 * cell,
                    ),
                vec2(cell, cell),
            );
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(0.5_f32, dim),
                egui::StrokeKind::Middle,
            );
            if self.present.get(index) == Some(&false) {
                painter.line_segment(
                    [rect.left_top(), rect.right_bottom()],
                    egui::Stroke::new(0.5_f32, dim),
                );
            }
            if self
                .selected
                .is_some_and(|ch| ch as u32 == displayed_start + index as u32)
            {
                painter.rect_stroke(
                    rect.shrink(1.0),
                    0.0,
                    egui::Stroke::new(2.0_f32, accent),
                    egui::StrokeKind::Middle,
                );
            }
            if response.hover_pos().is_some_and(|pos| rect.contains(pos)) {
                let value = displayed_start + index as u32;
                response.clone().on_hover_text(format!(
                    "U+{value:04X}{}",
                    if self.present.get(index) == Some(&true) {
                        ""
                    } else {
                        " · missing"
                    }
                ));
                if response.clicked() && self.present.get(index) == Some(&true) {
                    self.selected = char::from_u32(value);
                }
            }
        }
    }
}

#[cfg(test)]
fn render(document: &Document, request: &Request, token: &AtomicBool) -> Result<Rendered, String> {
    render_with_details(document, request, token, true)
}
fn render_with_details(
    document: &Document,
    request: &Request,
    token: &AtomicBool,
    need_details: bool,
) -> Result<Rendered, String> {
    let face = ttf_parser::Face::parse(&document.bytes, request.face)
        .map_err(|e| format!("Cannot read font face: {e:?}"))?;
    let (_, description) = describe(
        &face,
        ttf_parser::fonts_in_collection(&document.bytes).unwrap_or(1),
        request.face,
    );
    let mut sample =
        tiny_skia::Pixmap::new(request.width, request.height).ok_or("Cannot allocate specimen")?;
    let lines: Vec<_> = request.text.lines().take(8).collect();
    let height = request.height as f32 / lines.len().max(1) as f32;
    for (index, line) in lines.iter().enumerate() {
        raster::draw(
            &mut sample,
            &face,
            line,
            index as f32 * height,
            height,
            [255; 3],
            token,
        )
        .ok_or("Rendering cancelled")?;
    }
    let mut glyphs = tiny_skia::Pixmap::new(COLUMNS as u32 * CELL, ROWS as u32 * CELL)
        .ok_or("Cannot allocate character grid")?;
    let mut present = Vec::with_capacity(COLUMNS * ROWS);
    for index in 0..COLUMNS * ROWS {
        if token.load(Ordering::Relaxed) {
            return Err("Rendering cancelled".into());
        }
        let Some(ch) = char::from_u32(request.start + index as u32) else {
            present.push(false);
            continue;
        };
        present.push(face.glyph_index(ch).is_some());
        let mut cell = tiny_skia::Pixmap::new(CELL, CELL).ok_or("Cannot allocate character")?;
        raster::draw(
            &mut cell,
            &face,
            &ch.to_string(),
            0.0,
            CELL as f32,
            [255; 3],
            token,
        )
        .ok_or("Rendering cancelled")?;
        glyphs.draw_pixmap(
            (index % COLUMNS) as i32 * CELL as i32,
            (index / COLUMNS) as i32 * CELL as i32,
            cell.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
    }
    let thumbnail = |pixmap: tiny_skia::Pixmap| ImageThumbnail {
        width: pixmap.width(),
        height: pixmap.height(),
        premultiplied_rgba: pixmap.take(),
    };
    Ok(Rendered {
        details: need_details.then(|| Details {
            face: request.face,
            names: metadata::fields(&face),
            layout: metadata::layout(&face),
        }),
        sample: thumbnail(sample),
        glyphs: thumbnail(glyphs),
        present,
        description,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("specimen.ttf");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../little-clip-render/assets/fonts")
                .join(name),
            &path,
        )
        .unwrap();
        (folder, path)
    }

    #[test]
    fn true_type_specimens_share_strip_reader_and_render_requested_coverage() {
        let (_folder, path) = fixture("NotoEmoji-Regular.ttf");
        let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        viewer.request.text = "0123".into();
        viewer.request.start = 0x2600;
        let source = crate::file_source::FileSource::capture(&path).unwrap();
        let token = AtomicBool::new(false);
        let strip = super::super::load(&path, &token);
        assert!(strip.font().is_some());
        assert!(strip.image.is_some());
        let first = render(&viewer.document, &viewer.request, &token).unwrap();
        assert_eq!((first.sample.width, first.sample.height), (1000, 180));
        assert_eq!(first.present.len(), COLUMNS * ROWS);
        assert!(first.present.iter().any(|present| *present));
        assert!(first.glyphs.premultiplied_rgba.iter().any(|byte| *byte > 0));
        viewer.request.text = "4567".into();
        let second = render(&viewer.document, &viewer.request, &token).unwrap();
        assert_ne!(
            first.sample.premultiplied_rgba,
            second.sample.premultiplied_rgba
        );
        viewer.request.start = 0x10FF80;
        let missing = render(&viewer.document, &viewer.request, &token).unwrap();
        assert!(missing.present.iter().all(|present| !present));
        viewer.request.start = 0xD800;
        let surrogates = render(&viewer.document, &viewer.request, &token).unwrap();
        assert!(surrogates.present.iter().all(|present| !present));
        source.check().unwrap();
        assert!(render(&viewer.document, &viewer.request, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn collection_faces_share_data_and_can_be_selected() {
        for (name, extension) in [
            ("NotoEmoji-Regular.ttf", "ttc"),
            ("NotoSansCJK-JP-Regular.ttf", "otc"),
        ] {
            let (folder, path) = fixture(name);
            let mut font = std::fs::read(path).unwrap();
            let tables = u16::from_be_bytes(font[4..6].try_into().unwrap()) as usize;
            for table in 0..tables {
                let offset = 12 + table * 16 + 8;
                let value = u32::from_be_bytes(font[offset..offset + 4].try_into().unwrap());
                font[offset..offset + 4].copy_from_slice(&(value + 20).to_be_bytes());
            }
            let mut collection = b"ttcf".to_vec();
            for value in [0x00010000_u32, 2, 20, 20] {
                collection.extend_from_slice(&value.to_be_bytes());
            }
            collection.extend(font);
            let path = folder.path().join(format!("collection.{extension}"));
            std::fs::write(&path, collection).unwrap();
            let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
            assert!(viewer.description.contains("2 faces"));
            viewer.request.face = 1;
            viewer.request.text = "0123".into();
            assert!(render(&viewer.document, &viewer.request, &AtomicBool::new(false)).is_ok());
            viewer.request.face = 2;
            assert!(render(&viewer.document, &viewer.request, &AtomicBool::new(false)).is_err());
        }
    }

    #[test]
    fn compressed_web_font_specimens_reuse_bounded_decode_and_strip_rendering() {
        for extension in ["woff", "woff2"] {
            let path = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/fixtures/fonts/latin.{extension}"));
            let viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
            assert!(viewer.description.contains("LittleClipFixture"));
            let token = AtomicBool::new(false);
            let rendered = render(&viewer.document, &viewer.request, &token).unwrap();
            assert!(rendered.present[33]); // Latin A
            assert!(
                rendered
                    .sample
                    .premultiplied_rgba
                    .iter()
                    .any(|byte| *byte > 0)
            );
            let preview = super::super::load(&path, &token);
            assert!(preview.font().is_some());
            assert!(preview.image.is_some());
            let folder = tempfile::tempdir().unwrap();
            let invalid = folder.path().join(format!("oversized.{extension}"));
            let mut bytes = std::fs::read(path).unwrap();
            bytes[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
            std::fs::write(&invalid, bytes).unwrap();
            assert!(Viewer::load(&invalid, &AtomicBool::new(false)).is_err());
        }
    }

    #[test]
    fn corrupt_font_and_invalid_collection_face_report_errors() {
        let (folder, path) = fixture("NotoEmoji-Regular.ttf");
        let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
        viewer.request.face = u32::MAX;
        assert!(render(&viewer.document, &viewer.request, &AtomicBool::new(false)).is_err());
        let invalid = folder.path().join("corrupt.ttf");
        std::fs::write(&invalid, b"not a font").unwrap();
        assert!(Viewer::load(&invalid, &AtomicBool::new(false)).is_err());
    }
}
