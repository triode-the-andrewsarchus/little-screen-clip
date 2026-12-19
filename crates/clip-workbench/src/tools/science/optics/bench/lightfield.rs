//! Refocus registered RGB and polarized angular views. Files and temporary
//! results belong to the session, like other photographic source editors.
mod canvas;
mod controls;
mod files;
mod history;
mod overview;
mod render;

use super::{
    Bench, Kind, MAX_PARTS, Project,
    capture::{
        self, ResultImage,
        solve::{Map, Pixel, View},
    },
    data, imaging, preview, view,
};
use crate::tools::{art::ToolExport, image_view::Viewport, layout};
use clip_optics::lightfield::{self, Aperture, Array, Focus, Frame, Plane, Projection, Stack};
use egui::{Context, Ui};
use files::{Demo, Load, Views};
use std::sync::Arc;

#[derive(Clone, Copy, Default, PartialEq)]
enum Tab {
    #[default]
    Focus,
    Setup,
    Save,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Camera,
    Rays,
    Flat,
    Relay,
}

#[derive(Default)]
pub(super) struct Lab {
    pub editing: bool,
    views: Views,
    history: history::History,
    loader: data::Import<Load>,
    selected: usize,
    sheet: bool,
    linear: bool,
    tab: Tab,
    focus: Focus,
    view: View,
    angle: f32,
    viewport: Viewport,
    pipeline: render::Pipeline,
    canvas: canvas::Inspection,
    sheet_view: overview::Sheet,
    pending: Option<(u64, Focus, Action)>,
    opened: bool,
}

impl Lab {
    pub fn ready(&self) -> bool {
        self.pipeline.ready(self.views.revision, self.focus)
            && !self.loader.busy()
            && (self.tab != Tab::Setup || self.sheet_view.revision == Some(self.views.revision))
    }

    pub fn open(&mut self) {
        self.editing = true;
        if !self.opened {
            self.open_demo();
            self.opened = true;
        }
    }

    pub fn close(&mut self) {
        self.editing = false;
        self.pipeline.cancel();
        self.pending = None;
        self.loader = Default::default();
        self.sheet_view = Default::default();
    }

    fn poll(&mut self, ctx: &Context) {
        self.history.end_gesture(ctx);
        if let Some(input) = self.loader.poll(ctx) {
            let previous = self.snapshot();
            let whole = matches!(input, Load::Stack(..));
            match self.views.install(input) {
                Ok(index) => {
                    self.remember(previous, None);
                    self.selected = index;
                    if whole || self.views.complete.is_ok() {
                        self.tab = Tab::Focus;
                        self.viewport.fit();
                        self.canvas = Default::default();
                        self.focus = Focus {
                            z_mm: if self.views.demo == Demo::Calibrated {
                                10.
                            } else {
                                0.
                            },
                            ..Default::default()
                        };
                        self.view = View::Total;
                    } else {
                        self.tab = Tab::Setup;
                    }
                }
                Err(e) => self.loader.error = Some(e),
            }
        }
        self.pipeline.tick(ctx, &self.views, self.focus);
    }

    fn request_apply(&mut self, action: Action) {
        self.pending = Some((self.views.revision, self.focus, action));
        if let (Ok(s), Some(p)) = (&self.views.complete, &self.pipeline.shown)
            && p.plane.map.size != s.size()
        {
            self.pipeline.native = true;
        }
    }

    fn take_action(&mut self) -> Option<(Action, ResultImage)> {
        let (revision, focus, action) = self.pending?;
        if (revision, focus) != (self.views.revision, self.focus)
            || self.pipeline.error.is_some()
            || self.loader.busy()
        {
            self.pending = None;
            return None;
        }
        let stack = self.views.complete.as_ref().ok()?;
        let product = self.pipeline.shown.as_ref()?;
        if !self.pipeline.ready(revision, focus) || product.plane.map.size != stack.size() {
            return None;
        }
        let mut result = product.plane.clone();
        if matches!(action, Action::Rays | Action::Camera) {
            result.angular = Some(stack.clone());
        }
        self.close();
        Some((action, result))
    }

    fn header(&mut self, ui: &mut Ui, can_apply: bool, save: &mut ToolExport) {
        ui.horizontal_wrapped(|ui| {
            if super::back_to_bench(ui) {
                self.close();
            }
            ui.strong("Light field");
            let ready = can_apply && self.ready();
            for (action, title, hint) in [
                (
                    Action::Rays,
                    "Use angular rays",
                    "The entrance pupil selects the views.",
                ),
                (
                    Action::Flat,
                    "Use focus plane",
                    "Use the refocused Stokes plane as a flat source.",
                ),
                (
                    Action::Relay,
                    "Use in 4f",
                    "Keep the mask and use independent Stokes emitters.",
                ),
            ] {
                if ui
                    .add_enabled(ready, egui::Button::new(title))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.request_apply(action);
                }
            }
            if self.pipeline.busy() || self.pending.is_some() {
                ui.spinner();
                if self.pipeline.native && ui.small_button("Cancel native").clicked() {
                    self.pipeline.cancel();
                    self.pending = None;
                }
            }
            if let Some(p) = &self.pipeline.shown {
                let [w, h] = p.plane.map.size;
                let original = self
                    .views
                    .complete
                    .as_ref()
                    .is_ok_and(|s| s.size() == [w, h]);
                ui.weak(format!(
                    "{w} × {h} · {}",
                    if original { "Original" } else { "Preview" }
                ));
            }
            save.export_status(ui, &["views.lsclight", "refocus.lscstokes", "refocus.png"]);
        });
    }
}

impl Bench {
    pub(super) fn light_field_editor(&mut self, ui: &mut Ui, h: f32, save: &mut ToolExport) {
        let top = ui.cursor().top();
        let can_apply = self.project.scene.len() < MAX_PARTS
            || self.project.scene.iter().any(|p| p.kind == Kind::Source);
        let source = self.capture.source().and_then(|s| s.map);
        let lab = &mut self.light_field;
        lab.poll(ui.ctx());
        lab.header(ui, can_apply, save);
        if !lab.editing {
            return;
        }
        let height = (h - ui.cursor().top() + top).max(190.);
        layout::panes(ui, height, 303., |left, right| {
            egui::ScrollArea::vertical()
                .id_salt("angular-controls")
                .min_scrolled_height(0.)
                .auto_shrink([false, false])
                .show(left, |ui| lab.controls(ui, source, save));
            lab.viewer(right);
        });
        if let Some((action, result)) = lab.take_action() {
            self.apply_light_field(action, result);
        }
    }

    fn apply_light_field(&mut self, action: Action, result: ResultImage) {
        self.detached = false;
        self.preview.clear();
        if action == Action::Relay {
            self.map_to_relay(result);
            return;
        }
        if action == Action::Camera {
            let mut camera = Project::default();
            let half = 0.5 * result.map.pitch_mm.unwrap_or(0.075) * f64::from(result.map.size[1]);
            camera.scene[0].half = half;
            camera.scene[1].half = 29.;
            camera.scene[2].half = half;
            self.project.scene = camera.scene;
            self.project.imaging = camera.imaging;
            self.project.rgb = true;
            self.selected = 0;
            self.camera = Default::default();
        }
        self.adopt_source(result);
        self.project.wave.active = false;
        if matches!(action, Action::Rays | Action::Camera) {
            self.project.imaging.active = true;
            self.page = imaging::Page::Diagram;
        }
    }
}

#[cfg(test)]
mod tests;
