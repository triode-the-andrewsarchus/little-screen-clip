//! A common reference, file and clipboard source for image tools.
use super::palette::{
    artwork::{Artwork, Reference},
    files::Files,
};
use egui::Ui;

#[derive(Default)]
pub(in crate::tools) struct Input {
    pub(in crate::tools) art: Option<Artwork>,
    files: Files,
    initial: bool,
}
impl Input {
    /// Replace an outstanding input request only after the edited snapshot
    /// is complete. Never let an older file or stock example replace it.
    pub(in crate::tools) fn install(&mut self, art: Artwork) {
        self.initial = true;
        self.files = Files::default();
        self.art = Some(art);
    }
    pub(in crate::tools) fn open(&mut self, ctx: &egui::Context, path: std::path::PathBuf) {
        self.initial = true;
        self.files.open_path(ctx, path);
    }
    pub(in crate::tools) fn poll(&mut self, ui: &mut Ui, reference: Reference) -> bool {
        if !self.initial {
            self.files.reference(ui.ctx(), reference);
            self.initial = true;
        }
        self.poll_loaded(ui)
    }
    /// Polls an optional user-supplied image without installing a stock example.
    pub(in crate::tools) fn poll_loaded(&mut self, ui: &Ui) -> bool {
        if let Some(a) = self.files.poll_image(ui.ctx()) {
            self.art = Some(a);
            return true;
        }
        false
    }
    pub(in crate::tools) fn show(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>) {
        ui.horizontal_wrapped(|ui| self.controls(ui, item));
    }
    pub(in crate::tools) fn controls(&mut self, ui: &mut Ui, item: Option<&crate::ClipItem>) {
        if let Some(a) = &self.art {
            ui.strong(format!("{} × {}", a.full.width(), a.full.height()));
        }
        self.files.image_input(ui, item, self.art.as_ref());
        self.files.notice_ui(ui);
    }
}
