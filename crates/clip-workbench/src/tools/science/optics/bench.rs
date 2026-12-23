//! Small-angle and geometric rays share the same interactive work surface.
mod branch;
mod canvas;
mod capture;
mod catalog;
mod controls;
mod crystal;
mod custom_glass;
mod data;
mod detector;
mod fresnel;
mod grin;
mod imaging;
mod inspector;
mod lens;
mod light;
mod lightfield;
mod material;
mod observer;
mod paraxial;
mod picker;
mod plate;
mod polarization;
mod prescription;
mod preset_browser;
mod presets;
mod preview;
mod probe;
mod project;
mod sampling;
mod snap;
mod source;
mod spectrum;
mod tiles;
mod trace;
mod visual;
mod wave;

use super::{CHANNELS, accent, value, view};
use Kind::*;
pub(super) use controls::{reset_drag, reset_field, reset_value_slider, section};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, vec2};
use project::{MAX_PARTS, Project};
use trace::{Emission, Kind, Part, V, crossing, trace};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum InspectorTab {
    #[default]
    Part,
    Bench,
    Trace,
}

pub(in crate::tools::science) struct Bench {
    capture: capture::Capture,
    light_field: lightfield::Lab,
    wave: wave::Lab,
    author: source::Editor,
    ray_inspector: polarization::Inspector,
    project: Project,
    files: project::Files,
    undo: egui::util::undoer::Undoer<Project>,
    selected: usize,
    inspector_tab: InspectorTab,
    was_tracing: bool,
    grab: Option<canvas::DragMode>,
    snap_hud: Option<(snap::SnapGuide, String)>,
    picker: picker::Picker,
    presets: preset_browser::PresetBrowser,
    camera: canvas::Camera,
    fraction: f32,
    pub(in crate::tools::science) detached: bool,
    glow: bool,
    peek_bench: bool,
    observer: observer::Viewer,
    preview: preview::Preview,
    page: imaging::Page,
    quality: imaging::QualityPanel,
    study: imaging::Study,
}
impl Default for Bench {
    fn default() -> Self {
        Self {
            capture: Default::default(),
            light_field: Default::default(),
            wave: Default::default(),
            author: Default::default(),
            ray_inspector: Default::default(),
            project: Project::default(),
            files: Default::default(),
            undo: Default::default(),
            selected: 1,
            inspector_tab: InspectorTab::Part,
            was_tracing: false,
            grab: None,
            snap_hud: None,
            picker: Default::default(),
            presets: preset_browser::PresetBrowser::default(),
            camera: Default::default(),
            fraction: 0.52,
            detached: false,
            glow: false,
            peek_bench: false,
            observer: Default::default(),
            preview: Default::default(),
            page: Default::default(),
            quality: Default::default(),
            study: Default::default(),
        }
    }
}
// Both pickers contain controls (search, categories, placement mode) that
// must stay interactive until the user actually chooses an item.
fn picker_menu(ui: &mut Ui, label: &str, width: f32, body: impl FnOnce(&mut Ui)) {
    use egui::containers::menu::{MenuButton, MenuConfig};
    MenuButton::new(label)
        .config(MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside))
        .ui(ui, |ui| {
            ui.set_width(width);
            body(ui);
        });
}

fn back_to_bench(ui: &mut Ui) -> bool {
    ui.button("Back to bench").on_hover_text("Esc").clicked()
        || !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
}

