//! A capture is a session photo source. Layouts never contain private paths.
mod align;
mod bracket;
mod controls;
mod display;
mod input;
pub(super) mod original;
use original::{Active, Original};
mod inspect;
mod raster;
mod session;
pub(super) mod solve;
mod trial;

use super::{Bench, Emission, Kind, MAX_PARTS, Part, preview, view};
use crate::BackgroundJobs;
use crate::tools::{art::ToolExport, image_view::Viewport, science::accent};
pub(super) use display::Preview as AnalyzerPreview;
use egui::{Context, Sense, Ui, pos2, vec2};
use input::{ANGLES, Batch, Request, Shots};
pub(super) use input::{ResultImage, Shot, decode as decode_exposure, texture};
use little_clip_core::jobs::task::Task;
pub(super) use raster::{Native, check_dimensions};
use solve::{Options, View};
use std::{path::PathBuf, time::Duration};

#[derive(Default, Clone, Copy, PartialEq)]
enum Tab {
    #[default]
    Exposures,
    Processing,
    Virtual,
}

pub(super) struct Capture {
    pub editing: bool,
    pub bracket: bracket::Bracket,
    pub active: Option<Active>,
    original: super::data::Import<Original>,
    dirty: bool,
    auto_fit: bool,
    settings_only: bool,
    tab: Tab,
    trial: trial::Settings,
    target: usize,
    shots: Shots,
    options: Options,
    result: Option<ResultImage>,
    job: Option<Task<Result<Option<Batch>, String>>>,
    progress: std::sync::Arc<super::plate::Progress>,
    error: Option<String>,
    path: String,
    view: View,
    angle: f32,
    viewport: Viewport,
    last_fit_scale: f32,
    display: display::Preview,
    sample: Option<[f32; 2]>,
    channel: Option<usize>,
}
impl Default for Capture {
    fn default() -> Self {
        Self {
            editing: false,
            bracket: Default::default(),
            active: None,
            original: Default::default(),
            dirty: false,
            auto_fit: false,
            settings_only: false,
            tab: Tab::default(),
            trial: Default::default(),
            target: 0,
            shots: vec![None; 4],
            options: Default::default(),
            result: None,
            job: None,
            progress: Default::default(),
            error: None,
            path: String::new(),
            view: Default::default(),
            angle: 0.,
            viewport: Viewport::default(),
            last_fit_scale: 1.,
            display: Default::default(),
            sample: None,
            channel: None,
        }
    }
}
impl Capture {
    pub(super) fn is_editing(&self) -> bool {
        self.editing || self.bracket.open
    }

