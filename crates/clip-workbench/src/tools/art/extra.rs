//! Art tools share the palette editor’s background image reader and guarded exports.
mod color;
mod gradient;
mod images;
mod lighting;
mod typography;

use super::super::cache::Cache;
use super::super::history;
use super::{
    measure::hex,
    palette::{
        files::Files,
        graph::{Rgb, color},
        picker::Picker,
    },
};
use egui::{Color32, Key, Ui, util::undoer::Undoer, vec2};

pub(crate) const TABS: &[&str] = &[
    "Color lab",
    "Color vision",
    "Gradients",
    "Compare",
    "Pixel art",
    "Typography",
    "Lighting",
    "Textures",
];

#[derive(Default)]
pub(crate) struct State {
    lab: color::Lab,
    gradient: gradient::Studio,
    images: images::Studio,
    typography: typography::Studio,
    lighting: lighting::Studio,
    export: Files,
}
pub(super) fn accepts_image(index: usize) -> bool {
    matches!(index, 1 | 3 | 4)
}
impl State {
    pub(super) fn open_image(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        path: std::path::PathBuf,
    ) {
        self.images.open(ctx, index, path);
    }
    pub(crate) fn saving(&self) -> bool {
        self.export.saving()
    }
    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        self.export.poll(ctx);
    }
    pub(crate) fn show(&mut self, ui: &mut Ui, index: usize, slots: Option<&crate::SlotManager>) {
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt(("art-extra", index))
            .show(ui, |ui| {
                ui.push_id(("art-extra", index), |ui| match index {
                    0 => self.lab.show(ui, height),
                    i if accepts_image(i) => self.images.show(
                        ui,
                        index,
                        height,
                        slots.and_then(|s| s.left_hand()),
                        &mut self.export,
                    ),
                    2 => self.gradient.show(ui, height, &mut self.export),
                    5 => self.typography.show(ui, height),
                    6 => self.lighting.show(ui, height, &mut self.export),
                    _ => {
                        ui.heading("Procedural textures");
                        ui.weak("TODO · texture design and generation");
                    }
                });
            });
    }
}

fn choices(ui: &mut Ui, selected: &mut usize, names: &[&str]) {
    for (i, name) in names.iter().enumerate() {
        ui.selectable_value(selected, i, *name);
    }
}
