//! Portable Fourier drawings and image plates. The receiving bench owns
//! the source, viewing analyzer and spatial sampling.
mod history;
pub(super) use history::History;

use super::*;
use crate::tools::art::ImageArtwork;
use clip_optics::{
    archive::{Drawing as Document, MaskFile},
    mask::plate::Bitmap,
};
use egui::Context;
use std::{path::PathBuf, sync::atomic::AtomicBool};

const LIMIT: usize = MaskFile::LIMIT;

impl Settings {
    fn document(&self) -> Document {
        Document::new(
            self.mask.clone(),
            (self.input.independent() || self.jones_relay()).then_some(self.polarized.pupil),
        )
    }
}

/// A decoded plate and its placement are installed together. Both texture
/// preparation and serialization of the original pixels run off the UI thread.
#[derive(Clone)]
pub(super) struct Filter {
    drawing: Document,
    plate: Option<(Bitmap, ImageArtwork)>,
}

impl Filter {
    fn read(ctx: &Context, bytes: &[u8], cancel: &AtomicBool) -> Result<Self, String> {
        let (file, rgba) = MaskFile::read(bytes, cancel)?;
        let plate = if let Some(layer) = file.image {
            let [w, h] = layer.size;
            let image =
                RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or("Invalid image plate size.")?;
            Some((layer, ImageArtwork::new(ctx, image)))
        } else {
            None
        };
        Ok(Self {
            drawing: file.drawing,
            plate,
        })
    }
    fn encode(&self) -> Result<Vec<u8>, String> {
        let file = MaskFile {
            drawing: self.drawing.clone(),
            image: self.plate.as_ref().map(|(layer, _)| *layer),
        };
        let pixels = self
            .plate
            .as_ref()
            .map_or(&[][..], |(_, a)| a.full.as_raw().as_slice());
        file.encode(pixels, &false.into())
    }
}

impl Lab {
    pub(super) fn plate_pixels(&self, s: &Settings) -> Option<(TextureId, Arc<RgbaImage>)> {
        self.mask_input
            .art
            .as_ref()
            .filter(|a| s.image_mask != ImageMask::Off && s.image_revision == Some(a.original.id()))
            .map(|a| (a.original.id(), a.full.clone()))
    }

    fn filter(&self, s: &Settings) -> Option<Filter> {
        let plate = if s.image_mask == ImageMask::Off {
            None
        } else {
            let a = self.mask_input.art.as_ref()?;
            Some((s.bitmap(&a.full), a.clone()))
        };
        Some(Filter {
            drawing: s.document(),
            plate,
        })
    }

    pub(super) fn install_mask(&mut self, s: &mut Settings, filter: Filter) {
        // A recall or clear supersedes a still-loading file.
        self.mask_import = Default::default();
        s.mode = Mode::Relay;
        s.guide = None;
        s.mask = filter.drawing.mask;
        self.panel = Pane::Mask;
        self.editor = Default::default();
        self.plate_grab = None;
        if let Some((layer, art)) = filter.plate {
            self.plate_history.install(s, &mut self.mask_input, art);
            s.image_mask = layer.mode;
            s.image_plate = layer.plate;
            s.image_delay_nm = layer.delay_nm;
        } else {
            self.mask_input = Default::default();
            s.image_revision = None;
            s.image_plate = None;
            s.image_mask = ImageMask::Off;
        }
        s.polarized.pupil = filter.drawing.pupil.unwrap_or_default();
        if let Some(pupil) = filter.drawing.pupil {
            if !s.input.independent() {
                s.polarized.jones = true;
            }
            if pupil.pattern.orientation == clip_optics::relay::polarized::Orientation::Drawing {
                self.paint_axes();
            }
        }
    }

    pub(super) fn mask_presets(&mut self, ui: &mut Ui, s: &mut Settings) {
        ui.horizontal_wrapped(|ui| {
            let complete = s.image_mask == ImageMask::Off || self.mask_input.art.is_some();
            if ui
                .add_enabled(complete, egui::Button::new("Remember").small())
                .on_hover_text("Remember this filter, including its active image plate.")
                .on_disabled_hover_text("Load the missing plate or turn Image mask off.")
                .clicked()
            {
                self.bookmark = self.filter(s);
            }
            if let Some(stored) = &self.bookmark
                && ui.small_button("Recall").clicked()
            {
                self.install_mask(s, stored.clone());
            }
            if ui
                .small_button("Clear plane")
                .on_hover_text("Clear the drawing, image layer and polarization pattern")
                .clicked()
            {
                self.install_mask(
                    s,
                    Filter {
                        drawing: Document::new(Mask::default(), None),
                        plate: None,
                    },
                );
            }
        });
    }

    pub fn open_mask(&mut self, ctx: &Context, path: PathBuf) {
        self.panel = Pane::Mask;
        let ctx = ctx.clone();
        self.mask_import.start(
            Some(path),
            "Open mask…",
            LIMIT,
            move |_, bytes, cancel| Filter::read(&ctx, bytes, cancel),
        );
    }

    pub(super) fn mask_files(&mut self, ui: &mut Ui, s: &Settings, save: &mut ToolExport) {
        let ctx = ui.ctx().clone();
        self.mask_import
            .button(ui, "Open mask…", LIMIT, move |_, bytes, cancel| {
                Filter::read(&ctx, bytes, cancel)
            });
        let ctx = ui.ctx().clone();
        self.mask_import.paste(ui, Media::Mask, move |bytes| {
            Filter::read(&ctx, bytes, &false.into())
        });
        if let Some(filter) = self.filter(s) {
            if filter.drawing.pupil.is_some() {
                ui.weak("Includes pupil axes and delay. The receiving bench supplies the light and analyzer.");
            }
            if let Some((layer, _)) = &filter.plate {
                let [w, h] = layer.size;
                ui.weak(format!(
                    "Includes the full {w} × {h} image. Turn Image mask off to omit it."
                ));
            }
            Media::Mask.offer(ui, save, "fourier.lscmask", LIMIT, move || filter.encode());
        } else {
            ui.weak("Load the missing image or turn Image mask off to save the drawing.");
        }
        save.export_status(ui, &["fourier.lscmask"]);
        ui.weak("Load into another relay or drag the file onto the bench.");
    }

    pub fn drop_mask_image(&mut self, ctx: &Context, path: &std::path::Path, s: &Settings) -> bool {
        if self.panel == Pane::Design && s.mode == Mode::Relay {
            self.design.open_photo(ctx, path);
            return true;
        }
        if self.panel != Pane::Mask || s.mode != Mode::Relay || s.image_mask == ImageMask::Off {
            return false;
        }
        self.mask_input.open(ctx, path.to_owned());
        true
    }
}

#[cfg(test)]
mod tests;
