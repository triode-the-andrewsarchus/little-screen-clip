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
    lighting_mode: usize,
    pub(super) export: Files,
}
pub(super) fn accepts_image(index: usize) -> bool {
    matches!(index, 1 | 3 | 4 | 6)
}
impl State {
    pub(super) fn suspend(&mut self) {
        self.images.relight.suspend();
    }

    pub(super) fn lab_color(&mut self, index: usize, color: Color32) {
        self.lab.set_color(index, super::palette::graph::rgb(color));
    }
    pub(super) fn open_image(
        &mut self,
        ctx: &egui::Context,
        index: usize,
        path: std::path::PathBuf,
    ) {
        if index == 6 {
            self.lighting_mode = 0;
        }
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
                    6 => {
                        let start = ui.cursor().top();
                        ui.horizontal_wrapped(|ui| {
                            choices(
                                ui,
                                &mut self.lighting_mode,
                                &["Relight photo", "Shading reference"],
                            );
                            if self.lighting_mode == 0 {
                                ui.weak("IC-Light · local GPU");
                            }
                        });
                        let h = height - (ui.cursor().top() - start);
                        if self.lighting_mode == 0 {
                            self.images.show(
                                ui,
                                6,
                                h,
                                slots.and_then(|s| s.left_hand()),
                                &mut self.export,
                            );
                        } else {
                            self.suspend();
                            self.lighting.show(ui, h, &mut self.export);
                        }
                    }
                    i if accepts_image(i) => self.images.show(
                        ui,
                        index,
                        height,
                        slots.and_then(|s| s.left_hand()),
                        &mut self.export,
                    ),
                    2 => self.gradient.show(ui, height, &mut self.export),
                    5 => self.typography.show(ui, height),
                    // TODO: design the procedural generator as a separate project.
                    _ => crate::tools::view::notice(
                        ui,
                        crate::Icon::Grid,
                        "Procedural textures",
                        "Planned for a future update",
                    ),
                });
            });
    }
}

fn choices(ui: &mut Ui, selected: &mut usize, names: &[&str]) {
    for (i, name) in names.iter().enumerate() {
        ui.selectable_value(selected, i, *name);
    }
}