    fn start(&mut self, ctx: &Context, request: Request) {
        self.auto_fit = false;
        let new_set = self.shots.iter().flatten().any(|s| s.is_example())
            && matches!(request, Request::File(..));
        let (shots, options) = if new_set {
            (
                vec![None; self.options.count],
                Options {
                    linear: false,
                    align: true,
                    ..self.options
                },
            )
        } else {
            (self.shots.clone(), self.options)
        };
        let ctx = ctx.clone();
        self.error = None;
        self.progress = Default::default();
        let progress = self.progress.clone();
        progress.begin("Opening exposures", 0);
        self.job = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                let result = input::run(&ctx, shots, options, request, cancel, &progress);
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
                self.dirty = false;
                self.shots = batch.shots;
                self.target = self
                    .shots
                    .iter()
                    .take(self.options.count)
                    .position(Option::is_none)
                    .unwrap_or(0);
                self.result = batch.result;
                self.error = batch.error;
                self.display = Default::default();
                self.sample = None;
                if !self
                    .view
                    .available(self.result.as_ref().map(|r| r.preview.as_ref()))
                {
                    self.view = View::Analyzer;
                }
            }
        }
    }
    pub fn drop_file(&mut self, ctx: &Context, path: PathBuf) {
        if self.job.is_none() {
            use super::data::media::Media;
            let request = match path
                .extension()
                .and_then(|s| s.to_str())
                .and_then(Media::for_extension)
            {
                Some(Media::Stokes) => Request::Map(Some(path)),
                Some(Media::Capture) => Request::Session(Some(path)),
                _ => Request::File(self.target, Some(path)),
            };
            self.start(ctx, request);
        }
    }
    pub fn acquire(&mut self, full: bool) {
        self.editing = true;
        if self.options.full_stokes != full {
            self.options.full_stokes = full;
            self.options.count = if full { 6 } else { 4 };
            self.auto_fit = true;
            self.dirty = self
                .result
                .as_ref()
                .is_some_and(|r| r.map.registration.is_some());
        }
    }

    pub fn single(&mut self) {
        self.active = None;
        self.original = Default::default();
    }
    pub fn source(&self) -> Option<preview::Source<'_>> {
        let r = match self.active.as_ref()? {
            Active::Original(photo) => return Some(photo.source()),
            Active::Map(plane) => plane,
        };
        Some(preview::Source {
            original: &r.texture,
            angular: r.angular.as_ref(),
            full: &r.total,
            small: &r.small,
            small_map: Some(&r.preview),
            exposure: None,
            map: Some(&r.map),
        })
    }
    pub fn photo<'a>(
        &'a self,
        photo: &'a super::super::photo::Photo,
    ) -> Option<preview::Source<'a>> {
        self.source().or_else(|| {
            photo.input.art.as_ref().map(|art| preview::Source {
                original: &art.original,
                small: &art.small,
                full: &art.full,
                map: None,
                small_map: None,
                exposure: None,
                angular: None,
            })
        })
    }
    pub fn toolbar(&mut self, ui: &mut Ui) {
        if ui
            .button(if self.result.is_some() {
                "Edit CPL capture…"
            } else {
                "CPL capture…"
            })
            .on_hover_text("Fit three or more analyzer exposures or load an RGB Stokes field")
            .clicked()
        {
            self.editing = true;
        }
        self.opening(ui);
        let title = if matches!(self.active, Some(Active::Original(_))) {
            "Shared photo"
        } else {
            "Single photo"
        };
        if self.active.is_some()
            && ui
                .button(title)
                .on_hover_text("Detach active polarization capture and return to a single photo")
                .clicked()
        {
            self.single();
        }
    }
    // The diagram traces a whole row. Combine its Stokes components before
    // deriving the axis, so opposite polarizations cancel in the diagram too.
    pub fn diagram_source(&self, mut source: Part, row: f64, channel: Option<usize>) -> Part {
        let Some(Active::Map(result)) = self
            .active
            .as_ref()
            .filter(|_| source.emission == Emission::Photo)
        else {
            return source;
        };
        let [w, h] = result.preview.size;
        let y = (((row + 1.) * 0.5 * f64::from(h)) as u32).min(h - 1);
        let samples = &result.preview.pixels[(y * w) as usize..][..w as usize];
        let mut sum = solve::Pixel::default();
        for pixel in samples {
            for k in 0..3 {
                let c = channel.unwrap_or(k);
                sum.i[k] += pixel.i[c];
                sum.q[k] += pixel.q[c];
                sum.u[k] += pixel.u[c];
                sum.v[k] += pixel.v[c];
            }
        }
        let (_, axis) = sum.strength_angle();
        source.light.degree = sum.degree().into();
        source.light.axis = axis.into();
        source.light.gradient = 0.;
        let [_, q, u, v] = sum.state(None);
        source.light.ellipticity = 0.5 * v.atan2(q.hypot(u)).to_degrees();
        source
    }
    /// Row-averaged linear RGB along the photo source height for continuous Glow emission.
    pub fn photo_row_profile(&self) -> Option<Vec<[f32; 3]>> {
        let Some(Active::Map(result)) = &self.active else {
            return None;
        };
        let [w, h] = result.preview.size;
        if w == 0 || h == 0 {
            return None;
        }
        let inv_w = 1.0 / w as f32;
        Some(
            (0..h as usize)
                .map(|y| {
                    let row = &result.preview.pixels[y * w as usize..][..w as usize];
                    let mut acc = [0.0_f32; 3];
                    for p in row {
                        for (sum, intensity) in acc.iter_mut().zip(p.i) {
                            *sum += intensity.max(0.0);
                        }
                    }
                    acc.map(|v| v * inv_w)
                })
                .collect(),
        )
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
                    let size = preview.resolution_vec2();
                    let scale = (r.shrink(1.).size() / size).min_elem();
                    egui::Image::new(preview)
                        .paint_at(ui, egui::Rect::from_center_size(r.center(), size * scale));
                }
                if resp.clicked() {
                    self.target = i;
                }
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("{}°", self.options.analyzer[i].angle));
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
                            self.display = Default::default();
                            self.target = i;
                        }
                        let next = (i + 1) % self.options.count;
                        if ui
                            .small_button("Swap")
                            .on_hover_text(format!("Swap with frame {}", next + 1))
                            .clicked()
                        {
                            self.shots.swap(i, next);
                            self.result = None;
                            self.display = Default::default();
                            if self.ready() {
                                self.start(ui.ctx(), Request::Process);
                            }
                        }
                    });
                    let name = self.shots[i]
                        .as_ref()
                        .map_or("Select for drop", |s| s.name.as_str());
                    ui.add(egui::Label::new(name).truncate())
                        .on_hover_text(name);
                    if let Some(shot) = &shot {
                        ui.weak(format!(
                            "{} × {} · {}",
                            shot.size[0],
                            shot.size[1],
                            shot.native.encoding()
                        ));
                    }
                });
            });
        });
    }
    fn view_controls(&mut self, ui: &mut Ui) {
        const PRIMARY: [(View, &str); 5] = [
            (View::Analyzer, "Virtual CPL"),
            (View::Total, "Total light"),
            (View::Degree, "DoP"),
            (View::Angle, "Angle"),
            (View::Circular, "Circular"),
        ];
        const MORE: [(View, &str); 12] = [
            (View::Incident, "Input CPL"),
            (View::StateError, "State error"),
            (View::Strength, "Strength"),
            (View::Minimum, "Minimum"),
            (View::Maximum, "Maximum"),
            (View::Confidence, "Confidence"),
            (View::ChannelConfidence, "RGB confidence"),
            (View::Consistency, "Consistency"),
            (View::Recovery, "Recovered RGB"),
            (View::Residual, "RMS residual"),
            (View::Problems, "Warnings"),
            (View::Motion, "Apparent motion"),
        ];
        ui.horizontal_wrapped(|ui| {
            let preview = self.result.as_ref().map(|r| r.preview.as_ref());
            for (mode, label) in PRIMARY {
                if mode.available(preview) {
                    ui.selectable_value(&mut self.view, mode, label);
                }
            }
            let secondary = MORE.iter().filter(|(m, _)| m.available(preview)).count();
            if secondary > 0 {
                let active_more = MORE.iter().find(|(m, _)| *m == self.view).map(|(_, l)| *l);
                let title = active_more.map_or_else(
                    || "More views".to_owned(),
                    |label| format!("More · {label}"),
                );
                ui.menu_button(title, |ui| {
                    for (mode, label) in MORE {
                        if mode.available(preview)
                            && ui.selectable_label(self.view == mode, label).clicked()
                        {
                            self.view = mode;
                            ui.close();
                        }
                    }
                });
            }
        });
        match self.view {
            View::StateError => {
                ui.weak("RGB length of the I/Q/U/V error after projection and suppression, amplified 10×. Includes any V lost in a linear fit.");
            }
            View::Analyzer | View::Incident => {
                if self.view == View::Incident {
                    ui.weak("Known input at the same analyzer angle. Compare with Virtual CPL to see the reconstruction.");
                }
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
            View::Degree => {
                ui.weak("Degree of polarization including circular. White means fully polarized.");
            }
            View::Circular => {
                ui.weak("Signed V/I · red positive, blue negative. Assumed-zero V is black.");
            }
            View::ChannelConfidence => {
                ui.weak("RGB channel confidence. Includes the noise model, conditioning, saturation and fit.");
            }
            View::Consistency => {
                ui.weak("RGB agreement with redundant readings. A channel at 50% gray may lack a spare reading. Click to check.");
            }
            View::Recovery => {
                ui.weak("Each lit color marks a successful refit without clipped readings. White means all three. Warnings still shows the original clips.");
            }
            View::Residual => {
                ui.weak("RGB RMS residual of retained readings before protection. Brightness amplified 12×.");
            }
            View::Problems => {
                ui.weak("Red clipped · blue underexposed · green inconsistent or nonphysical. Motion is one possible cause.");
            }
            View::Motion => {
                ui.weak("Pink possible shift · amber unexplained change · blue insufficient detail · gray quiet. Estimated from registered previews. Click to inspect.");
            }
            View::Confidence => {
                ui.weak("Green indicates higher confidence. Red flags low signal, clipping, poorly conditioned fits or inconsistent exposures.");
            }
            View::Minimum | View::Maximum => {
                ui.weak("Best analyzer angle at each pixel. Some reflections remain visible.");
            }
            View::Total => {
                ui.weak("Calibrated total intensity. Display white clips values above one, the saved map retains them.");
            }
        }
    }
    fn processing_status(&mut self, ui: &mut Ui) {
        if self.job.is_some() {
            ui.spinner();
            let (stage, done, count) = self.progress.read();
            if count > 0 {
                ui.add(
                    egui::ProgressBar::new(done as f32 / count as f32)
                        .desired_width(172.)
                        .text(format!(
                            "{stage} · {:.0}%",
                            100. * done as f64 / count as f64
                        )),
                );
            } else {
                ui.weak(format!("{stage}…"));
            }
            if ui.small_button("Cancel").clicked() {
                self.job = None;
            }
        }
    }
    #[cfg(all(test, feature = "optics-screenshots"))]
    pub(super) fn preview_ready(&self) -> bool {
        self.result.is_some() && self.job.is_none() && self.display.status().is_none()
    }

    pub(super) fn detector(image: ResultImage) -> Self {
        Self {
            result: Some(image),
            view: View::Total,
            ..Self::default()
        }
    }
    pub(super) fn selection(&self, flipped: bool) -> Option<super::detector::Query> {
        let [u, v] = self.sample?;
        let [w, h] = self.result.as_ref()?.map.size;
        let x = ((u * w as f32) as u32).min(w - 1);
        let row = ((v * h as f32) as u32).min(h - 1);
        Some(super::detector::Query {
            x,
            y: if flipped { h - 1 - row } else { row },
            channel: self.channel.unwrap_or(1),
        })
    }
    pub(super) fn viewer(&mut self, ui: &mut Ui, save: &mut ToolExport, pixel_aspect: f32) {
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
        }
        if self.result.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.32);
                ui.heading("Polarization capture");
                ui.label(
                    "Open analyzer exposures, load a Stokes map or try the car window sample.",
                );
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
        self.pixel_summary(ui);
        let Some(r) = self.result.clone() else {
            return;
        };
        let (tex_id, _) = self.display.show(ui, &r, self.view, self.angle);
        let size = vec2(r.map.size[0] as f32, r.map.size[1] as f32);
        let display = vec2(size.x, size.y * pixel_aspect);
        let map = r.map.clone();
        let angle = self.angle;
        let view = self.view;
        ui.horizontal_wrapped(|ui| {
            preview::zoom_controls(ui, "Fit", &mut self.viewport, self.last_fit_scale);
            ui.separator();
            let png = map.clone();
            save.png_export(ui, "cpl-capture.png", move |_| Ok(png.image(view, angle)));
            map.exchange(ui, save, "polarization.lscstokes");
            save.export_status(ui, &["polarization.lscstokes"]);
        });
        let paint_canvas = |capture: &mut Self, ui: &mut Ui, canvas_size: egui::Vec2| {
            let (rect, response) = ui.allocate_exact_size(canvas_size, Sense::click_and_drag());
            let p = ui.painter_at(rect);
            p.rect_filled(rect, 5., view::plot_bg(ui));
            if size.x > 0. && size.y > 0. {
                capture.last_fit_scale = (rect.size() / display).min_elem();
            }
            let (area, _) = capture
                .viewport
                .navigate(ui, rect, &response, display, false);
            p.image(
                tex_id,
                area,
                egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                egui::Color32::WHITE,
            );
            capture.display.detail(&p, &r, (view, angle), area);
            if let Some(msg) = capture.display.status() {
                let badge = egui::Rect::from_min_size(rect.min + vec2(6., 6.), vec2(147., 24.));
                p.rect_filled(badge, 4., egui::Color32::from_black_alpha(180));
                p.text(
                    badge.center(),
                    egui::Align2::CENTER_CENTER,
                    msg,
                    egui::FontId::proportional(13.),
                    egui::Color32::WHITE,
                );
            }
            if let Some([x, y]) = capture.sample {
                let pos = area.min + area.size() * vec2(x, y);
                p.circle_stroke(pos, 6., (1.5, accent(ui)));
            }
            if let Some(at) = response
                .hover_pos()
                .filter(|pt| rect.intersect(area).contains(*pt))
            {
                let xy = (at - area.min) / area.size() * size;
                let [w, h] = r.map.size;
                let px = r.map.pixels
                    [((xy.y as u32).min(h - 1) * w + (xy.x as u32).min(w - 1)) as usize];
                let (degree, axis) = px.strength_angle();
                if response.clicked() {
                    capture.sample =
                        Some([(xy.x / size.x).clamp(0., 1.), (xy.y / size.y).clamp(0., 1.)]);
                }
                let mut text = format!("Linear {:.1}%   ·   Axis {:.1}°", 100. * degree, axis);
                if !r.map.quality.is_empty() {
                    text.push_str(&format!("   ·   Confidence {:.0}%", px.confidence * 100.));
                }
                response.on_hover_text(text);
            }
        };
        if self.sample.is_some() {
            let avail = ui.available_size().max(vec2(1., 1.));
            if avail.x >= 600. {
                let inspector_w = (avail.x * 0.36).clamp(290., 352.);
                let gap = 8.;
                let canvas_w = (avail.x - inspector_w - gap).max(160.);
                let (outer, _) = ui.allocate_exact_size(avail, Sense::hover());
                let canvas_rect = egui::Rect::from_min_size(outer.min, vec2(canvas_w, avail.y));
                let panel_rect = egui::Rect::from_min_size(
                    pos2(canvas_rect.max.x + gap, outer.min.y),
                    vec2(inspector_w, avail.y),
                );
                let mut canvas_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(canvas_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                paint_canvas(self, &mut canvas_ui, canvas_rect.size());
                let mut panel_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(panel_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                egui::Frame::group(panel_ui.style())
                    .inner_margin(vec2(8., 6.))
                    .show(&mut panel_ui, |ui| {
                        ui.set_width((inspector_w - 18.).max(180.));
                        egui::ScrollArea::vertical()
                            .id_salt("capture-sample-panel")
                            .max_height((avail.y - 16.).max(80.))
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.pixel_detail(ui));
                    });
            } else {
                let canvas_h = (avail.y * 0.52).max(160.);
                paint_canvas(self, ui, vec2(avail.x, canvas_h));
                ui.add_space(6.);
                egui::Frame::group(ui.style())
                    .inner_margin(vec2(8., 6.))
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("capture-sample-panel")
                            .max_height((avail.y - canvas_h - 24.).max(120.))
                            .show(ui, |ui| self.pixel_detail(ui));
                    });
            }
        } else {
            paint_canvas(self, ui, ui.available_size().max(vec2(1., 1.)));
        }
    }
}
impl Bench {
    pub(super) fn adopt_source(&mut self, result: ResultImage) {
        let height = result
            .map
            .pitch_mm
            .map(|pitch| pitch * f64::from(result.map.size[1]));
        self.capture.original = Default::default();
        self.capture.active = Some(Active::Map(result));
        if !self
            .project
            .scene
            .iter()
            .any(|p| p.kind == Kind::Source && p.emission == Emission::Photo)
        {
            self.set_source(Emission::Photo);
        }
        if let Some(h) = height.filter(|v| (0.001..=1000.).contains(v))
            && let Some(p) = self
                .project
                .scene
                .iter_mut()
                .find(|p| p.kind == Kind::Source && p.emission == Emission::Photo)
        {
            p.half = 0.5 * h;
        }
    }

