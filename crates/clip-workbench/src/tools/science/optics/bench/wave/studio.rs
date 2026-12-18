//! A display snapshot is a deliberate RGB export. The shared image editor
//! never replaces the wave or polarimetry arrays. Keep the original sampling
//! with the editor session and ask which meaning to give the edited pixels.
use super::*;
use crate::{AppConfig, AppPalette, BackgroundJobs, tools::art::ImageArtwork};
use clip_optics::mask::plate::Plate;
use clip_studios::image_preview::{DecodedImageData, ImagePreviewState};
use little_clip_core::jobs::task::Task;
use std::time::Duration;

#[derive(Clone, Copy)]
pub(super) struct Sampling {
    pub pitch_mm: Option<f64>,
    pub nm: f64,
    pub title: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum Scale {
    Pitch,
    Span,
    Bench,
}

#[derive(Clone, Copy, PartialEq)]
enum Target {
    Emitter,
    Slide,
    Amplitude,
    Phase,
}

struct Open {
    state: Box<ImagePreviewState>,
    sampling: Sampling,
    original_side: u32,
    scale: Scale,
}

impl Open {
    fn new(data: DecodedImageData, info: Sampling, config: &AppConfig) -> Self {
        let mut state = Box::new(ImagePreviewState::from_decoded(
            data,
            None,
            info.title.into(),
            config,
        ));
        state.mark_collection_exported(state.input_stamp());
        let (w, h) = state.original_rgba.dimensions();
        let scale = if info.pitch_mm.is_some() {
            Scale::Pitch
        } else {
            Scale::Bench
        };
        Self {
            state,
            original_side: w.max(h),
            sampling: info,
            scale,
        }
    }

    fn extent(&self, size: [u32; 2]) -> Option<f64> {
        let n = match self.scale {
            Scale::Pitch => size[0].max(size[1]),
            Scale::Span => self.original_side,
            Scale::Bench => return None,
        };
        self.sampling.pitch_mm.map(|dx| dx * f64::from(n))
    }

    fn transfer_controls(&mut self, ui: &mut Ui) -> Option<Target> {
        let mut target = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Use displayed edits as");
            for (label, v) in [
                ("Emitter", Target::Emitter),
                ("Illuminated slide", Target::Slide),
                ("Amplitude mask", Target::Amplitude),
                ("Phase mask", Target::Phase),
            ] {
                if ui.button(label).clicked() {
                    target = Some(v);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Some(pitch) = self.sampling.pitch_mm {
                ui.weak(format!(
                    "{:.3} µm/px · {:.1} nm",
                    pitch * 1e3,
                    self.sampling.nm
                ));
                ui.selectable_value(&mut self.scale, Scale::Pitch, "Keep pitch");
                ui.selectable_value(&mut self.scale, Scale::Span, "Keep span");
                ui.selectable_value(&mut self.scale, Scale::Bench, "Use bench scale");
            } else {
                ui.weak("Frequency coordinates · choose the new physical size on the bench.");
            }
        });
        ui.weak("Display RGB only. Emitter uses the ideal relay. The slide uses the selected illumination. Masks use linear luminance.");
        target
    }
}

enum Delivered {
    Loaded(Box<DecodedImageData>, Sampling),
    Edited(ImageArtwork, Target),
}

#[derive(Default)]
pub(super) struct Session {
    live: bool,
    open: Option<Open>,
    replace: Option<(Arc<RgbaImage>, Sampling)>,
    pending: Option<Task<Result<Delivered, String>>>,
    error: Option<String>,
}

impl Session {
    pub fn button(&mut self, ui: &mut Ui, label: &str, image: &Arc<RgbaImage>, sampling: Sampling) {
        let within_limit = u64::from(image.width()) * u64::from(image.height()) <= 16_777_216;
        if ui
            .add_enabled(within_limit && !self.writing(), egui::Button::new(label))
            .on_disabled_hover_text(
                "Wait for pending writes or choose an image up to 16 megapixels.",
            )
            .on_hover_text("Edit a display copy, then send it to the input or Fourier plane.")
            .clicked()
        {
            self.live = true;
            let pixels = image.clone();
            if self
                .open
                .as_ref()
                .is_some_and(|o| o.state.has_unsaved_changes())
            {
                self.replace = Some((pixels, sampling));
            } else {
                self.load(pixels, sampling);
            }
            ui.ctx().request_repaint();
        }
    }
    fn load(&mut self, image: Arc<RgbaImage>, sampling: Sampling) {
        self.error = None;
        self.pending = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
            Ok(Delivered::Loaded(
                Box::new(DecodedImageData::from_rendered(image)?),
                sampling,
            ))
        }));
    }

    pub fn resume(&mut self, ui: &mut Ui) {
        if self.open.is_some() && ui.button("Resume image studio").clicked() {
            self.live = true;
            ui.ctx().request_repaint();
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if let Some(open) = &mut self.open {
            if self.live {
                open.state.tick(ctx);
            } else if open.state.poll_cached_jobs() {
                ctx.request_repaint_after(Duration::from_millis(30));
            }
        }
    }
    fn writing(&self) -> bool {
        self.open
            .as_ref()
            .is_some_and(|o| o.state.file_write_pending())
    }

    fn take(&mut self, ui: &mut Ui, config: &AppConfig) -> Option<(ImageArtwork, Target)> {
        let Some(done) = self.pending.as_ref()?.poll() else {
            ui.ctx().request_repaint_after(Duration::from_millis(24));
            return None;
        };
        self.pending = None;
        match done.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(Delivered::Loaded(data, sampling)) => {
                self.open = Some(Open::new(*data, sampling, config))
            }
            Ok(Delivered::Edited(pixels, target)) => return Some((pixels, target)),
            Err(e) => self.error = Some(e),
        }
        None
    }

    fn close(&mut self) {
        if self.writing() {
            return;
        }
        self.live = false;
        self.pending = None;
        self.replace = None;
        self.error = None;
        if let Some(o) = &mut self.open {
            o.state.suspend_pending_work();
        }
    }

    fn render(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if ui
            .add_enabled(
                !self.writing(),
                egui::Button::new("‹ Back to optical bench"),
            )
            .clicked()
        {
            self.close();
            return;
        }
        if let Some((image, info)) = self.replace.take() {
            ui.label("The previous studio session has edits that haven’t been used or saved.");
            if ui.button("Replace with this view").clicked() {
                self.load(image, info);
            } else if !ui.button("Keep editing previous view").clicked() {
                self.replace = Some((image, info));
            }
            return;
        }
        if self.pending.is_some() {
            ui.spinner();
            ui.label("Preparing pixels…");
            return;
        }
        if let Some(msg) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, msg);
        }
        let can_transfer = !self.writing();
        let Some(open) = &mut self.open else {
            return;
        };
        let ctx = ui.ctx().clone();
        if let Some(target) = ui
            .add_enabled_ui(can_transfer, |ui| open.transfer_controls(ui))
            .inner
        {
            let request = open.state.display_image_snapshot_request();
            self.error = None;
            self.pending = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                let pixels = request.compose();
                let [w, h] = pixels.dimensions().into();
                if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_777_216 {
                    return Err("Use a nonempty crop up to 16 megapixels.".into());
                }
                Ok(Delivered::Edited(ImageArtwork::new(&ctx, pixels), target))
            }));
            ui.ctx().request_repaint();
            return;
        }
        ui.separator();
        let mut close = false;
        open.state.render_ui(ui, &ctx, palette, &mut close);
        if close {
            self.close();
        }
    }
}

