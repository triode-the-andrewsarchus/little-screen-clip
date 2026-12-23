//! Scalar and Jones diffraction analysis of the existing 3D camera.
mod camera;
pub(super) use camera::Action;
pub(in super::super) use camera::{FrameSpec, Picture, Signal};
mod job;
mod jones;
mod maps;
mod measure;
mod plots;
mod targets;

use super::{
    super::{Kind, Project, V, capture::solve::Map, preview, sampling},
    Settings,
};
use crate::tools::art::ToolExport;
use clip_optics::{archive, field::jones::Axis, hybrid::Model};
use egui::{DragValue, Slider, TextureId, Ui};
use image::RgbaImage;
use job::{Job, Key, Report};
use measure::OpticalKey;
use std::sync::Arc;

fn analyzer(ui: &mut Ui, axis: &mut Axis) {
    ui.add(
        Slider::new(&mut axis.angle_deg, -90.0..=90.)
            .text("Axis")
            .suffix("°"),
    );
    ui.add(
        Slider::new(&mut axis.ellipticity_deg, -45.0..=45.)
            .text("Ellipticity")
            .suffix("°"),
    );
    if ui.button("Linear S").clicked() {
        *axis = Axis::default();
    }
}

/// Keep the worker input alive independently of its display thumbnail.
#[derive(Clone)]
pub(super) struct Photo {
    id: TextureId,
    raster: Arc<RgbaImage>,
    map: Option<Arc<Map>>,
    exposure: Option<sampling::Exposure>,
}

impl From<preview::Source<'_>> for Photo {
    fn from(source: preview::Source<'_>) -> Self {
        Self {
            id: source.original.id(),
            raster: source.full.clone(),
            map: source.map.cloned(),
            exposure: source.exposure.cloned(),
        }
    }
}

impl Photo {
    pub(super) fn aspect(&self) -> f64 {
        let [w, h] = self.radiance().size();
        f64::from(w) / f64::from(h)
    }

    fn radiance(&self) -> sampling::Radiance<'_> {
        sampling::Radiance::new(&self.raster, self.map.as_deref(), self.exposure.as_ref())
    }
}

#[derive(PartialEq, Clone, Copy, Default)]
enum Page {
    #[default]
    Psf,
    Pupil,
    Jones,
    Transfer,
    Survey,
    Fans,
    Images,
}

#[derive(PartialEq, Clone, Copy)]
struct Sensor {
    pitch_mm: f64,
    fill: f64,
}
impl Sensor {
    fn width_mm(self) -> f64 {
        self.pitch_mm * self.fill.sqrt()
    }
}

#[derive(PartialEq, Clone, Copy)]
struct Display {
    page: Page,
    log: bool,
    sensor: Sensor,
}

pub(super) struct Panel {
    job: Job,
    jones: jones::Session,
    camera: camera::Session,
    pub(super) plan: Option<super::probe::Plan>,
    page: Page,
    side: usize,
    fraction: f64,
    z_mm: f64,
    cycles: f64,
    fill: f64,
    zoom: usize,
    log: bool,
    selected: usize,
    use_photo: bool,
    message: Option<String>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            job: Job::default(),
            jones: Default::default(),
            camera: Default::default(),
            plan: None,
            page: Page::Psf,
            side: 256,
            fraction: 0.,
            z_mm: 0.,
            cycles: 50.,
            fill: 1.,
            zoom: 4,
            log: true,
            selected: 2,
            use_photo: false,
            message: None,
        }
    }
}

fn shift_plate(p: &mut Project, shift: f64) -> Result<(), String> {
    let mut candidate = p.clone();
    let i = candidate
        .scene
        .iter()
        .position(|s| s.kind == Kind::Plate)
        .ok_or("Add a receiving plate.")?;
    let plate = &candidate.scene[i];
    if plate.group != 0 {
        return Err("Ungroup the plate before moving it independently.".into());
    }
    let target = plate.pos + plate.axis() * shift;
    candidate.move_component(i, target);
    if (target - candidate.scene[i].pos).norm() > 1e-8 {
        return Err("Shift exceeds bench bounds.".into());
    }
    candidate.check_image().map_err(|e| e.1)?;
    super::train::Train::build(&candidate.scene, &candidate.imaging).map_err(|e| e.1)?;
    *p = candidate;
    Ok(())
}

impl Panel {
    pub fn suspend(&mut self) {
        self.job.suspend();
        self.jones.suspend();
        self.camera.suspend();
    }

