//! Project history stores texture identities. Keep their session pixels
//! separately under one budget, however many geometry edits share them.
use super::{ImageArtwork, Lab, Settings};
use crate::tools::art::ImageInput;
use egui::Ui;
use std::collections::VecDeque;

const BYTES: usize = 256 << 20;
const IMAGES: usize = 16;

#[derive(Default)]
pub(in super::super) struct History(VecDeque<ImageArtwork>);

impl History {
    fn retain(&mut self, s: &mut Settings, art: &ImageArtwork) {
        let id = art.original.id();
        s.image_revision = Some(id);
        self.0.retain(|e| e.original.id() != id);
        self.0.push_front(art.clone());
        let mut used = 0;
        let count = self
            .0
            .iter()
            .take(IMAGES)
            .take_while(|img| {
                used += img.full.len();
                used <= BYTES
            })
            .count();
        self.0.truncate(count);
    }

    pub(in super::super) fn install(
        &mut self,
        s: &mut Settings,
        input: &mut ImageInput,
        art: ImageArtwork,
    ) {
        self.retain(s, &art);
        input.install(art);
    }
}

impl Lab {
    pub(in super::super) fn sync_image_plate(&mut self, ui: &Ui, s: &mut Settings) {
        if self.mask_input.art.as_ref().map(|a| a.original.id()) != s.image_revision {
            self.restore_plate(s);
        }
        if self.mask_input.poll_loaded(ui)
            && let Some(image) = &self.mask_input.art
        {
            self.plate_history.retain(s, image);
        }
    }

    pub(super) fn restore_plate(&mut self, s: &mut Settings) {
        self.mask_input = ImageInput::default();
        self.mask_import.error = None;
        let Some(id) = s.image_revision else { return };
        if let Some(art) = self
            .plate_history
            .0
            .iter()
            .find(|a| a.original.id() == id)
            .cloned()
        {
            self.plate_history.install(s, &mut self.mask_input, art);
        } else {
            s.image_revision = None;
            self.mask_import.error=Some("This image is outside the plate history. Open its mask file or load the picture again.".into());
        }
    }
}
