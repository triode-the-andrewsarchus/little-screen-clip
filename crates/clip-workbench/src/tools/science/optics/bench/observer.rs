//! Post-render experiments own a snapshot. Editing or exporting this view
//! never feeds the simulated observer back into the camera.
mod controls;
mod render;
use super::super::{ToolExport, photo::Photo};
use super::{Bench, data};
use clip_optics::observer::{Pupil, Shape, panel::Panel};
use egui::{ColorImage, Sense, Slider, TextureHandle, TextureOptions, Ui, vec2};
use image::RgbaImage;
use little_clip_core::jobs::task::AsyncSlot;
use std::{sync::Arc, time::Duration};

#[derive(Clone, Copy, Default, PartialEq)]
enum Input {
    #[default]
    Lights,
    Photo,
    Detector,
    Previous,
}

#[derive(Clone, Copy, PartialEq)]
struct Settings {
    input: Input,
    pupil: Pupil,
    panel: Option<Panel>,
    exposure: f32,
    pitch: f64,
    fill: f64,
    fourth: f32,
    beam_width: f64,
    repeats: f64,
    zoom: f64,
    average: bool,
    center: [f64; 2],
    field_deg: f64,
    field_stop: bool,
    resolution: usize,
    log: bool,
    broadband: bool,
    normalize: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input: Input::Lights,
            pupil: Pupil {
                shape: Shape::Segments,
                diameter_mm: 6500.,
                obstruction: 0.12,
                ..Default::default()
            },
            panel: None,
            exposure: 0.,
            pitch: 297.,
            fill: 0.88,
            fourth: 0.65,
            beam_width: 0.74,
            repeats: 1.,
            zoom: 32.,
            average: false,
            center: [0.5; 2],
            field_deg: 0.001,
            field_stop: false,
            resolution: 512,
            log: true,
            broadband: false,
            normalize: true,
        }
    }
}

// Sample flipped plates in place, including full-resolution detector frames.
#[derive(Clone)]
struct Snapshot {
    pixels: Arc<RgbaImage>,
    flip: bool,
}

impl Snapshot {
    fn pixel(&self, x: u32, y: u32) -> image::Rgba<u8> {
        let row = if self.flip {
            self.pixels.height() - 1 - y
        } else {
            y
        };
        self.pixels[(x, row)]
    }
}

struct Picture {
    texture: TextureHandle,
    pixels: Arc<RgbaImage>,
}

impl Picture {
    fn new(ctx: &egui::Context, pixels: RgbaImage) -> Self {
        let (w, h) = pixels.dimensions();
        let texture = ctx.load_texture(
            "Optical observer",
            ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
            TextureOptions::LINEAR,
        );
        Self {
            texture,
            pixels: Arc::new(pixels),
        }
    }

    fn show(&self, ui: &mut Ui, size: egui::Vec2) -> egui::Response {
        let natural = self.texture.resolution_vec2();
        let scale = (size.x / natural.x).min(size.y / natural.y).max(0.01);
        ui.add(
            egui::Image::new((self.texture.id(), natural * scale)).sense(Sense::click_and_drag()),
        )
    }
}

struct Output {
    image: Picture,
    pupil: Option<Picture>,
    spot: Option<Picture>,
    report: String,
    warning: String,
    source_size: [u32; 2],
}

#[derive(Default)]
pub(super) struct Viewer {
    pub active: bool,
    settings: Settings,
    detector: Option<Snapshot>,
    photo: Option<Arc<RgbaImage>>,
    previous: Option<Arc<RgbaImage>>,
    before_panel: Option<(Input, f32)>,
    navigator: Option<(Input, Picture)>,
    job: Option<AsyncSlot<Settings, Result<Output, String>>>,
    done: Option<Settings>,
    output: Option<Output>,
    error: Option<String>,
}

impl Bench {
    pub(super) fn open_observer(&mut self, photo: &Photo) {
        let v = &mut self.observer;
        v.active = true;
        v.photo = photo.input.art.as_ref().map(|a| a.full.clone());
        v.detector = if self.project.wave.active {
            self.wave.observer_frame().map(|pixels| Snapshot {
                pixels,
                flip: false,
            })
        } else {
            self.preview
                .observer_frame()
                .map(|(pixels, flip)| Snapshot { pixels, flip })
        };
        v.settings.input = if v.detector.is_some() {
            Input::Detector
        } else if v.photo.is_some() {
            Input::Photo
        } else {
            Input::Lights
        };
        v.settings.reset_exposure();
        v.done = None;
    }
}

impl Viewer {
    fn source(&self) -> Option<Snapshot> {
        let pixels = match self.settings.input {
            Input::Lights => return None,
            Input::Detector => return self.detector.clone(),
            Input::Photo => self.photo.clone()?,
            Input::Previous => self.previous.clone()?,
        };
        Some(Snapshot {
            pixels,
            flip: false,
        })
    }

    fn poll(&mut self, ui: &mut Ui) {
        if let Some((key, result)) = AsyncSlot::take_ready(&mut self.job) {
            self.done = Some(key);
            self.error = None;
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(frame) => self.output = Some(frame),
                Err(e) => self.error = Some(e),
            }
        }
        if self.job.is_none() && self.done != Some(self.settings) {
            let image = self.source();
            self.job = Some(data::preview(
                ui.ctx(),
                self.settings,
                move |ctx, key, cancel| key.render(ctx, image, cancel),
            ));
        }
        if self.job.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(18));
        }
    }

    pub(super) fn current(&self) -> bool {
        self.done == Some(self.settings) && self.error.is_none() && self.job.is_none()
    }

    pub fn show(&mut self, ui: &mut Ui, h: f32, save: &mut ToolExport) {
        let top = ui.cursor().top();
        let back = super::controls::studio_header(ui, "Observer", None, |ui| {
            self.tabs(ui);
            if self.current()
                && let Some(frame) = &self.output
            {
                let pixels = frame.image.pixels.clone();
                save.png_export(ui, "observer.png", move |_| Ok((*pixels).clone()));
            } else {
                ui.add_enabled(false, egui::Button::new("Save PNG…"))
                    .on_disabled_hover_text("Rendering view…");
            }
            save.export_status(ui, &["observer.png"]);
        });
        if back {
            *self = Self {
                settings: self.settings,
                ..Default::default()
            };
            return;
        }
        if !self.active {
            return;
        }
        let height = (h + top - ui.cursor().top()).max(150.);
        crate::tools::layout::panes(ui, height, 300., |left, right| {
            egui::ScrollArea::vertical()
                .id_salt("observer-settings")
                .show(left, |ui| {
                    self.inputs(ui);
                    self.settings.controls(ui);
                });
            self.poll(right);
            egui::ScrollArea::vertical()
                .id_salt("observer-output")
                .show(right, |ui| {
                    if let Some(msg) = &self.error {
                        ui.colored_label(ui.visuals().warn_fg_color, msg);
                        return;
                    }
                    if self.job.is_some() {
                        ui.weak("Rendering · previous view held");
                    }
                    if let Some(out) = &self.output {
                        self.settings.view(ui, out, height);
                    }
                });
        });
    }
}