    pub fn photograph(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        photo: Option<Photo>,
        height: f32,
        save: &mut ToolExport,
    ) -> Option<Action> {
        self.job.suspend();
        self.jones.suspend();
        let action = self
            .camera
            .show(ui, p, &mut self.z_mm, photo.clone(), height, save);
        if let Some(Action::Inspect(at, nm)) = &action {
            p.nm = *nm;
            self.side = p.imaging.frame.pupil;
            self.fill = p.imaging.frame.fill;
            self.fraction = 1.;
            self.page = if p.imaging.frame.polarized {
                self.jones.select_probe(p, *at, photo.as_ref());
                Page::Jones
            } else {
                Page::Psf
            };
            self.selected = 2;
        }
        action
    }

    fn controls(&mut self, ui: &mut Ui, p: &mut Project, have_photo: bool) {
        let compact = ui.available_width() < 520.;
        if compact {
            ui.spacing_mut().slider_width = (ui.available_width() - 282.).clamp(48., 100.);
        }
        let pages = [
            (Page::Psf, "Point spread"),
            (Page::Pupil, "Pupil & OPD"),
            (Page::Jones, "Jones pupil"),
            (Page::Transfer, "Transfer"),
            (Page::Survey, "Field & focus"),
            (Page::Fans, "Ray fans"),
            (Page::Images, "Image comparison"),
        ];
        let selected = pages.iter().find(|(page, _)| self.page == *page).unwrap().1;
        let mut choose = |ui: &mut Ui| {
            for (page, label) in pages {
                ui.selectable_value(&mut self.page, page, label);
            }
        };
        if compact {
            egui::ComboBox::from_id_salt("hybrid-page")
                .width(180.)
                .selected_text(selected)
                .show_ui(ui, &mut choose);
        } else {
            ui.horizontal_wrapped(choose);
        }
        ui.horizontal_wrapped(|ui| {
            let name = ui.label("Pupil grid");
            egui::ComboBox::from_id_salt("pupil_grid")
                .selected_text(format!("{}²", self.side))
                .width(68.)
                .show_ui(ui, |ui| {
                    for n in [64, 128, 256, 512, 1024] {
                        ui.selectable_value(&mut self.side, n, format!("{n}²"));
                    }
                })
                .response
                .labelled_by(name.id);
            ui.add(
                Slider::new(&mut self.fraction, -1.0..=1.)
                    .text("Field")
                    .fixed_decimals(3),
            );
            let name = ui.label(if compact { "λ" } else { "Wavelength" });
            ui.add(
                DragValue::new(&mut p.nm)
                    .range(380.0..=780.)
                    .suffix(" nm")
                    .speed(1.),
            )
            .labelled_by(name.id);
            if matches!(self.page, Page::Psf | Page::Jones) {
                ui.add_enabled(
                    self.page != Page::Jones || !self.jones.phase_view(),
                    egui::Checkbox::new(&mut self.log, "Log"),
                )
                .on_hover_text("Apply logarithmic contrast to the intensity views.");
                let selected = if self.page == Page::Jones {
                    self.jones.zoom(&mut self.zoom)
                } else {
                    &mut self.zoom
                };
                for zoom in [1, 2, 4, 8, 16] {
                    ui.selectable_value(selected, zoom, format!("{zoom}×"));
                }
            }
        });
        if matches!(self.page, Page::Transfer | Page::Survey | Page::Images) {
            self.sensor_controls(ui, p, have_photo);
        }
    }

    fn sensor_controls(&mut self, ui: &mut Ui, p: &mut Project, have_photo: bool) {
        ui.horizontal_wrapped(|ui| {
            let name = ui.label("Sensor pitch");
            ui.add(
                DragValue::new(&mut p.imaging.camera.pitch)
                    .range(0.5..=100.)
                    .suffix(" µm")
                    .speed(0.05),
            )
            .labelled_by(name.id);
            ui.add(Slider::new(&mut self.fill, 0.01..=1.).text("Fill"))
                .on_hover_text("Sensitive fraction of each pixel’s area");
            if self.page == Page::Images {
                ui.selectable_value(&mut self.use_photo, false, "Test chart");
                ui.add_enabled_ui(have_photo, |ui| {
                    ui.selectable_value(&mut self.use_photo, true, "Photo center");
                });
                if !have_photo {
                    self.use_photo = false;
                }
            } else {
                let name = ui.label("Measure");
                ui.add(
                    DragValue::new(&mut self.cycles)
                        .range(0.0..=10000.)
                        .speed(0.25)
                        .suffix(" lp/mm"),
                )
                .labelled_by(name.id);
            }
        });
    }

