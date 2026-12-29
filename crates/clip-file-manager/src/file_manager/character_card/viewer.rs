use super::foil;
use crate::{
    icons::Icon,
    image_preview::{DecodedImageData, ImagePreviewState},
    shell::StudioShell,
    text_preview::{InlineTextPreview, TextPreviewData},
    ui_appearance::WorkbenchColors,
};
use clip_file_formats::character_card::{self, Document, Section};
use egui::{Color32, ColorImage, Rect, TextureHandle, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;
use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(in crate::file_manager) struct Prepared {
    card: Document,
    pixels: ColorImage,
    json: Arc<TextPreviewData>,
}

impl Prepared {
    pub(in crate::file_manager) fn detect(
        image: &DecodedImageData,
        cancelled: &AtomicBool,
        graph: &mut Option<clip_file_formats::workflow::Graph>,
    ) -> Option<Self> {
        let mut card = character_card::document_with_workflow(
            &mut Cursor::new(image.encoded_bytes()),
            cancelled,
            graph,
        )?;
        if cancelled.load(Ordering::Relaxed) {
            return None;
        }
        let original = image.original_pixels();
        let small;
        let pixels = if original.width().max(original.height()) > 1440 {
            let scale = 1440.0 / original.width().max(original.height()) as f32;
            let scale_side = |px: u32| ((px as f32 * scale).round() as u32).max(1);
            small = image::imageops::thumbnail(
                original,
                scale_side(original.width()),
                scale_side(original.height()),
            );
            &small
        } else {
            original
        };
        let pixels = ColorImage::from_rgba_unmultiplied(
            [pixels.width() as usize, pixels.height() as usize],
            pixels.as_raw(),
        );
        let json =
            TextPreviewData::from_source(Arc::new(std::mem::take(&mut card.source)), Some("json"));
        Some(Self { card, pixels, json })
    }
}

pub(in crate::file_manager) struct Viewer {
    card: Document,
    image: Option<Box<ImagePreviewState>>,
    pixels: Option<ColorImage>,
    texture: Option<TextureHandle>,
    section: Option<Section>,
    json: InlineTextPreview,
    plain: bool,
}

impl Viewer {
    pub(in crate::file_manager) fn new(prepared: Prepared, image: Box<ImagePreviewState>) -> Self {
        let Prepared { card, pixels, json } = prepared;
        Self {
            section: card.fields.first().map(|f| f.section),
            card,
            image: Some(image),
            pixels: Some(pixels),
            texture: None,
            json: InlineTextPreview::new(json, vec2(640., 420.)),
            plain: false,
        }
    }

    pub(in crate::file_manager) fn keep_source_on_save_as(&mut self) {
        if let Some(image) = &mut self.image {
            image.keep_source_on_save_as();
        }
    }

    pub(in crate::file_manager) fn ui(
        &mut self,
        ui: &mut Ui,
        close: &mut bool,
        palette: &AppPalette,
    ) -> Option<Box<ImagePreviewState>> {
        let card = &self.card.summary;
        let mut studio = false;
        StudioShell::new("Character card", Icon::Image, palette, close)
            .with_badge(format!("AI card · {}", card.spec), None)
            .render_header(ui, |ui| {
                studio = ui
                    .button("Image Studio")
                    .on_hover_text(
                        "Open the original artwork. Re-encoding may remove the embedded character.",
                    )
                    .clicked();
                ui.checkbox(&mut self.plain, "Full art")
                    .on_hover_text("Show the full image without the frame or foil");
            });
        if studio {
            return self.image.take();
        }
        let colors = WorkbenchColors::from_palette(palette);
        if let Some(image) = self.pixels.take() {
            self.texture = Some(ui.ctx().load_texture(
                "character-card",
                image,
                egui::TextureOptions::LINEAR,
            ));
        }
        let body = ui.available_rect_before_wrap().shrink(12.);
        if !body.is_positive() {
            return None;
        }
        let mut text = body;
        if body.width() >= 575. {
            let left = Rect::from_min_size(body.min, vec2(body.width() * 0.4, body.height()));
            self.portrait(ui, left, colors);
            text.min.x = left.right() + 18.;
        } else {
            let top = Rect::from_min_size(body.min, vec2(body.width(), body.height() * 0.36));
            self.portrait(ui, top, colors);
            text.min.y = top.bottom() + 10.;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(text), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(text));
            self.details(ui, palette);
        });
        None
    }

    fn portrait(&self, ui: &Ui, panel: Rect, colors: WorkbenchColors) {
        let Some(texture) = &self.texture else {
            return;
        };
        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(panel));
        p.rect_filled(panel, 8., colors.recessed);
        if self.plain {
            let pixels = texture.resolution_vec2();
            let size = pixels * (panel.size() / pixels).min_elem();
            p.image(
                texture.id(),
                Rect::from_center_size(panel.center(), size),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            let h = panel.height().min(panel.width() / foil::ASPECT) * 0.82;
            let rect = Rect::from_center_size(panel.center(), vec2(h * foil::ASPECT, h));
            let tilt = foil::tilt(ui, rect, ui.scope_id().with("card-viewer"));
            foil::paint(&p, rect, texture, &self.card.summary.name, tilt);
        }
    }

    fn details(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let card = &self.card.summary;
        ui.add(egui::Label::new(egui::RichText::new(&card.name).heading()).truncate())
            .on_hover_text(&card.name);
        let mut metadata = Vec::new();
        if !card.creator.is_empty() {
            metadata.push(card.creator.clone());
        }
        if !card.version.is_empty() {
            metadata.push(format!("Version {}", card.version));
        }
        metadata.extend(card.tags.iter().map(|tag| format!("#{tag}")));
        if !metadata.is_empty() {
            let caption = metadata.join("  ·  ");
            ui.add(egui::Label::new(egui::RichText::new(&caption).weak()).truncate())
                .on_hover_text(caption);
        }
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for (section, label) in [
                (Section::Profile, "Profile"),
                (Section::Dialogue, "Dialogue"),
                (Section::Prompts, "Prompts"),
                (Section::Lore, "Lorebook"),
            ] {
                if self.card.fields.iter().any(|f| f.section == section) {
                    ui.selectable_value(&mut self.section, Some(section), label);
                }
            }
            ui.selectable_value(&mut self.section, None, "JSON");
        });
        ui.add_space(5.);
        let Some(section) = self.section else {
            self.json.resize(ui.available_size().max(vec2(1., 1.)));
            self.json.show(ui, palette);
            return;
        };
        egui::ScrollArea::vertical()
            .id_salt(("character-details", section as u8))
            .show(ui, |ui| {
                if (section == Section::Lore && card.lore > 256)
                    || (section == Section::Dialogue && card.greetings > 128)
                {
                    ui.weak("Long collection. See JSON for all entries.");
                }
                for (index, f) in self
                    .card
                    .fields
                    .iter()
                    .filter(|f| f.section == section)
                    .enumerate()
                {
                    let content = |ui: &mut Ui| {
                        let end = f.body.floor_char_boundary(32_768.min(f.body.len()));
                        let text = &f.body[..end];
                        ui.add(egui::Label::new(text).selectable(true).wrap());
                        if text.len() != f.body.len() {
                            ui.weak("Long field. See JSON for the full text.");
                        }
                    };
                    if section == Section::Lore || (section == Section::Dialogue && index > 0) {
                        egui::CollapsingHeader::new(&f.title)
                            .id_salt((section as u8, index))
                            .show(ui, content);
                    } else {
                        ui.strong(&f.title);
                        content(ui);
                    }
                    ui.add_space(10.);
                }
            });
    }
}
