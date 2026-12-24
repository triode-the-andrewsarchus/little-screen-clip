//! Photo source authoring shares the same floating, spatial Stokes map as
//! the calibrated capture. The model is saved in layouts. Session images
//! and estimated depth are supplied explicitly, never fetched on open.
mod canvas;
mod controls;
mod geometry;
mod job;
mod model;
mod render;
mod shade;

use super::{Bench, Emission, Kind, MAX_PARTS, capture::solve::View, imaging};
use crate::tools::{
    art::{ImageInput, ToolExport},
    image_view::Viewport,
    layout,
};
use egui::{TextureId, Ui};
use geometry::Inputs;
use job::{Key, Pipeline};
pub(super) use model::Design;
use model::{Mode, Relief};
use render::Guide;
use std::path::Path;

#[derive(Default, Clone, Copy, PartialEq)]
enum Drop {
    #[default]
    Photo,
    Relief,
    Mask,
}

#[derive(Default)]
pub(super) struct Editor {
    pub editing: bool,
    brush: canvas::Brush,
    view: View,
    angle: f32,
    guide: Option<Guide>,
    pub relief: ImageInput,
    pub groups: ImageInput,
    drop: Drop,
    infer: imaging::Depth,
    infer_key: Option<TextureId>,
    infer_error: Option<String>,
    processing: bool,
    selected: usize,
    viewport: Viewport,
    pipeline: Pipeline,
    undo: egui::util::undoer::Undoer<Design>,
    native: bool,
    picking: bool,
}

impl Editor {
    pub fn drop_file(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        match self.drop {
            Drop::Photo => return false,
            Drop::Relief => self.relief.open(ctx, path.to_owned()),
            Drop::Mask => self.groups.open(ctx, path.to_owned()),
        }
        true
    }

    fn inputs(&mut self, ui: &Ui, photo: &ImageInput, d: &Design) -> (Key, Inputs) {
        self.relief.poll_loaded(ui);
        self.groups.poll_loaded(ui);
        let id = |input: &ImageInput| input.art.as_ref().map(|a| a.original.id());
        let data = |input: &ImageInput| input.art.as_ref().map(|a| a.full.clone());
        let textures = [id(photo), id(&self.relief), id(&self.groups)];
        let mut inputs = Inputs {
            photo: data(photo),
            relief: data(&self.relief),
            groups: data(&self.groups),
            ..Default::default()
        };
        self.processing = false;
        if self.infer_key != textures[0] {
            self.infer = Default::default();
            self.infer_key = None;
            self.infer_error = None;
        }
        if let Some(key) = self.infer_key
            && let Some(art) = &photo.art
            && d.relief == Relief::Neural
        {
            match self.infer.get(ui.ctx(), key, &art.full, None) {
                Ok(Some(image)) => inputs.depth = Some(image),
                Ok(None) => self.processing = true,
                Err(e) => self.infer_error = Some(e),
            }
        }
        let key = Key {
            design: d.clone(),
            textures,
            neural: inputs.depth.is_some(),
        };
        (key, inputs)
    }

    fn header(
        &mut self,
        ui: &mut Ui,
        d: &mut Design,
        key: &Key,
        can_apply: bool,
        save: &mut ToolExport,
    ) -> Option<(super::capture::ResultImage, bool)> {
        let mut applied = None;
        let back = super::controls::studio_header(ui, "Photo source studio", None, |ui| {
            if crate::tools::history(ui, &mut self.undo, d) {
                self.brush.active = None;
            }
            let ready = self.pipeline.ready(key) && *d == key.design;
            if ui
                .add_enabled(ready && can_apply, egui::Button::new("Use as source"))
                .on_hover_text("Use this floating Stokes map for all photo emitters.")
                .clicked()
            {
                applied = self
                    .pipeline
                    .shown
                    .as_ref()
                    .map(|p| (p.result.clone(), false));
            }
            if ui
                .add_enabled(ready && can_apply, egui::Button::new("Use in 4f"))
                .on_hover_text(
                    "Enter the ideal 4f relay with independent Stokes emitters. The mask stays in place.",
                )
                .clicked()
            {
                applied = self.pipeline.shown.as_ref().map(|p| (p.result.clone(), true));
            }
            if let Some(p) = &self.pipeline.shown {
                let [w, h] = p.result.map.size;
                ui.strong(p.result.map.source_name());
                ui.weak(format!(
                    "{w} × {h} · {}",
                    if p.native() { "Native" } else { "Preview" }
                ));
                if !p.native()
                    && ui
                        .add_enabled(
                            ready,
                            egui::Button::new(format!("Build {} × {}", p.size[0], p.size[1])),
                        )
                        .clicked()
                {
                    self.native = true;
                    ui.ctx().request_repaint();
                }
                ui.add_enabled_ui(ready, |ui| {
                    let map = p.result.map.clone();
                    map.exchange(ui, save, "source.lscstokes");
                });
            }
            if self.pipeline.busy() {
                ui.spinner();
                let (stage, done, total) = self.pipeline.progress.read();
                if total > 0 {
                    ui.weak(format!("{stage} {:.0}%", 100. * done as f32 / total as f32));
                }
                if ui.small_button("Cancel").clicked() {
                    self.pipeline.cancel();
                }
            }
        });
        if back {
            self.close();
        }
        applied
    }

