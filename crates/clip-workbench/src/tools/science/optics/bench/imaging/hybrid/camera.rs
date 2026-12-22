//! Whole-sensor images from the same field-dependent scalar or Jones pupils used
//! by point analysis. Reuse the survey when only the photo, sensor or
//! display changes. All ray, Fourier and pixel operations run on workers.
mod grid;
mod polarized;
pub(super) use polarized::probe_light;
mod render;
mod survey;
mod targets;
mod view;
use super::{
    super::{
        super::{
            Part,
            capture::{ResultImage, Shot},
            data,
            plate::{Progress, Quality, RGB},
            sampling,
            tiles::Layer,
        },
        train::{
            Train,
            wavefront::{Polarized, Sampler},
        },
    },
    Photo, Project, Settings, V,
    job::Delivery,
};
use crate::tools::art::ToolExport;
use clip_optics::field::jones::Axis;
use clip_optics::hybrid::{
    Model,
    camera::{Atlas, Detector, Flux, Source, Spot},
};
use egui::{Context, TextureId, Ui};
use image::Rgb32FImage;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub(in super::super::super) struct FrameSpec {
    pub grid: usize,
    pub pupil: usize,
    pub edge: usize,
    pub subsamples: usize,
    pub fill: f64,
    pub chart: bool,
    pub crop: bool,
    pub exposure: f32,
    pub offset: [f64; 2],
    pub polarized: bool,
    pub analyze: bool,
    pub analyzer: Axis,
}

impl Default for FrameSpec {
    fn default() -> Self {
        Self {
            grid: 3,
            pupil: 64,
            edge: 480,
            subsamples: 1,
            fill: 1.,
            chart: false,
            crop: false,
            exposure: 0.,
            offset: [0.; 2],
            polarized: false,
            analyze: false,
            analyzer: Axis::default(),
        }
    }
}

impl FrameSpec {
    pub fn valid(self) -> bool {
        matches!(self.grid, 3 | 5 | 7 | 9 | 13)
            && matches!(self.pupil, 64 | 128 | 256 | 512)
            && matches!(self.edge, 240 | 480 | 768 | 1024 | 1536 | 2048)
            && matches!(self.subsamples, 1 | 2 | 4)
            && (0.01..=1.).contains(&self.fill)
            && self.exposure.abs() <= 16.
            && self.analyzer.valid()
            && self.offset.iter().all(|q| q.abs() <= 1e6)
    }
}

const VIEWS: [&str; 3] = ["Geometric", "Flat phase", "Diffracted"];
const WAVE: usize = 2;

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

#[derive(Clone, PartialEq)]
struct Optics {
    scene: Vec<Part>,
    settings: Settings,
    grid: usize,
    side: usize,
    aspect: f64,
    z_mm: f64,
    polarized: bool,
    lines: Vec<f64>,
}

#[derive(Clone, PartialEq)]
struct SensorKey {
    optics: Optics,
    photo: Option<TextureId>,
    edge: usize,
    crop_pitch: Option<f64>,
    center: [f64; 2],
    sub: usize,
    fill: f64,
}

#[derive(Clone, PartialEq)]
struct Request {
    sensor: SensorKey,
    analyzer: Option<Axis>,
    exposure: f32,
}

impl Request {
    fn new(p: &Project, z_mm: f64, photo: Option<&Photo>) -> Self {
        let spec = p.imaging.frame;
        let source = photo.filter(|_| !spec.chart);
        let optics = Optics {
            scene: p.traced_scene().into_owned(),
            settings: p.imaging.pupil_settings(),
            grid: spec.grid,
            side: spec.pupil,
            aspect: source.map_or(1.5, Photo::aspect),
            z_mm,
            polarized: spec.polarized,
            lines: if p.rgb { RGB.into() } else { vec![p.nm] },
        };
        Self {
            sensor: SensorKey {
                optics,
                photo: source.map(|v| v.id),
                edge: spec.edge,
                crop_pitch: spec.crop.then_some(p.imaging.camera.pitch * 1e-3),
                center: if spec.crop { spec.offset } else { [0.; 2] },
                sub: spec.subsamples,
                fill: spec.fill,
            },
            exposure: spec.exposure,
            analyzer: (spec.polarized && spec.analyze).then_some(spec.analyzer),
        }
    }
}