impl Lab {
    fn receive(
        &mut self,
        s: &mut Settings,
        input: &mut ImageInput,
        image: ImageArtwork,
        target: Target,
    ) -> Result<(), String> {
        let o = self
            .studio
            .open
            .as_mut()
            .ok_or("The studio session expired.")?;
        let extent = o.extent(image.full.dimensions().into());
        match target {
            Target::Emitter | Target::Slide => {
                if let Some(width) = extent {
                    if !(0.001..=1000.).contains(&width) {
                        return Err(
                            "The image span exceeds the object range. Choose Use bench scale."
                                .into(),
                        );
                    }
                    s.width_mm = width;
                }
                if target == Target::Emitter {
                    s.input = Input::Emitter;
                    s.relay.model = Model::Ideal;
                } else {
                    s.input = Input::Slide;
                }
                s.precision = precision::Encoding::Shared;
                s.patch = None;
                s.rgb = true;
                input.install(image);
                self.panel = Pane::Light;
            }
            Target::Amplitude | Target::Phase => {
                let mut plate = s.image_plate.unwrap_or_else(|| Plate {
                    span_mm: s.mask.radius_mm.max(1e-7),
                    ..Default::default()
                });
                if let Some(width) = extent {
                    plate.span_mm = width;
                }
                if !plate.valid() {
                    return Err(
                        "The image span exceeds the mask range. Choose Use bench scale.".into(),
                    );
                }
                s.image_mask = if target == Target::Amplitude {
                    ImageMask::Amplitude
                } else {
                    ImageMask::Phase
                };
                s.image_plate = Some(plate);
                self.plate_history.install(s, &mut self.mask_input, image);
                self.editor.tool = editor::Tool::Plate;
                self.panel = Pane::Mask;
            }
        }
        s.active = true;
        s.mode = Mode::Relay;
        o.state.mark_collection_exported(o.state.input_stamp());
        self.studio.close();
        self.job.paused = false;
        Ok(())
    }
}

impl Bench {
    pub(in crate::tools::science) fn image_editor_active(&self) -> bool {
        self.wave.studio.live
    }

    pub(in crate::tools::science) fn image_write_pending(&self) -> bool {
        self.wave.studio.writing()
    }

    pub(in crate::tools::science) fn edit_image(
        &mut self,
        ui: &mut Ui,
        config: &AppConfig,
        palette: &AppPalette,
        photo: &mut ImageInput,
    ) -> bool {
        let lab = &mut self.wave;
        if !lab.studio.live {
            return false;
        }
        if let Some((image, target)) = lab.studio.take(ui, config) {
            match lab.receive(&mut self.project.wave, photo, image, target) {
                Ok(()) => {
                    self.author.editing = false;
                    self.capture.editing = false;
                    self.preview.clear();
                    ui.ctx().request_repaint();
                    return true;
                }
                Err(msg) => lab.studio.error = Some(msg),
            }
        }
        lab.studio.render(ui, palette);
        true
    }
}

#[cfg(test)]
mod tests;
