//! Explicit native-size renders are isolated from the moving preview. A
//! changed source, relay or exposure invalidates the whole result.
mod render;
mod viewer;
use super::super::data::tiff;
use super::{super::plate::Progress, *};
use crate::BackgroundJobs;
use little_clip_core::jobs::task::Task;
use render::{Plan, Print};
use std::{sync::atomic::Ordering, time::Duration};

#[derive(Clone, Copy, PartialEq)]
struct Options {
    upright: bool,
    padding: f64,
    retain: bool,
    cuda: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            upright: true,
            padding: 1.,
            retain: false,
            cuda: false,
        }
    }
}

impl Settings {
    /// Equal masks with a uniform retardance leave independent
    /// unpolarized points unpolarized, so their intensity PSF suffices.
    pub(super) fn scalar_emitter(&self) -> bool {
        self.input == Input::Emitter
            && self.polarized.pupil.action == clip_optics::relay::polarized::Action::Both
            && !self.polarized.pupil.pattern.varies()
    }
}

impl Options {
    fn edit(&mut self, ui: &mut Ui, settings: &Settings) {
        ui.strong("Original photo size");
        ui.weak("Keep every source pixel. Crop the detector to the photo’s aspect ratio.");
        ui.horizontal_wrapped(|ui| {
            ui.label("FFT padding");
            for n in [1., 1.25, 1.5, 2., 4.] {
                ui.selectable_value(&mut self.padding, n, format!("{n}×"));
            }
        });
        ui.checkbox(&mut self.upright,"Rotate output upright").on_hover_text("Rotate the physical 4f image by 180° after detection. The preview shows optical inversion.");
        if settings.scalar_emitter() {
            ui.checkbox(&mut self.retain, "Keep Stokes map");
        }
        if clip_optics::field::accelerator::COMPILED {
            ui.checkbox(&mut self.cuda, "Try NVIDIA cuFFT for this render")
                .on_hover_text("Double precision on the first visible GPU. Extra memory and transfers can make this slower than CPU. Compare the elapsed times. Previews stay on CPU.");
        }
    }
}

#[derive(Default)]
pub(super) struct Session {
    options: Options,
    request: Option<(job::Key, Options)>,
    pending: Option<Task<Result<Print, String>>>,
    progress: Arc<Progress>,
    result: Option<Print>,
    viewer: viewer::Viewer,
    copy: Option<Task<egui::ColorImage>>,
    error: Option<String>,
}