#[derive(Clone)]
pub(in super::super::super) enum Signal {
    Intensity(Arc<Shot>),
    Stokes(ResultImage),
}

pub(in super::super::super) struct Picture {
    pub signal: Signal,
    pub span_mm: f64,
    pub lines: Vec<f64>,
}

pub(in super::super) enum Action {
    Inspect(V, f64),
    Transfer(Picture),
    Study(super::super::probe::Plan),
}

#[derive(Default)]
pub(super) struct Session {
    job: Delivery<Request, render::Frame>,
    viewer: view::Viewer,
    pub(super) targets: targets::Targets,
    stopped: bool,
    message: Option<String>,
}
impl Session {
    pub fn suspend(&mut self) {
        self.job.suspend();
        self.viewer.grid.suspend();
    }
    fn refresh(&mut self, ui: &mut Ui, key: Request, photo: Option<Photo>) -> bool {
        if self.stopped {
            if ui.button("Resume camera").clicked() {
                self.stopped = false;
            }
            return false;
        }
        let film = self.job.result.as_ref().map(|r| r.film.clone());
        self.job
            .update(ui.ctx(), key, move |ctx, next, progress, cancel| {
                render::Frame::new(ctx, next, photo, film, progress, cancel)
            })
    }

    fn status(&mut self, ui: &mut Ui, settled: bool) {
        if settled {
            if let Some(msg) = &self.job.error {
                ui.colored_label(ui.visuals().warn_fg_color, msg);
            }
        } else if !self.stopped {
            let (stage, done, count) = self.job.progress.read();
            ui.horizontal_wrapped(|ui| {
                ui.spinner();
                if count > 0 {
                    ui.label(format!("{stage} · {done}/{count}"));
                } else {
                    ui.label("Preparing camera…");
                }
                if ui.small_button("Stop").clicked() {
                    self.stopped = true;
                    self.suspend();
                }
            });
        }
        if (!settled || self.job.error.is_some()) && self.job.result.is_some() {
            ui.weak("Previous image · measurements and export paused");
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        z: &mut f64,
        photo: Option<Photo>,
        height: f32,
        save: &mut ToolExport,
    ) -> Option<Action> {
        let start = ui.cursor().top();
        model(ui, &mut p.imaging.frame, photo.as_ref());
        let spec = p.imaging.frame;
        let summary = format!(
            "{}² grid · {}² pupil · {} px · Shift {:+.3} mm",
            spec.grid, spec.pupil, spec.edge, *z
        );
        crate::tools::science::optics::bench::controls::section(
            ui,
            "hybrid-camera-sampling",
            "Camera & sampling",
            &summary,
            false,
            height >= 600. && ui.available_width() >= 680.,
            |ui| self.controls(ui, p, z, photo.is_some()),
        );
        let key = Request::new(p, *z, photo.as_ref());
        let ready = self.refresh(ui, key, photo);
        self.status(ui, ready);
        let ready = ready && self.job.error.is_none();
        let frame = self.job.result.as_mut()?;
        let remaining = height - (ui.cursor().top() - start);
        self.viewer.show(ui, frame, remaining, ready);
        if !ready {
            return None;
        }
        let transfer = self.viewer.export(ui, frame, save);
        let result = self
            .viewer
            .readout(ui, frame, &mut p.imaging.frame, z, &mut self.targets);
        let release = ui
            .horizontal_wrapped(|ui| {
                view::power(ui, frame, self.viewer.plane);
                ui.small_button("Release camera images")
                    .on_hover_text("Drop the previous image and pupil grid, and pause rendering.")
                    .clicked()
            })
            .inner;
        notes(ui, frame);
        if release {
            self.job = Delivery::default();
            self.viewer.grid.release();
            self.stopped = true;
        }
        transfer.or(result)
    }

    fn controls(&mut self, ui: &mut Ui, p: &mut Project, z: &mut f64, photo: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(photo, |ui| {
                ui.selectable_value(&mut p.imaging.frame.chart, false, "Photo")
            });
            if photo {
                ui.selectable_value(&mut p.imaging.frame.chart, true, "Spoke chart");
            } else {
                ui.weak("Spoke chart · load a photo above to use it here");
            }
            ui.separator();
            ui.checkbox(&mut p.rgb, "RGB")
                .on_hover_text("Three independent samples at 656.3, 546.1 and 486.1 nm.");
            if !p.rgb {
                ui.add(
                    egui::DragValue::new(&mut p.nm)
                        .range(380.0..=780.)
                        .suffix(" nm"),
                );
            }
            ui.label("Shift");
            ui.add(
                egui::DragValue::new(z)
                    .range(-30.0..=30.)
                    .speed(0.001)
                    .suffix(" mm")
                    .max_decimals(6),
            );
            if ui.small_button("At plate").clicked() {
                *z = 0.;
            }
            if ui
                .add_enabled(*z != 0., egui::Button::new("Move plate here"))
                .clicked()
            {
                self.message = super::shift_plate(p, *z).err();
                if self.message.is_none() {
                    *z = 0.;
                }
            }
        });
        if let Some(msg) = &self.message {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
        sensor(ui, &mut p.imaging);
    }
}