    fn key(&self, p: &Project, end: V, photo: Option<TextureId>) -> Key {
        let s = p.imaging;
        // Sensor and exposure edits do not affect the launch pupil.
        let settings = s.pupil_settings();
        let optics = OpticalKey {
            scene: p.traced_scene().into_owned(),
            settings,
            end,
            fraction: self.fraction,
            side: self.side,
            nm: p.nm,
        };
        let sensor = Sensor {
            pitch_mm: s.camera.pitch * 0.001,
            fill: self.fill,
        };
        let display = Display {
            page: self.page,
            log: self.log,
            sensor,
        };
        Key {
            optics,
            z_mm: self.z_mm,
            display,
            photo,
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        end: V,
        h: f32,
        photo: Option<Photo>,
        save: &mut ToolExport,
    ) {
        self.camera.suspend();
        self.controls(ui, p, photo.is_some());
        if self.page == Page::Jones {
            self.job.suspend();
            self.jones_view(ui, p, end, h, photo.as_ref(), save);
            return;
        }
        self.jones.suspend();
        let photo = photo.filter(|_| self.use_photo && self.page == Page::Images);
        let key = self.key(p, end, photo.as_ref().map(|a| a.id));
        let ready = self.job.tick(ui.ctx(), key, photo);
        if !ready {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak("Calculating pupil and transfer… Previous measurements remain visible.");
            });
        } else if let Some(text) = &self.job.error {
            ui.colored_label(ui.visuals().warn_fg_color, text);
            self.focus_reset(ui);
            return;
        }
        let Some(report) = self.job.result.clone() else {
            return;
        };
        self.focus_controls(
            ui,
            p,
            report.bundle.span_mm,
            report.bundle.minimum_mm,
            ready.then_some(report.focus.z_mm),
        );
        metrics(ui, &report, self.cycles);
        if report.display.page != self.page {
            return;
        }
        let gallery = match &report.gallery {
            Ok(gallery) => gallery,
            Err(reason) => {
                ui.colored_label(ui.visuals().warn_fg_color, reason);
                return;
            }
        };
        gallery.show(ui, h, &report.focus, self.zoom, &mut self.selected);
        self.details(ui, &report, h);
        if ready {
            self.exports(ui, &report, gallery, save);
        }
        model_notes(ui, &report);
    }

    fn focus_reset(&mut self, ui: &mut Ui) {
        if ui.button("At plate").clicked() {
            self.z_mm = 0.;
            self.message = None;
        }
    }

    fn focus_controls(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        span: f64,
        minimum: Option<f64>,
        measured_z: Option<f64>,
    ) {
        let span = span.max(self.z_mm.abs());
        ui.horizontal_wrapped(|ui| {
            ui.add(
                Slider::new(&mut self.z_mm, -span..=span)
                    .text("Virtual shift")
                    .suffix(" mm")
                    .fixed_decimals(5),
            );
            self.focus_reset(ui);
            if let Some(z) = minimum
                && ui.add_enabled(measured_z.is_some(),egui::Button::new("Min RMS focus"))
                    .on_hover_text(format!("Preview {z:+.6} mm. Minimize wavefront RMS at this field and wavelength after removing piston and tilt. The physical plate stays put."))
                    .clicked()
            {
                self.z_mm=z;
                self.message=None;
            }
            let measured = measured_z==Some(self.z_mm) && self.z_mm!=0.;
            if ui
                .add_enabled(measured, egui::Button::new("Move plate here"))
                .clicked()
            {
                self.message = shift_plate(p, self.z_mm).err();
                if self.message.is_none() {
                    self.z_mm = 0.;
                }
            }
            if let Some(e) = &self.message {
                ui.colored_label(ui.visuals().warn_fg_color, e);
            }
        });
    }

    fn details(&mut self, ui: &mut Ui, r: &Report, height: f32) {
        let h = (height * 0.34).clamp(177., 330.);
        let s = r.display.sensor;
        let f = &r.focus;
        match self.page {
            Page::Jones => {}
            Page::Psf => plots::energy(ui, f, h, self.zoom),
            Page::Pupil => plots::zernike(ui, f),
            Page::Transfer => plots::transfer(ui, &f.profile, s, &mut self.cycles, h),
            Page::Survey => plots::survey(ui, &r.bundle, h, self, s),
            Page::Fans => plots::fans(ui, &r.bundle, f.z_mm, h),
            Page::Images => {
                ui.weak("Local monochrome image at this field · 96 × 96 pixels · 4× sampling before pixel integration · identical input and exposure");
                if self.use_photo {
                    ui.weak("Center patch at two source pixels per sensor pitch. Linear luminance from source intensity I.");
                } else {
                    ui.weak("Sweep from 0.04 to 0.85 cycles/pixel, slanted edge and radial chirp. Above 0.5 cycles/pixel look for aliases.");
                }
            }
        }
    }

    fn exports(&self, ui: &mut Ui, r: &Report, gallery: &maps::Gallery, save: &mut ToolExport) {
        let Some(image) = gallery.selected(self.selected) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy selected").clicked() {
                ui.ctx()
                    .copy_image(egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        &image,
                    ));
            }
            save.png_export(ui, "quality.png", move |_| Ok((*image).clone()));
            if self.page == Page::Pupil {
                let f = r.focus.clone();
                save.bytes_export(ui, "pupil.lscfield", move |_| {
                    archive::encode_field(
                        &f.field,
                        None,
                        "Angular pupil at 1 mm reference distance",
                    )
                });
                save.export_status(ui, &["pupil.lscfield"]);
            }
        });
    }
}