impl Session {
    pub fn cancel(&self) {
        if let Some(task) = &self.pending {
            // Reserve the slot until the worker has acknowledged cancellation.
            task.token.store(true, Ordering::Relaxed);
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context, p: &Project, assets: &Assets) {
        if self
            .request
            .as_ref()
            .is_some_and(|(key, opts)| *opts != self.options || *key != job::Key::new(p, assets))
        {
            self.cancel();
            self.request = None;
            self.result = None;
            self.error = None;
        }
        if let Some(task) = &self.pending
            && let Some(value) = task.poll()
        {
            if !task.token.load(Ordering::Relaxed) && self.request.is_some() {
                match value.map_err(|e| e.to_string()).and_then(|r| r) {
                    Ok(result) => {
                        self.result = Some(result);
                        self.viewer = Default::default();
                    }
                    Err(e) => self.error = Some(e),
                }
            }
            self.pending = None;
        }
        if let Some(out) = self.copy.as_ref().and_then(Task::poll) {
            self.copy = None;
            match out {
                Ok(image) => ctx.copy_image(image),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if self.pending.is_some() || self.copy.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn start(&mut self, ctx: &egui::Context, p: &Project, assets: &Assets, plan: Plan) {
        if self.pending.is_some() {
            return;
        }
        self.result = None;
        self.error = None;
        self.request = Some((job::Key::new(p, assets), self.options));
        self.progress.begin("Preparing native pixels", 1);
        let progress = self.progress.clone();
        let ctx = ctx.clone();
        let s = p.wave.clone();
        let nm = p.nm;
        let assets = assets.clone();
        self.pending = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                let output = render::render(&ctx, plan, &s, nm, &assets, &progress, cancel);
                ctx.request_repaint();
                output
            },
        ));
    }

    pub fn view(&mut self, ui: &mut Ui, height: f32) -> bool {
        if let Some(print) = &mut self.result {
            self.viewer.show(ui, print, height);
            true
        } else {
            false
        }
    }

    fn actions(
        &mut self,
        ui: &mut Ui,
        save: &mut ToolExport,
        studio: &mut studio::Session,
        sampling: studio::Sampling,
    ) {
        let Some(result) = &self.result else {
            return;
        };
        ui.strong(format!("Finished in {:.2} s", result.millis as f64 / 1000.));
        if let Some(report) = &result.accelerator {
            if let Some(name) = &report.device {
                ui.weak(format!("{} FFTs on {name}", report.transforms));
            }
            if let Some(reason) = &report.fallback {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("{reason} CPU fallback enabled."),
                );
            }
        }
        if let Some(error) = &result.error {
            ui.collapsing("Phase sampling error", |ui| {
                for &(nm, relative) in &result.noise {
                    ui.label(format!("{nm:.1} nm · {:.2}% RMS", relative * 100.));
                }
                ui.weak(
                    "Save the estimated standard error of linear intensity before the analyzer, per color. Independent repeats measure sampling noise.",
                );
                let error = error.clone();
                save.bytes_export(ui, "4f-standard-error.tiff", move |_| tiff(&error));
            });
        }
        for note in &result.warnings {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        }
        let pixels = result.after.pixels.clone();
        studio.button(ui, "Edit rendered photo", &pixels, sampling);
        if ui
            .add_enabled(
                self.copy.is_none(),
                egui::Button::new("Copy rendered photo"),
            )
            .clicked()
        {
            let pixels = pixels.clone();
            self.copy = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                egui::ColorImage::from_rgba_unmultiplied(
                    [pixels.width() as usize, pixels.height() as usize],
                    &pixels,
                )
            }));
        }
        save.png_export(ui, "4f-photo.png", move |_| Ok((*pixels).clone()));
        let rgb = result.rgb.clone();
        save.bytes_export(ui, "4f-linear.tiff", move |_| tiff(&rgb));
        ui.weak(
            "PNG and clipboard use display exposure. TIFF keeps linear 32-bit detector values.",
        );
        if let Some(map) = &result.map {
            let map = map.clone();
            map.exchange(ui, save, "4f-photo.lscstokes");
            ui.weak(
                "I, Q, U, V before the viewing analyzer. Detector pitch and wavelengths included.",
            );
        }
        save.export_status(
            ui,
            &[
                "4f-linear.tiff",
                "4f-photo.lscstokes",
                "4f-standard-error.tiff",
            ],
        );
        if ui.small_button("Release native result").clicked() {
            self.result = None;
            self.request = None;
        }
    }

    pub fn controls(
        &mut self,
        ui: &mut Ui,
        p: &Project,
        assets: &Assets,
        save: &mut ToolExport,
        studio: &mut studio::Session,
    ) {
        self.options.edit(ui, &p.wave);
        self.poll(ui.ctx(), p, assets);
        let plan = match Plan::new(p, assets, self.options) {
            Ok(plan) => plan,
            Err(e) => {
                ui.colored_label(ui.visuals().warn_fg_color, e);
                return;
            }
        };
        let [w, h] = plan.size;
        ui.label(format!("{w} × {h} · {:.3} µm/px", plan.pitch_mm * 1000.));
        ui.weak(format!(
            "{}² FFT · about {} MiB working memory",
            plan.layout.side(),
            plan.mib
        ));
        if plan.exposures > 1 {
            ui.weak(format!(
                "{} sequential exposures per wavelength.",
                plan.exposures
            ));
            ui.weak(if p.wave.phase_sampling() {
                "Adjust phase sampling in Optics to change render time and noise."
            } else {
                "Lower angular order to reduce render time."
            });
        }
        if self.options.padding == 1. {
            ui.weak("Light can wrap at the edges. Add padding to check the border.");
        }
        if p.wave.image_mask != ImageMask::Off && p.wave.image_plate.is_none() {
            ui.weak("The imported mask fills this FFT window. Its physical scale can change with resolution.");
        }
        if let Some(task) = &self.pending {
            let (stage, done, n) = self.progress.read();
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                if task.token.load(Ordering::Relaxed) {
                    ui.label("Stopping…");
                } else {
                    ui.label(format!("{stage} · {done}/{n}"));
                    if ui.button("Cancel render").clicked() {
                        self.cancel();
                    }
                }
            });
        } else if self.result.is_none() && ui.button("Render original pixels").clicked() {
            self.start(ui.ctx(), p, assets, plan);
        }
        if let Some(e) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        self.actions(
            ui,
            save,
            studio,
            studio::Sampling {
                pitch_mm: Some(plan.pitch_mm),
                nm: p.wave.reference_nm(p.nm),
                title: "4f photograph",
            },
        );
        ui.separator();
        ui.weak("The sampling controls below set the interactive preview.");
    }
}

#[cfg(test)]
mod tests;