fn model(ui: &mut Ui, s: &mut FrameSpec, photo: Option<&Photo>) {
    let compact = ui.available_width() < 680.;
    ui.horizontal_wrapped(|ui|{
        ui.selectable_value(&mut s.polarized, false, "Scalar")
            .on_hover_text("Propagate intensity from an unpolarized object through scalar pupils.");
        ui.selectable_value(&mut s.polarized,true,"Jones · Stokes")
            .on_hover_text("Each independent source pixel illuminates a coherent, two-component pupil. Combine Stokes images across the object.");
        if s.polarized {
            ui.checkbox(&mut s.analyze,"Analyzer").on_hover_text("Analyze the finished plate without retracing the camera.");
            if s.analyze {
                if compact {
                    ui.menu_button("Axis…",|ui|{
                        ui.set_width(232.);
                        super::analyzer(ui,&mut s.analyzer);
                    });
                } else {
                    super::analyzer(ui,&mut s.analyzer);
                }
            }
        }
        let map=photo.filter(|_| !s.chart).and_then(|p|p.map.as_ref());
        if s.polarized {
            ui.weak(map.map_or("Bench source polarization",|m|m.source_name()))
                .on_hover_text("Flat source · one view. The input map, when present, replaces the source axis, gradient and highlight weighting.");
        } else if map.is_some() {
            ui.weak("Intensity I only · one view");
        }
    });
}

fn select(ui: &mut Ui, label: &'static str, n: &mut usize, options: &[usize]) {
    let id = ui.label(label).id;
    egui::ComboBox::from_id_salt(label)
        .width(63.)
        .selected_text(n.to_string())
        .show_ui(ui, |ui| {
            for &v in options {
                ui.selectable_value(n, v, v.to_string());
            }
        })
        .response
        .labelled_by(id);
}

fn sensor(ui: &mut Ui, s: &mut Settings) {
    let f = &mut s.frame;
    ui.horizontal_wrapped(|ui| {
        select(ui, "Field grid", &mut f.grid, &[3, 5, 7, 9, 13]);
        select(ui, "Pupil", &mut f.pupil, &[64, 128, 256, 512]);
        select(
            ui,
            "Long edge",
            &mut f.edge,
            &[240, 480, 768, 1024, 1536, 2048],
        );
        select(ui, "Subpixels", &mut f.subsamples, &[1, 2, 4]);
        ui.label("Fill");
        ui.add(
            egui::DragValue::new(&mut f.fill)
                .range(0.01..=1.)
                .speed(0.01),
        );
    });
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut f.crop, false, "Whole plate");
        ui.selectable_value(&mut f.crop, true, "Sensor crop");
        if f.crop {
            ui.add(
                egui::DragValue::new(&mut s.camera.pitch)
                    .range(0.5..=100.)
                    .speed(0.05)
                    .suffix(" µm/px"),
            );
            if ui.small_button("Center").clicked() {
                f.offset = [0.; 2];
            }
        }
        ui.label("Display");
        ui.add(
            egui::DragValue::new(&mut f.exposure)
                .range(-16.0..=16.)
                .speed(0.05)
                .suffix(" EV"),
        );
        if ui.small_button("Reset EV").clicked() {
            f.exposure = 0.;
        }
    });
}