fn metrics(ui: &mut Ui, r: &Report, cycles: f64) {
    let p = &r.focus.profile;
    let stats = p.stats;
    let s = r.display.sensor;
    let nyquist = 0.5 / s.pitch_mm;
    let [x, y] = r.bundle.pupil.position(r.focus.z_mm);
    ui.horizontal_wrapped(|ui| {
        let peak = r.focus.peak;
        let [dx, dy] = peak.offset_mm.map(|v| v * 1000.);
        ui.strong(format!("Strehl {:.4} · sampled {:.4}", peak.strehl, p.strehl))
            .on_hover_text(format!("Local peak ({dx:+.3}, {dy:+.3}) µm from image center. The first ratio searches between pixels near the brightest sample. Both ratios use a flat-phase reference with the same pupil amplitude. Field and focus plots use sampled values."));
        ui.label(format!(
            "RMS {:.4} µm · PV {:.4} µm · Cutoff {:.1} lp/mm",
            stats.rms_um, stats.peak_to_valley_um, p.cutoff
        ));
        ui.weak(format!(
            "Image center ({x:.3}, {y:.3}) mm · {} rays",
            r.bundle.pupil.count()
        ));
    });
    if stats.aliased() {
        ui.colored_label(ui.visuals().warn_fg_color,format!("Pupil undersampled · {:.2} waves per step, {:.2} within a bin. Increase the grid or refocus before interpreting diffraction or transfer.",stats.max_step_waves,stats.spread_waves));
    }
    if matches!(r.display.page, Page::Transfer | Page::Survey | Page::Images) {
        let [a, b] = p.at(cycles, s.width_mm()).map(|z| z.norm() * 100.);
        ui.horizontal_wrapped(|ui| {
            if r.display.page != Page::Images {
                ui.label(format!(
                    "MTF with pixel · H {a:.2}% · V {b:.2}% at {cycles:.2} lp/mm"
                ));
            }
            ui.label(format!("Nyquist {nyquist:.2} lp/mm"));
            if p.cutoff > nyquist {
                ui.colored_label(ui.visuals().warn_fg_color, "Sensor aliasing possible");
            }
        });
    }
}

fn model_notes(ui: &mut Ui, r: &Report) {
    let b = &r.bundle;
    let kind = match b.model {
        Model::Paraxial => "Paraxial slopes",
        Model::Refracted => "Refracted direction cosines",
    };
    ui.collapsing("Model & optical notes", |ui| {
        ui.weak(format!(
            "{kind} · {:.1} nm · Unpolarized point, direct path only · Scalar angular pupil · PSF pitch {:.3} µm",
            b.key.nm,
            1000. * r.focus.wave.psf.grid().pitch_mm()
        ));
        if b.mixed {
            ui.weak("Ideal lenses here are quadratic phase plates. Their off-axis bending can differ from geometric thin lenses.");
        }
        if b.coating {
            ui.weak("Coatings use the mean S/P transmitted phase relative to normal incidence.");
        }
        if r.display.page == Page::Pupil {
            ui.weak("Angular pupil at a 1 mm reference distance · blue for negative OPD, red for positive. Phase wraps at 360°.");
        }
    });
}
#[cfg(test)]
mod tests;
