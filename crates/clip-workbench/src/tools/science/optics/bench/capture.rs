//! A capture is a session photo source. Layouts never contain private paths.
mod align;
mod input;
pub(super) mod solve;

use super::{Bench, Emission, Kind, MAX_PARTS, Part, preview, view};
use crate::BackgroundJobs;
use crate::tools::{art::ToolExport, image_view::Viewport, science::accent};
use egui::{Context, Sense, TextureHandle, Ui, pos2, vec2};
use image::RgbaImage;
use input::{ANGLES, Batch, Request, ResultImage, Shots};
use little_clip_core::jobs::task::Task;
use solve::{Options, View};
use std::{path::PathBuf, sync::Arc, time::Duration};

pub(super) struct Capture {
    pub editing: bool,
    active: bool,
    target: usize,
    shots: Shots,
    options: Options,
    result: Option<ResultImage>,
    job: Option<Task<Result<Option<Batch>, String>>>,
    error: Option<String>,
    path: String,
    view: View,
    angle: f32,
    viewport: Viewport,
    last_fit_scale: f32,
    display: Option<(View, f32, TextureHandle, Arc<RgbaImage>)>,
}
impl Default for Capture {
    fn default() -> Self {
        Self {
            editing: false,
            active: false,
            target: 0,
            shots: Default::default(),
            options: Default::default(),
            result: None,
            job: None,
            error: None,
            path: String::new(),
            view: Default::default(),
            angle: 0.,
            viewport: Viewport::default(),
            last_fit_scale: 1.,
            display: None,
        }
    }
}
impl Capture {
    fn start(&mut self, ctx: &Context, request: Request) {
        let new_set =
            self.shots[0].as_ref().is_some_and(|s| s.demo) && matches!(request, Request::File(..));
        let (shots, options) = if new_set {
            (Shots::default(), Options::default())
        } else {
            (self.shots.clone(), self.options)
        };
        let ctx = ctx.clone();
        self.error = None;
        self.job = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                let result = input::run(&ctx, shots, options, request, cancel);
                ctx.request_repaint();
                result
            },
        ));
    }
    pub fn poll(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        let Some(done) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(25));
            return;
        };
        self.job = None;
        match done.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(None) => {}
            Err(e) => self.error = Some(e),
            Ok(Some(batch)) => {
                self.options = batch.options;
                self.shots = batch.shots;
                self.target = self.shots.iter().position(Option::is_none).unwrap_or(0);
                self.result = batch.result;
                if self.result.is_none() && self.shots.iter().all(Option::is_some) {
                    self.error = Some("The four photos need matching dimensions.".into());
                }
                self.display = None;
            }
        }
    }
    pub fn drop_file(&mut self, ctx: &Context, path: PathBuf) {
        if self.job.is_none() {
            self.start(ctx, Request::File(self.target, Some(path)));
        }
    }
    pub fn single(&mut self) {
        self.active = false;
    }
    pub fn source(&self) -> Option<preview::Source<'_>> {
        let r = self.result.as_ref().filter(|_| self.active)?;
        Some(preview::Source {
            original: &r.texture,
            full: &r.total,
            small: &r.total,
            map: Some(&r.map),
        })
    }
    pub fn toolbar(&mut self, ui: &mut Ui) {
        if ui
            .button(if self.source().is_some() {
                "Edit CPL capture…"
            } else {
                "CPL capture…"
            })
            .on_hover_text("Reconstruct linear polarization from four exposures")
            .clicked()
        {
            self.editing = true;
        }
        if self.source().is_some() && ui.button("Single photo").clicked() {
            self.single();
        }
    }
    // The diagram traces a whole row. Combine its Stokes components before
    // deriving the axis, so opposite polarizations cancel in the diagram too.
    pub fn diagram_source(&self, mut source: Part, row: f64, channel: Option<usize>) -> Part {
        let Some(result) = self
            .result
            .as_ref()
            .filter(|_| self.active && source.emission == Emission::Photo)
        else {
            return source;
        };
        let [w, h] = result.map.size;
        let y = (((row + 1.) * 0.5 * f64::from(h)) as u32).min(h - 1);
        let samples = &result.map.pixels[(y * w) as usize..][..w as usize];
        let mut sum = solve::Pixel::default();
        for pixel in samples {
            for k in 0..3 {
                let c = channel.unwrap_or(k);
                sum.i[k] += pixel.i[c];
                sum.q[k] += pixel.q[c];
                sum.u[k] += pixel.u[c];
            }
        }
        let (degree, axis) = sum.strength_angle();
        source.light.degree = degree.into();
        source.light.axis = axis.into();
        source.light.gradient = 0.;
        source.light.ellipticity = 0.;
        source
    }
    fn slot(&mut self, ui: &mut Ui, i: usize) {
        let chooser = clip_studios::ui_ext::is_zenity_available();
        let mut frame = egui::Frame::group(ui.style()).inner_margin(5.);
        if self.target == i {
            frame.stroke = egui::Stroke::new(1.5, accent(ui));
            frame.fill = accent(ui).gamma_multiply(0.08);
        }
        frame.show(ui, |ui| {
            ui.set_min_width((ui.available_width() - 2.).max(0.));
            ui.horizontal(|ui| {
                let (r, resp) = ui.allocate_exact_size(vec2(84., 57.), Sense::click());
                ui.painter().rect_filled(r, 3., view::plot_bg(ui));
                let shot = self.shots[i].clone();
                if let Some(shot) = &shot {
                    let preview = &shot.preview[self.options.linear as usize];
                    let size = preview.size_vec2();
                    let scale = (r.shrink(1.).size() / size).min_elem();
                    egui::Image::new(preview)
                        .paint_at(ui, egui::Rect::from_center_size(r.center(), size * scale));
                }
                if resp.clicked() {
                    self.target = i;
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(ANGLES[i]);
                        if ui
                            .button(if shot.is_some() {
                                "Replace…"
                            } else {
                                "Open…"
                            })
                            .clicked()
                        {
                            self.target = i;
                            if chooser {
                                self.start(ui.ctx(), Request::File(i, None));
                            }
                        }
                        if shot.is_some()
                            && ui
                                .small_button("×")
                                .on_hover_text("Clear this exposure slot")
                                .clicked()
                        {
                            self.shots[i] = None;
                            self.result = None;
                            self.display = None;
                            self.target = i;
                        }
                        let next = (i + 1) % 4;
                        if ui
                            .small_button("⇄")
                            .on_hover_text(format!("Swap with {}", ANGLES[next]))
                            .clicked()
                        {
                            self.shots.swap(i, next);
                            self.result = None;
                            self.display = None;
                            if self.shots.iter().all(Option::is_some) {
                                self.start(ui.ctx(), Request::Process);
                            }
                        }
                    });
                    let name = self.shots[i]
                        .as_ref()
                        .map_or("Select for drop", |s| s.name.as_str());
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(name);
                });
            });
        });
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("Four exposures");
            if ui
                .button("Car window")
                .on_hover_text("Load the bundled OPID029 capture · Luo et al. · CC BY 4.0")
                .clicked()
            {
                self.start(ui.ctx(), Request::Demo);
            }
        });
        ui.weak("Keep the CPL on. Lock exposure and focus, then rotate 45° in the same direction for each shot.");
        for i in 0..4 {
            ui.push_id(i, |ui| self.slot(ui, i));
        }
        if self.shots[0].as_ref().is_some_and(|s| s.demo) {
            ui.weak("Opening your own photo starts a new set.");
        } else {
            ui.weak(format!(
                "Drop a photo for {}. Click a thumbnail to change the target.",
                ANGLES[self.target]
            ));
        }
        if !clip_studios::ui_ext::is_zenity_available() {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.path)
                        .hint_text("Photo path")
                        .desired_width(196.),
                );
                if ui.button("Load").clicked() {
                    self.drop_file(ui.ctx(), self.path.trim().into());
                }
            });
        }
        ui.separator();
        let before = self.options;
        ui.horizontal(|ui| {
            ui.strong("Input");
            ui.selectable_value(&mut self.options.linear, false, "sRGB");
            ui.selectable_value(&mut self.options.linear, true, "Linear");
        });
        ui.checkbox(&mut self.options.align, "Align frames")
            .on_hover_text("Correct small shifts and crop to the shared area.");
        ui.checkbox(&mut self.options.calibrate, "Match exposures")
            .on_hover_text("Estimate relative exposure from opposing pairs. Leave off for fixed manual exposures.");
        ui.checkbox(
            &mut self.options.protect,
            "Suppress unreliable polarization",
        )
        .on_hover_text("Reduce polarization where opposing pairs disagree or the sensor clipped.");
        ui.checkbox(&mut self.options.reverse, "Reverse rotation direction")
            .on_hover_text("Swap the 45° and 135° orientations.");
        if self.options != before && self.shots.iter().all(Option::is_some) {
            self.start(ui.ctx(), Request::Process);
        }
        if let Some(r) = &self.result {
            egui::Grid::new("registration").show(ui, |ui| {
                ui.weak("Frame");
                ui.weak("Shift · px");
                ui.weak("Gain");
                ui.end_row();
                for (k, label) in ANGLES.iter().enumerate() {
                    let [x, y] = r.map.shifts[k];
                    ui.label(*label);
                    ui.monospace(format!("{x:+}, {y:+}"));
                    ui.monospace(format!("{:.3}×", r.map.gain[k]));
                    ui.end_row();
                }
            });
        }
    }
    fn view_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (View::Analyzer, "Virtual CPL"),
                (View::Total, "Total light"),
                (View::Strength, "Strength"),
                (View::Angle, "Angle"),
                (View::Minimum, "Minimum"),
                (View::Maximum, "Maximum"),
                (View::Confidence, "Confidence"),
            ] {
                ui.selectable_value(&mut self.view, mode, label);
            }
        });
        match self.view {
            View::Analyzer => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 370.).clamp(175., 540.);
                    crate::tools::view::value_slider(ui, "888°", &mut self.angle, 0., |v| {
                        egui::Slider::new(v, 0.0..=180.)
                            .suffix("°")
                            .text("Analyzer")
                    });
                    for (i, name) in ANGLES.iter().enumerate() {
                        let target_angle = i as f32 * 45.;
                        if ui
                            .selectable_label((self.angle - target_angle).abs() < 0.5, *name)
                            .clicked()
                        {
                            self.angle = target_angle;
                        }
                    }
                });
            }
            View::Angle => {
                ui.weak("Red 0°   ·   yellow 30°   ·   green 60°   ·   cyan 90°   ·   blue 120°   ·   magenta 150°. Darker areas have weaker polarization.");
            }
            View::Strength => {
                ui.weak("Degree of linear polarization · black 0% to white 100%");
            }
            View::Confidence => {
                ui.weak("Green indicates agreement. Red flags motion, clipping, dark areas or inconsistent exposures.");
            }
            View::Minimum | View::Maximum => {
                ui.weak("Best analyzer angle at each pixel. Some reflections remain visible.");
            }
            View::Total => {
                ui.weak("Average of the two orthogonal sums · unfiltered brightness can exceed display white.");
            }
        }
    }
    fn viewer(&mut self, ui: &mut Ui, save: &mut ToolExport) {
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        if self.result.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.32);
                ui.heading("Polarization capture");
                ui.label("Open four photos or try the car window sample.");
                if ui
                    .add_enabled(self.job.is_none(), egui::Button::new("Load sample"))
                    .clicked()
                {
                    self.start(ui.ctx(), Request::Demo);
                }
            });
            return;
        }
        self.view_controls(ui);
        let Some(r) = &self.result else { return };
        if self
            .display
            .as_ref()
            .is_none_or(|(v, a, _, _)| *v != self.view || *a != self.angle)
        {
            let image = Arc::new(r.map.image(self.view, self.angle));
            self.display = Some((
                self.view,
                self.angle,
                input::texture(ui.ctx(), &image),
                image,
            ));
        }
        let Some((_, _, tex, pixels)) = &self.display else {
            return;
        };
        let tex_id = tex.id();
        let size = tex.size_vec2();
        let export_pixels = pixels.clone();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Fit")
                .on_hover_text("Scroll to zoom · Drag to pan · Double-click to fit")
                .clicked()
            {
                self.viewport.fit();
            }
            if ui
                .button("1:1")
                .on_hover_text("Actual pixel size")
                .clicked()
            {
                self.viewport.zoom = (1. / self.last_fit_scale.max(1e-3)).clamp(1., 64.);
            }
            let zoom_pct = (self.last_fit_scale * self.viewport.zoom * 100.).round();
            ui.weak(format!("{zoom_pct:.0}%"));
            ui.separator();
            save.png_export(ui, "cpl-capture.png", move |_| Ok((*export_pixels).clone()));
        });
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            Sense::click_and_drag(),
        );
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 5., view::plot_bg(ui));
        if size.x > 0. && size.y > 0. {
            self.last_fit_scale = (rect.size() / size).min_elem();
        }
        let (area, _) = self.viewport.navigate(ui, rect, &response, size, false);
        p.image(
            tex_id,
            area,
            egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        if let Some(at) = response
            .hover_pos()
            .filter(|pt| rect.intersect(area).contains(*pt))
        {
            let xy = (at - area.min) / area.size() * size;
            let [w, h] = r.map.size;
            let p =
                r.map.pixels[((xy.y as u32).min(h - 1) * w + (xy.x as u32).min(w - 1)) as usize];
            let (degree, axis) = p.strength_angle();
            response.on_hover_text(format!(
                "Linear {:.1}%   ·   Axis {:.1}°   ·   Confidence {:.0}%",
                100. * degree,
                axis,
                p.confidence * 100.
            ));
        }
    }
}
impl Bench {
    fn apply_capture(&mut self, add_analyzer: bool) {
        self.capture.active = true;
        self.capture.editing = false;
        if !self
            .project
            .scene
            .iter()
            .any(|p| p.kind == Kind::Source && p.emission == Emission::Photo)
        {
            self.set_source(Emission::Photo);
        }
        if add_analyzer && self.project.scene.len() < MAX_PARTS {
            let mut analyzer = Part::new(Kind::Polarizer, 0.);
            analyzer.light.axis = self.capture.angle as f64;
            analyzer.half = 55.;
            self.insert(analyzer, false);
        }
    }
    pub(super) fn capture_editor(
        &mut self,
        ui: &mut Ui,
        h: f32,
        hovering: bool,
        save: &mut ToolExport,
    ) {
        if !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.capture.editing = false;
            return;
        }
        let top = ui.cursor().top();
        ui.horizontal_wrapped(|ui| {
            if ui.button("Back to bench").on_hover_text("Esc").clicked() {
                self.capture.editing = false;
            }
            let slots = MAX_PARTS.saturating_sub(self.project.scene.len());
            let need_source =
                usize::from(!self.project.scene.iter().any(|p| p.kind == Kind::Source));
            let ready =
                self.capture.result.is_some() && self.capture.job.is_none() && slots >= need_source;
            if ui
                .add_enabled(ready, egui::Button::new("Use as source"))
                .on_hover_text("Use measured light before the virtual CPL")
                .clicked()
            {
                self.apply_capture(false);
            }
            if ui
                .add_enabled(
                    ready && slots > need_source,
                    egui::Button::new(format!(
                        "Use and add polarizer at {:.0}°",
                        self.capture.angle
                    )),
                )
                .clicked()
            {
                self.apply_capture(true);
            }
            if self.capture.job.is_some() {
                ui.spinner();
                ui.weak("Loading capture…");
            }
            if ui.button("Clear set").clicked() {
                self.capture = Capture {
                    editing: true,
                    ..Default::default()
                };
            }
        });
        let height = (h - ui.cursor().top() + top).max(250.);
        let area = ui.available_rect_before_wrap();
        crate::tools::layout::panes(ui, height, 326., |left, right| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(left, |ui| {
                    ui.add_enabled_ui(self.capture.job.is_none(), |ui| self.capture.controls(ui));
                });
            self.capture.viewer(right, save);
        });
        if hovering {
            crate::tools::file_input::drop_overlay(
                ui,
                area,
                &format!("Drop {} photo", ANGLES[self.capture.target]),
            );
        }
    }
}

#[cfg(test)]
mod tests;