#[cfg(test)]
fn primary_button(pos: Pos2, pressed: bool, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

#[cfg(test)]
fn drag_between<T>(h: &mut egui_kittest::Harness<'_, T>, a: Pos2, b: Pos2) {
    h.hover_at(a);
    h.step();
    h.drag_at(a);
    h.step();
    h.hover_at(b);
    h.step();
    h.drop_at(b);
    h.step();
}

impl Bench {
    pub fn drop_photo(&mut self, ctx: &egui::Context, path: &std::path::Path) -> bool {
        self.preview.close_polarimeter();
        use data::media::Media;
        let media = path
            .extension()
            .and_then(|v| v.to_str())
            .and_then(Media::for_extension);
        if matches!(media, Some(Media::Mask | Media::Field)) {
            self.light_field.close();
            self.project.wave.active = true;
            self.author.editing = false;
            self.capture.editing = false;
            if media == Some(Media::Mask) {
                self.wave.open_mask(ctx, path.to_owned());
            } else {
                self.wave.open_field(path.to_owned());
            }
            return true;
        }
        if media == Some(Media::LightField)
            || self.light_field.editing && media != Some(Media::Capture)
        {
            self.capture.editing = false;
            self.author.editing = false;
            self.light_field.editing = true;
            self.light_field.drop_file(path.to_owned());
            return true;
        }
        if matches!(media, Some(Media::Stokes | Media::Capture)) {
            self.light_field.close();
            self.author.editing = false;
            self.capture.editing = true;
        }
        if self.capture.editing {
            self.capture.drop_file(ctx, path.to_owned());
            return true;
        }
        if self.author.editing {
            return self.author.drop_file(ctx, path);
        }
        if self.project.wave.active {
            return self.wave.drop_mask_image(ctx, path, &self.project.wave)
                || self.wave.drop_exposure(ctx, path, &self.project.wave);
        }
        if self.capture.drop_original(ctx, path) {
            return true;
        }
        self.capture.single();
        if !self.project.photo() {
            self.set_source(Emission::Photo);
        }
        false
    }
    fn set_source(&mut self, mode: Emission) {
        let scene = &mut self.project.scene;
        if scene.first().is_none_or(|p| p.kind != Source) {
            if scene.len() >= MAX_PARTS {
                return;
            }
            scene.insert(0, Part::new(Source, 20.));
        }
        scene[0].emission = mode;
        self.selected = 0;
    }
    fn remove(&mut self) {
        let s = &mut self.project.scene;
        if self.selected >= s.len() {
            return;
        }
        s.remove(self.selected);
        if let Some(i) = s.iter().position(|p| p.kind == Source)
            && i != 0
        {
            s.swap(0, i);
        }
        self.selected = self.selected.saturating_sub(1);
        self.grab = None;
        self.snap_hud = None;
    }
    fn insert(&mut self, mut part: Part, duplicate: bool) {
        let scene = &mut self.project.scene;
        if scene.len() >= MAX_PARTS {
            return;
        }
        if duplicate {
            part.pos.x = (part.pos.x + part.thick.max(14.) + 12.).min(10000.);
        } else {
            part.pos = self.camera.placement(scene);
        }
        self.selected = scene.len();
        scene.push(part);
    }
    fn place_kind(&mut self, kind: Kind, emission: Option<Emission>, at: Option<V>) {
        if self.project.scene.len() >= MAX_PARTS
            || (kind == Plate && self.project.scene.iter().any(|p| p.kind == Plate))
        {
            return;
        }
        let mut part = Part::new(kind, 0.);
        if kind == Source {
            let mode = emission.unwrap_or(Emission::Photo);
            part.emission = mode;
            if mode == Emission::Point {
                part.half_angle = 45.;
            } else if mode == Emission::SingleRay {
                part.light.power = 2.;
            }
            if self.project.scene.first().is_none_or(|p| p.kind != Source) {
                self.set_source(mode);
                self.project.scene[0].half_angle = part.half_angle;
                self.project.scene[0].light.power = part.light.power;
                if let Some(pos) = at {
                    self.project.move_component(0, pos);
                }
                return;
            }
        }
        if let Some(pos) = at {
            part.pos = pos;
            self.selected = self.project.scene.len();
            self.project.scene.push(part);
        } else {
            self.insert(part, false);
        }
    }
    fn add_menu(&mut self, ui: &mut Ui) {
        if let Some(action) = self.picker.show(ui, &self.project.scene) {
            // Insertion (including click-to-place) requires the editable diagram.
            self.page = imaging::Page::Diagram;
            self.inspector_tab = InspectorTab::Part;
            match action {
                picker::Action::Insert(kind, emission) => {
                    self.picker.placement = None;
                    self.place_kind(kind, emission, None);
                }
                picker::Action::ArmPlace(kind, emission) => {
                    self.picker.placement = Some((kind, emission));
                }
            }
            ui.close();
        }
    }
    fn layout_menu(&mut self, ui: &mut Ui) {
        let label = match &self.presets.active_preset {
            Some(name) => {
                let mut short: String = name.chars().take(20).collect();
                if name.chars().count() > 20 {
                    short.push('…');
                }
                format!("Layouts · {short}")
            }
            None => "Layouts".to_owned(),
        };
        let full = self.presets.active_preset.clone();
        let resp = ui
            .scope(|ui| {
                picker_menu(ui, &label, 480., |ui| {
                    if let Some(action) = self.presets.show(ui) {
                        match action {
                            preset_browser::Action::NewBench => {
                                let mut fresh = Project::default();
                                fresh.imaging.active = self.project.imaging.active;
                                self.install(fresh);
                                self.presets.active_preset = None;
                                self.files.loaded_name = None;
                            }
                            preset_browser::Action::Load {
                                group,
                                index,
                                name,
                                mut project,
                            } => {
                                project.imaging.active |= self.project.imaging.active;
                                if (group, index) == presets::SPLIT_SPOT {
                                    self.page = imaging::Page::Quality;
                                    self.quality =
                                        imaging::QualityPanel::polarized(project.scene[0].light);
                                }
                                self.install(*project);
                                self.presets.active_preset = Some(name.to_owned());
                                self.files.loaded_name = Some(name.to_owned());
                                self.selected =
                                    presets::initial_selection(group, index, &self.project.scene);
                            }
                        }
                        ui.close();
                    }
                });
            })
            .response;
        if let Some(name) = full {
            resp.on_hover_text(format!("Active layout: {name}"));
        }
    }
    fn toolbar(
        &mut self,
        ui: &mut Ui,
        save: &mut super::ToolExport,
        photo: &mut super::photo::Photo,
    ) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(
                    !self.project.wave.active && !self.project.imaging.active,
                    "Section",
                )
                .clicked()
            {
                self.project.wave.active = false;
                self.project.imaging.active = false;
            }
            if ui
                .selectable_label(
                    !self.project.wave.active && self.project.imaging.active,
                    "Full field",
                )
                .clicked()
            {
                self.project.wave.active = false;
                self.project.imaging.active = true;
            }
            if ui
                .selectable_label(self.project.wave.active, "Wave optics · 4f")
                .clicked()
            {
                self.project.wave.active = true;
                self.detached = false;
                self.preview.clear();
            }
            ui.separator();
            self.layout_menu(ui);
            self.project_controls(ui, save, photo);
            if crate::tools::history(ui, &mut self.undo, &mut self.project) {
                self.grab = None;
                self.snap_hud = None;
            }
            ui.separator();
            if ui
                .button("Observer…")
                .on_hover_text(
                    "Telescope pupils, eye optics and a subpixel microscope on a snapshot of the preview",
                )
                .clicked()
            {
                self.open_observer(photo);
            }
            self.source_menu(ui);
            self.capture.toolbar(ui);
            save.export_status(ui, &["optics.json", "optics.lscbench"]);
        });
        if self.project.wave.active {
            return;
        }
        self.wave.suspend();
        ui.horizontal_wrapped(|ui| {
            if self.project.scene.len() < MAX_PARTS {
                picker_menu(ui, "+ Component", 512., |ui| self.add_menu(ui));
            } else {
                ui.add_enabled(false, egui::Button::new("+ Component"));
            }
            if let Some((kind, _)) = self.picker.placement {
                let name = Part::new(kind, 0.).name();
                if ui
                    .button(format!("Placing: {name} ×"))
                    .on_hover_text("Click on the bench to drop, or press Esc to cancel")
                    .clicked()
                {
                    self.picker.placement = None;
                }
            }
            ui.separator();
            let mode = self
                .project
                .scene
                .first()
                .filter(|p| p.kind == Source)
                .map(|p| p.emission);
            for (m, label) in [
                (Emission::Photo, "Photo"),
                (Emission::Collimated, "Parallel"),
                (Emission::Point, "Point"),
            ] {
                if ui
                    .selectable_label(mode == Some(m), label)
                    .on_hover_text("Primary source")
                    .clicked()
                {
                    self.set_source(m);
                }
            }
            ui.separator();
            ui.toggle_value(&mut self.glow, "Glow").on_hover_text(
                "Additive beams and polished glass. Dispersive diagrams use extra wavelengths. This can slow drawing. Detector settings stay unchanged.",
            );
            if ui
                .button("Fit")
                .on_hover_text("Frame all components · double-click empty space · F")
                .clicked()
            {
                self.camera = Default::default();
            }
            ui.weak(format!("{:.0}%", self.camera.zoom_pct()));
            if self.project.photo() || self.detached {
                ui.separator();
                ui.toggle_value(&mut self.detached, "Preview window")
                    .on_hover_text(
                        "Show the source and plate in a separate window. Close it to dock them here.",
                    );
            }
        });
        self.workspace_tabs(ui);
        self.selected = self
            .selected
            .min(self.project.scene.len().saturating_sub(1));
        self.handle_shortcuts(ui);
    }
    fn workspace_tabs(&mut self, ui: &mut Ui) {
        if self.project.imaging.active {
            if self.project.imaging.sequential(&self.project.scene) {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Workspace");
                    ui.selectable_value(&mut self.page, imaging::Page::Diagram, "Bench");
                    ui.selectable_value(&mut self.page, imaging::Page::Quality, "Image quality");
                    ui.selectable_value(&mut self.page, imaging::Page::Optimize, "Optimize");
                    ui.selectable_value(&mut self.page, imaging::Page::Tolerances, "Tolerances");
                    ui.selectable_value(&mut self.page, imaging::Page::Ghosts, "Ghosts");
                });
            } else {
                self.page = imaging::Page::Diagram;
                egui::Frame::new()
                    .fill(view::plot_bg(ui))
                    .corner_radius(4.)
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.weak("Full field · Following individual paths — single-train analysis (Quality, Optimize, Tolerances, Ghosts) requires one axial lens train");
                    });
            }
        } else {
            self.page = imaging::Page::Diagram;
        }
        if self.page != imaging::Page::Diagram {
            self.picker.placement = None;
            self.grab = None;
        }
    }
    fn handle_shortcuts(&mut self, ui: &Ui) {
        if ui.ctx().text_edit_focused() || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        ui.input_mut(|i| {
            if (self.picker.placement.is_some() || self.project.imaging.stray.only.is_some())
                && i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
            {
                self.picker.placement = None;
                self.project.imaging.stray.isolate(None);
                return;
            }
            if self.page == imaging::Page::Diagram {
                self.diagram_shortcuts(i);
            }
        });
    }
    fn diagram_shortcuts(&mut self, i: &mut egui::InputState) {
        if i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
            || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
        {
            self.remove();
            return;
        }
        let duplicate_key = i.consume_key(egui::Modifiers::CTRL, egui::Key::D)
            || i.consume_key(egui::Modifiers::MAC_CMD, egui::Key::D);
        if duplicate_key
            && let Some(p) = self.project.scene.get(self.selected).cloned()
            && p.kind != Plate
        {
            self.insert(p, true);
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::F) {
            self.camera = Default::default();
        }
        let scene_len = self.project.scene.len();
        if scene_len > 0 {
            if i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab) {
                self.selected = (self.selected + scene_len - 1) % scene_len;
            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) {
                self.selected = (self.selected + 1) % scene_len;
            }
        }
        if i.consume_key(egui::Modifiers::NONE, egui::Key::M)
            && let Some(p) = self.project.scene.get_mut(self.selected)
        {
            p.muted = !p.muted;
        }
        self.nudge_selection(i);
    }
    fn nudge_selection(&mut self, i: &mut egui::InputState) {
        if let Some(p) = self.project.scene.get(self.selected) {
            let mods = i.modifiers;
            let fine = mods.ctrl || mods.command;
            let step = if mods.shift {
                10.
            } else if fine {
                0.1
            } else {
                1.
            };
            let mut axis = |pos, neg| {
                i32::from(i.consume_key(mods, pos)) - i32::from(i.consume_key(mods, neg))
            };
            use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, CloseBracket, OpenBracket};
            let delta = V::new(
                axis(ArrowRight, ArrowLeft) as f64,
                axis(ArrowDown, ArrowUp) as f64,
            ) * step;
            let rotation = axis(CloseBracket, OpenBracket);
            if delta != V::zeros() {
                self.project.move_component(self.selected, p.pos + delta);
            }
            if rotation != 0 {
                let p = &mut self.project.scene[self.selected];
                p.angle =
                    canvas::normalize_angle(p.angle + rotation as f64 * if fine { 1. } else { 5. });
            }
        }
    }
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        h: f32,
        save: &mut super::ToolExport,
        photo: &mut super::photo::Photo,
        item: Option<&crate::ClipItem>,
    ) {
        if self.observer.active {
            self.observer.show(ui, h, save);
            return;
        }
        if self.polarimeter(ui, h, save) {
            return;
        }
        self.poll_original(ui.ctx());
        self.capture.poll(ui.ctx());
        if self.light_field.editing {
            self.quality.suspend();
            self.wave.suspend();
            self.light_field_editor(ui, h, save);
            return;
        }
        if self.author.editing
            || self.capture.editing
            || self.project.wave.active
            || !self.project.imaging.active
            || self.page != imaging::Page::Quality
        {
            self.quality.suspend();
        }
        if self.author.editing {
            self.source_editor(ui, h, photo, item, save);
            return;
        }
        if self.capture.editing {
            self.capture_editor(ui, h, photo.hovering, save);
            return;
        }
        let top = ui.cursor().top();
        self.toolbar(ui, save, photo);
        let height = (h - ui.cursor().top() + top).max(250.);
        if self.project.wave.active {
            self.wave_lab(ui, height, save, photo, item);
            return;
        }
        let mut preview_ready = false;
        let sidebar_w = (ui.available_width() * 0.27).clamp(326., 380.);
        crate::tools::layout::panes(ui, height, sidebar_w, |left, right| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt(self.page as u8)
                .show(left, |ui| {
                    if self.studying() {
                        self.study.config(
                            ui,
                            &self.project,
                            self.page == imaging::Page::Tolerances,
                        );
                    } else {
                        self.inspector(ui)
                    }
                });
            for (i, p) in self.project.scene.iter().enumerate() {
                if let Some(lens) = &p.lens
                    && let Err(msg) = lens.check(p)
                {
                    right.colored_label(
                        right.visuals().warn_fg_color,
                        format!("Lens {} · {msg}", i + 1),
                    );
                    if right.button("Edit this lens").clicked() {
                        self.selected = i;
                    }
                    self.preview.clear();
                    self.canvas(right, (height - 170.).max(100.), self.project.nm);
                    return;
                }
            }
            if self.project.imaging.active
                && let Err((part, msg)) = self.project.check_image()
            {
                right.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, msg);
                    if let Some(bad) = part
                        && let Some(p) = self.project.scene.get(bad)
                        && ui
                            .button(format!("Select {} · {}", bad + 1, p.name()))
                            .clicked()
                    {
                        self.selected = bad;
                    }
                    if ui.button("Switch to Section").clicked() {
                        self.project.imaging.active = false;
                        self.page = imaging::Page::Diagram;
                    }
                });
                self.preview.clear();
                self.canvas(right, (height - 150.).max(100.), self.project.nm);
                return;
            }
            let nm = self.project.nm;
            if self.project.photo() {
                preview_ready = true;
                self.photo_bench(right, height, photo, item, save);
            } else {
                self.preview.clear();
                self.canvas(right, (height - 112.).max(120.), nm);
            }
        });
        if self.detached {
            self.preview_window(ui.ctx(), photo, save, preview_ready);
        }
    }

    fn preview_window(
        &mut self,
        ctx: &egui::Context,
        photo: &super::photo::Photo,
        save: &mut super::ToolExport,
        ready: bool,
    ) {
        let id = egui::ViewportId::from_hash_of("optical_bench_previews");
        let viewport =
            crate::tools::standalone::viewport("Optical bench · Previews", "optical-previews");
        ctx.show_viewport_immediate(id, viewport, |root, _| {
            if root.ctx().input(|i| i.viewport().close_requested()) {
                self.detached = false;
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                return;
            }
            egui::CentralPanel::default().show(root, |ui| {
                if ready {
                    self.plate_preview(ui, photo, ui.available_height(), save);
                } else if self.project.photo() {
                    ui.label("Correct the highlighted bench settings to resume the preview.");
                } else {
                    ui.label("Choose Photo on the optical bench to preview the source and plate.");
                }
            });
        });
    }
    fn studying(&self) -> bool {
        self.project.imaging.active
            && matches!(
                self.page,
                imaging::Page::Optimize | imaging::Page::Tolerances
            )
    }
    fn photo_bench(
        &mut self,
        ui: &mut Ui,
        height: f32,
        photo: &mut super::photo::Photo,
        item: Option<&crate::ClipItem>,
        save: &mut super::ToolExport,
    ) {
        // A tall optical stack can outgrow a small host window. Keep
        // both views live, including their shared selection and jobs.
        let docked = !self.detached && self.receives_image();
        let compact =
            (height < 570. || ui.available_width() < 530.) && self.page != imaging::Page::Quality;
        if !compact {
            self.photo_workspace(ui, height, photo, item, save);
            return;
        }
        let mut top = false;
        let mut end = false;
        if docked {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Jump to");
                top = ui.small_button("Apparatus").clicked();
                end = ui.small_button("Photos").clicked();
            });
        }
        let workspace = if docked {
            height.max(740.)
        } else {
            height.max(370.)
        };
        egui::ScrollArea::vertical()
            .id_salt(("optical-stack", self.page as u8))
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
            .show(ui, |ui| {
                if top {
                    ui.scroll_to_cursor(Some(egui::Align::Min));
                }
                self.photo_workspace(ui, workspace, photo, item, save);
                if end {
                    ui.scroll_to_cursor(Some(egui::Align::Max));
                }
            });
    }

    fn quality_view(
        &mut self,
        ui: &mut Ui,
        h: f32,
        photo: &super::photo::Photo,
        save: &mut super::ToolExport,
    ) {
        let source = self.capture.photo(photo);
        egui::ScrollArea::vertical()
            .id_salt("quality")
            .min_scrolled_height(0.)
            .max_height(h.max(0.))
            .show(ui, |ui| {
                self.quality.show(ui, &mut self.project, source, h, save)
            });
        if let Some(plan) = self.quality.plan.take() {
            self.page = self.study.load(&self.project, plan);
        }
        if let Some(picture) = self.quality.picture.take() {
            match picture.signal {
                imaging::Signal::Intensity(shot) => self.wave.receive_picture(
                    &mut self.project,
                    sampling::Exposure { shot, linear: true },
                    picture.span_mm,
                    &picture.lines,
                ),
                imaging::Signal::Stokes(plate) => self.wave.receive_plate(&mut self.project, plate),
            }
            self.detached = false;
            self.preview.clear();
        }
    }

    fn photo_workspace(
        &mut self,
        ui: &mut Ui,
        height: f32,
        photo: &mut super::photo::Photo,
        item: Option<&crate::ClipItem>,
        save: &mut super::ToolExport,
    ) {
        let area = ui.available_rect_before_wrap();
        let bottom = ui.cursor().top() + height;
        if !self.photographic_input(ui) {
            photo.poll_input(ui);
            photo.input.show(ui, item);
        }
        if self.project.imaging.active && self.page == imaging::Page::Quality {
            self.quality_view(ui, bottom - ui.cursor().top(), photo, save);
            return;
        }
        let available = (bottom - ui.cursor().top() - 132.).max(160.);
        let diagram = if !self.detached && self.receives_image() {
            available * self.fraction
        } else {
            available
        };
        if self.studying() {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.peek_bench, false, "Study report");
                ui.selectable_value(&mut self.peek_bench, true, "Peek bench");
                if self.peek_bench {
                    self.study.peek_controls(ui);
                }
            });
            if self.peek_bench {
                self.canvas(ui, diagram, self.project.nm);
            } else if let Some(candidate) = self.study.review(ui, diagram.max(290.)) {
                self.install(candidate);
                self.page = imaging::Page::Diagram;
                return;
            }
        } else if self.project.imaging.active && self.page == imaging::Page::Ghosts {
            imaging::paths(ui, &mut self.project, diagram, &mut self.selected);
        } else {
            self.canvas(ui, diagram, self.project.nm);
        }
        if !self.detached {
            if self.receives_image() {
                self.divider(ui, available);
            }
            self.plate_preview(ui, photo, bottom - ui.cursor().top(), save);
        }
        if photo.hovering {
            crate::tools::file_input::drop_overlay(
                ui,
                area.intersect(ui.clip_rect()),
                "Drop source photo or layout",
            );
        }
    }
    fn receives_image(&self) -> bool {
        self.project.scene.iter().any(|p| p.kind == Plate)
            && self.project.scene.iter().any(|p| p.kind == Source)
    }

    fn plate_preview(
        &mut self,
        ui: &mut Ui,
        photo: &super::photo::Photo,
        space: f32,
        save: &mut super::ToolExport,
    ) {
        if self.receives_image() {
            let source = self.capture.photo(photo);
            let Some(source) = source else {
                ui.weak("Loading source photo…");
                return;
            };
            let p = self.study.preview(&self.project, self.studying());
            if self.preview.show(ui, p, source, space, save) {
                self.project.imaging.stray.isolate(None);
            }
        } else {
            self.preview.clear();
            ui.weak("Add a source and a plate to receive the image.");
        }
    }
    fn divider(&mut self, ui: &mut Ui, available: f32) {
        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 12.), Sense::drag());
        let color = if r.hovered() || r.dragged() {
            accent(ui)
        } else {
            ui.visuals().weak_text_color()
        };
        ui.painter().hline(
            rect.x_range(),
            rect.center().y,
            (1., color.gamma_multiply(0.45)),
        );
        ui.painter().rect_filled(
            Rect::from_center_size(rect.center(), vec2(68., 4.)),
            2.,
            color,
        );
        if r.dragged() {
            self.fraction = (self.fraction + r.drag_delta().y / available).clamp(0.18, 0.82);
        }
        r.on_hover_cursor(egui::CursorIcon::ResizeVertical);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_cancels_placement_and_analysis_pages_ignore_delete() {
        let mut bench = Bench::default();
        bench.project.imaging.active = true;
        let original = bench.project.clone();
        bench.picker.placement = Some((Thin, None));
        let mut h = egui_kittest::Harness::builder().build_ui_state(
            |ui, b: &mut Bench| {
                b.workspace_tabs(ui);
                b.handle_shortcuts(ui);
                assert!(!ui.input(|i| i.key_pressed(egui::Key::Escape)));
            },
            bench,
        );
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(h.state().picker.placement.is_none());
        for page in [
            imaging::Page::Optimize,
            imaging::Page::Tolerances,
            imaging::Page::Ghosts,
            imaging::Page::Quality,
        ] {
            h.state_mut().picker.placement = Some((Thin, None));
            h.state_mut().page = page;
            h.key_press(egui::Key::Delete);
            h.run_steps(3);
            assert!(h.state().page == page);
            assert!(h.state().picker.placement.is_none());
            assert!(h.state().project == original);
        }
    }

    #[test]
    fn show_renders_section_and_all_full_field_pages() {
        let mut bench = Bench::default();
        let mut save = super::super::ToolExport::default();
        let mut photo = super::super::photo::Photo::default();
        let ctx = egui::Context::default();
        let pages = [
            (false, imaging::Page::Diagram),
            (true, imaging::Page::Diagram),
            (true, imaging::Page::Quality),
            (true, imaging::Page::Optimize),
            (true, imaging::Page::Tolerances),
            (true, imaging::Page::Ghosts),
        ];
        for (width, height) in [(640., 400.), (960., 540.), (1920., 1080.), (3840., 2160.)] {
            for (active, page) in pages {
                bench.project.imaging.active = active;
                bench.page = page;
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    bench.show(ui, height - 20., &mut save, &mut photo, None);
                });
                out.textures_delta.clear();
                let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
                assert!(!primitives.is_empty());
                for item in primitives {
                    if let egui::epaint::Primitive::Mesh(mesh) = item.primitive {
                        assert!(mesh.vertices.iter().all(|v| v.pos.is_finite()));
                    }
                }
            }
        }
    }

    #[test]
    fn show_renders_all_studios_without_panic_or_nonfinite_meshes() {
        let studios: [(&str, fn(&mut Bench)); 5] = [
            ("wave", |b| b.project.wave.active = true),
            ("observer", |b| b.observer.active = true),
            ("source", |b| b.author.editing = true),
            ("capture", |b| b.capture.editing = true),
            ("lightfield", |b| b.light_field.open()),
        ];
        for (width, height) in [(1150., 740.), (1680., 980.)] {
            for (name, enter) in studios {
                let ctx = egui::Context::default();
                let mut bench = Bench::default();
                let mut save = super::super::ToolExport::default();
                let mut photo = super::super::photo::Photo::default();
                enter(&mut bench);
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, height))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    bench.show(ui, height - 20., &mut save, &mut photo, None);
                });
                out.textures_delta.clear();
                let primitives = ctx.tessellate(out.shapes, out.pixels_per_point);
                assert!(
                    !primitives.is_empty(),
                    "studio {name} at {width}x{height} rendered empty primitives"
                );
                for item in primitives {
                    if let egui::epaint::Primitive::Mesh(mesh) = item.primitive {
                        assert!(
                            mesh.vertices.iter().all(|v| v.pos.is_finite()),
                            "studio {name} at {width}x{height} emitted non-finite mesh vertex"
                        );
                    }
                }
                bench.light_field.close();
            }
        }
    }

    #[test]
    fn folded_layout_keeps_full_field_without_sequential_analysis() {
        let mut proj = presets::make(0, 0);
        proj.imaging.active = true;
        assert!(proj.check_image().is_ok());
        let mirror = Part::new(Mirror, 50.);
        proj.scene.insert(1, mirror);
        assert!(proj.check_image().is_ok());
        assert!(!proj.imaging.sequential(&proj.scene));
    }
}