    fn apply_capture(&mut self, add_analyzer: bool) {
        let Some(result) = self.capture.result.clone() else {
            return;
        };
        self.adopt_source(result);
        self.capture.editing = false;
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
        if self.capture.bracket.open {
            self.wave.suspend();
            let area = ui.available_rect_before_wrap();
            if let Some(original) = self.capture.bracket.show(ui, h, save) {
                self.apply_bracket(original);
            }
            if hovering {
                crate::tools::file_input::drop_overlay(ui, area, "Drop a RAW exposure");
            }
            return;
        }
        let top = ui.cursor().top();
        if super::controls::studio_header(ui, "CPL polarization capture", None, |ui| {
            let slots = MAX_PARTS.saturating_sub(self.project.scene.len());
            let need_source =
                usize::from(!self.project.scene.iter().any(|p| p.kind == Kind::Source));
            let ready = self.capture.result.is_some()
                && !self.capture.dirty
                && self.capture.job.is_none()
                && slots >= need_source;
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
            if ui
                .add_enabled(ready, egui::Button::new("Use in 4f"))
                .on_hover_text(
                    "Use independent Stokes emitters and ideal 4f lenses. The mask stays in place.",
                )
                .clicked()
                && let Some(result) = self.capture.result.clone()
            {
                self.map_to_relay(result);
            }
            self.capture.processing_status(ui);
            if ui.button("Clear set").clicked() {
                self.capture = Capture {
                    active: self.capture.active.take(),
                    editing: true,
                    ..Default::default()
                };
            }
        }) {
            self.capture.editing = false;
        }
        let height = (h - ui.cursor().top() + top).max(250.);
        let area = ui.available_rect_before_wrap();
        crate::tools::layout::panes(ui, height, 326., |left, right| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(left, |ui| {
                    ui.add_enabled_ui(self.capture.job.is_none(), |ui| {
                        self.capture.sessions(ui, save);
                        self.capture.controls(ui);
                    });
                });
            self.capture.viewer(right, save, 1.);
        });
        if hovering {
            crate::tools::file_input::drop_overlay(
                ui,
                area,
                &format!(
                    "Drop analyzer frame {}, a Stokes map or a capture file",
                    self.capture.target + 1
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests;