    fn close(&mut self) {
        self.editing = false;
        self.pipeline.cancel();
        self.brush.active = None;
    }
}

impl Bench {
    pub(super) fn source_menu(&mut self, ui: &mut Ui, photo: &super::super::photo::Photo) {
        let menu = ui.menu_button("Photo light…", |ui| {
            ui.strong("Single photograph");
            self.capture.original_button(ui);
            if ui.button("Merge RAW bracket…").clicked() {
                self.capture.bracket.open = true;
                ui.close();
            }
            for (artistic, title) in [(false, "Unpolarized"), (true, "Artistic")] {
                if ui.button(title).clicked() {
                    self.set_source(Emission::Photo);
                    self.capture.keep_rgb_source();
                    if let Some(p) = self
                        .project
                        .scene
                        .first_mut()
                        .filter(|p| p.kind == Kind::Source)
                    {
                        if artistic {
                            if p.light.degree == 0. {
                                p.light.degree = 0.65;
                                p.light.highlights = true;
                            }
                        } else {
                            p.light.degree = 0.;
                            p.light.highlights = false;
                        }
                    }
                    ui.close();
                }
            }
            self.depth_menu(ui, photo);
            ui.separator();
            ui.strong("Design a spatial source");
            for (mode, title) in [
                (Mode::Painted, "Painted…"),
                (Mode::Estimated, "Estimated…"),
                (Mode::Rendered, "Rendered scene…"),
            ] {
                if ui.button(title).clicked() {
                    self.author.editing = true;
                    self.author.guide = None;
                    self.author.view = View::Analyzer;
                    self.author.drop = Drop::Photo;
                    self.project.source_design.mode = mode;
                    self.author.undo = Default::default();
                    ui.close();
                }
            }
            ui.separator();
            ui.strong("Calibrated exposures");
            if ui
                .button("Light field…")
                .on_hover_text(
                    "Refocus a camera array or emit a different Stokes image along each direction.",
                )
                .clicked()
            {
                self.light_field.open();
                ui.close();
            }
            for (full, title) in [(false, "Measured linear…"), (true, "Measured full…")] {
                if ui.button(title).clicked() {
                    self.capture.acquire(full);
                    ui.close();
                }
            }
        });
        menu.response.on_hover_text("Define how a photo emits light, create a scene or measure polarization from multiple exposures.");
    }

    pub(super) fn source_editor(
        &mut self,
        ui: &mut Ui,
        h: f32,
        photo: &mut super::super::photo::Photo,
        item: Option<&crate::ClipItem>,
        save: &mut ToolExport,
    ) {
        photo.poll_input(ui);
        let top = ui.cursor().top();
        let can_apply = self.project.scene.len() < MAX_PARTS
            || self
                .project
                .scene
                .first()
                .is_some_and(|p| p.kind == Kind::Source);
        let d = &mut self.project.source_design;
        let e = &mut self.author;
        let (key, inputs) = e.inputs(ui, &photo.input, d);
        e.pipeline
            .tick(ui.ctx(), key.clone(), inputs, std::mem::take(&mut e.native));
        let apply = e.header(ui, d, &key, can_apply, save);
        if let Some((result, relay)) = apply {
            e.close();
            if relay {
                self.map_to_relay(result);
            } else {
                self.adopt_source(result);
            }
            return;
        }
        let area = ui.available_rect_before_wrap();
        let height = (h - ui.cursor().top() + top).max(210.);
        layout::panes(ui, height, 330., |left, right| {
            egui::ScrollArea::vertical()
                .id_salt("source-controls")
                .auto_shrink([false, false])
                .show(left, |ui| {
                    e.controls(ui, d, &mut photo.input, item);
                });
            e.canvas(right, d, save);
        });
        if photo.hovering {
            crate::tools::file_input::drop_overlay(
                ui,
                area,
                match e.drop {
                    Drop::Photo => "Drop source photograph",
                    Drop::Mask => "Drop grayscale material mask",
                    Drop::Relief => "Drop height or normal map",
                },
            );
        }
    }
}

#[cfg(test)]
mod tests;