fn notes(ui: &mut Ui, frame: &render::Frame) {
    let film = &frame.film;
    let b = &film.survey;
    let [w, h] = film.detector.size;
    let [a, c] = film.input;
    let pitch = film.detector.pitch_mm * 1000.;
    let summary = format!(
        "Source {a} × {c} · Plate {w} × {h} · {pitch:.3} µm/px · {} ms{}",
        frame.millis,
        if frame.reused {
            " · Reused pupil grid"
        } else {
            ""
        }
    );
    ui.collapsing(format!("Model & optical notes · {summary}"), |ui| {
        let kind = match b.model {
            Model::Paraxial => "Paraxial",
            Model::Refracted => "Refracted",
        };
        if b.key.polarized {
            ui.weak(format!("{kind} · Transverse Jones pupils · Rear of plate · PSF grid and nearest-pupil metrics use unpolarized light before the analyzer."))
                .on_hover_text("Direct path from a flat source. Flat phase removes geometric wavefront error while retaining coating and retarder phase. Longitudinal fields, depth, ghost paths and camera noise are omitted.");
        } else {
            ui.weak(format!("{kind} · Direct scalar image of a flat unpolarized source · Rear of plate · Same throughput and distortion in all three panels."))
              .on_hover_text("The source uses the shared RGB photograph in linear light. Depth, measured polarization, ghost paths, automatic exposure and camera noise stay out of this comparison. Flat phase keeps the sampled pupil shape and removes its wavefront error.");
        }
        if b.mixed {
            ui.weak("Thin lenses in this train act as quadratic phase screens.");
        }
        if b.coating && !b.key.polarized {
            ui.weak("Coatings use the mean transmitted S/P phase.");
        }
    });
    diagnostics(ui, film);
}

fn diagnostics(ui: &mut Ui, film: &render::Film) {
    let mut blocked = 0;
    let mut aliased = 0;
    let mut step = 0f64;
    let mut loss = 0f64;
    let mut edge = 0f64;
    let mut cutoff = 0f64;
    for sample in film.survey.bands.iter().flat_map(|b| &b.fields) {
        if let Some(sample) = sample {
            aliased += usize::from(sample.aliased);
            step = step.max(sample.operator_step);
            loss = loss.max(sample.averaging_loss);
            edge = edge.max(sample.rim);
            cutoff = cutoff.max(sample.profile.cutoff);
        } else {
            blocked += 1;
        }
    }
    let warn = ui.visuals().warn_fg_color;
    if blocked > 0 {
        ui.colored_label(warn,format!("{blocked} blocked field samples · zero throughput. Positions there use an affine continuation. Increase grid density near a cutoff."));
    }
    if aliased > 0 {
        ui.colored_label(warn,format!("{aliased} undersampled pupils · Increase Pupil or refocus. Diffracted results here may alias."));
    }
    if film.key.optics.polarized {
        ui.weak(format!("Largest Jones step {step:.4} turns · maximum pupil averaging loss {:.4}%",loss*100.))
            .on_hover_text("Adjacent angular cells can have different phases and polarization. Multiple rays in one cell can average destructively. Refine the pupil to check convergence.");
    }
    if edge > 0.01 {
        ui.colored_label(
            warn,
            format!(
                "Up to {:.2}% in a PSF rim · increase Pupil to check diffraction tails.",
                100. * edge
            ),
        );
    }
    if cutoff > 0.5 / film.detector.subpitch_mm() {
        ui.weak("Optical detail can exceed the integration grid. Increase Subpixels and check convergence.").on_hover_text("Pixel area is integrated before readout. Sampling above the sensor Nyquist limit can still alias.");
    }
    let lost = film
        .views
        .iter()
        .flat_map(|v| &v.flux)
        .filter(|f| f.transmitted > 0.)
        .map(|f| f.truncated / f.transmitted)
        .fold(0., f64::max);
    if lost > 1e-5 {
        ui.colored_label(warn,format!("Up to {:.3}% of transmitted energy exceeds the 256-subpixel blur radius. Use a coarser pitch or refocus.",100.*lost));
    }
}
#[cfg(test)]
mod tests;
