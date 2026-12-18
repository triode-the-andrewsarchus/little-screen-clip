//! Polarization at one camera field point. Keep the angular pupil and
//! amplitude response alive as the input and analyzer are changed.
mod controls;
mod display;
mod export;
#[cfg(test)]
mod tests;
use super::{job::Delivery, maps::Gallery, measure::Profile, *};
use crate::tools::science::optics::bench::{Part, light, polarization};
use clip_optics::{
    field::jones::{Axis, Stokes},
    hybrid::vector::{Focus, Measurement},
};
use egui::Context;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Default, PartialEq)]
enum Plane {
    #[default]
    Light,
    Pupil,
    Image,
}

#[derive(Clone, Copy, PartialEq, Default)]
struct Drawing {
    plane: Plane,
    log: bool,
    phase: bool,
    separate: bool,
}

#[derive(Clone, PartialEq)]
struct Request {
    optics: OpticalKey,
    z_mm: f64,
    flat: bool,
    light: Stokes,
    origin: Option<archive::Origin>,
    analyzer: Axis,
    drawing: Drawing,
}

struct Report {
    request: Request,
    focus: Arc<Focus>,
    measurement: Arc<Measurement>,
    gallery: Gallery,
    profile: Profile,
    input_flux: f64,
    range: (f64, Option<f64>),
}

impl Request {
    fn propagate(&self, cache: Option<&Report>, cancel: &AtomicBool) -> Result<Arc<Focus>, String> {
        use super::super::train::{Train, wavefront::Polarized};
        let k = &self.optics;
        let pupil = if let Some(old) = cache.filter(|r| r.request.optics == *k) {
            if old.focus.z_mm == self.z_mm && old.focus.ideal == self.flat {
                return Ok(old.focus.clone());
            }
            old.focus.pupil.clone()
        } else {
            let t = Train::build(&k.scene, &k.settings).map_err(|e| e.1)?;
            let sampler = Polarized::new(&t)?;
            Arc::new(sampler.sample(k.end * k.fraction, k.nm, k.side, cancel)?)
        };
        Focus::new(pupil, self.z_mm, self.flat, cancel).map(Arc::new)
    }

    fn prepare(
        self,
        ctx: &Context,
        cache: Option<&Report>,
        cancel: &AtomicBool,
    ) -> Result<Arc<Report>, String> {
        let focus = self.propagate(cache, cancel)?;
        let measurement = match cache {
            Some(old)
                if Arc::ptr_eq(&focus, &old.focus)
                    && old.request.light == self.light
                    && old.request.analyzer == self.analyzer =>
            {
                old.measurement.clone()
            }
            _ => Arc::new(focus.measure(self.light, Some(self.analyzer), cancel)?),
        };
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let range = cache
            .filter(|old| Arc::ptr_eq(&focus.pupil, &old.focus.pupil))
            .map(|old| old.range)
            .unwrap_or_else(|| measure::focus_range(focus.pupil.geometry()));
        let profile = Profile::new(focus.pupil.geometry(), self.z_mm, &measurement.response);
        let input_flux = measurement.states.iter().map(|v| v[0]).sum();
        let gallery = self.drawing.prepare(ctx, &focus, &measurement, cancel)?;
        Ok(Arc::new(Report {
            request: self,
            focus,
            measurement,
            gallery,
            profile,
            input_flux,
            range,
        }))
    }
}

#[derive(Default)]
pub(super) struct Session {
    job: Delivery<Request, Arc<Report>>,
    drawing: Drawing,
    incident: light::Settings,
    use_pixel: bool,
    channel: Option<usize>,
    analyzer: Axis,
    flat: bool,
    selected: usize,
    anchor: Option<[f64; 2]>,
    pupil_zoom: Option<usize>,
    vertical: bool,
}
impl Session {
    pub(super) fn select_probe(&mut self, p: &Project, at: V, photo: Option<&Photo>) {
        let s = p.imaging.frame;
        let photo = photo.filter(|_| !s.chart);
        self.use_pixel = photo.is_some_and(|p| p.map.is_some());
        self.channel = super::super::super::plate::RGB
            .iter()
            .position(|&nm| p.rgb && nm == p.nm);
        if let Some(source) = Part::active_photo(&p.scene) {
            self.incident = camera::probe_light(source, at, photo);
        }
        self.analyzer = s.analyzer;
        self.flat = false;
        self.drawing = Drawing::default();
        self.anchor = None;
        self.selected = 0;
    }

    pub(super) fn zoom<'a>(&'a mut self, detector: &'a mut usize) -> &'a mut usize {
        if self.drawing.plane == Plane::Pupil {
            self.pupil_zoom.get_or_insert(1)
        } else {
            detector
        }
    }

    pub(super) fn phase_view(&self) -> bool {
        self.drawing.plane != Plane::Light && self.drawing.phase
    }

    pub fn suspend(&mut self) {
        self.job.suspend();
    }
}

impl Panel {
    pub(in super::super) fn polarized(incident: light::Settings) -> Self {
        Self {
            page: Page::Jones,
            jones: Session {
                incident,
                ..Session::default()
            },
            ..Self::default()
        }
    }

    fn pin_transfer(&mut self, ui: &mut Ui, r: &Report, sensor: Sensor) {
        use super::super::probe::{Conditions, Pixel, Polarization, Probe};
        let k = &r.request.optics;
        let Some(source) = Part::active_photo(&k.scene) else {
            return;
        };
        if r.focus.ideal {
            ui.weak("Disable Flat path to pin the physical wavefront.");
            return;
        }
        if k.side > 512 {
            ui.weak("Study grids go to 512². Reduce Pupil grid to pin this probe.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.jones.vertical, false, "Horizontal MTF");
            ui.selectable_value(&mut self.jones.vertical, true, "Vertical MTF");
            let axis = usize::from(self.jones.vertical);
            let mtf = r.profile.at(self.cycles, sensor.width_mm())[axis].norm();
            ui.label(format!("MTF {:.2}%", 100. * mtf));
            let conditions = Conditions {
                nm: k.nm,
                z_mm: r.focus.z_mm,
                pixel: Pixel::Fixed {
                    pitch_mm: sensor.pitch_mm,
                    fill: sensor.fill,
                },
                polarization: Some(Polarization::detected(r.request.light, r.request.analyzer)),
            };
            let probe = Probe {
                field: k.end * k.fraction / source.half,
                frequency: self.cycles,
                angle: 90. * axis as f64,
                conditions,
                weight: 1.,
            };
            if let Some(Action::Study(plan)) = self.camera.targets.controls(ui, probe, true, k.side)
            {
                self.plan = Some(plan);
            }
        });
    }

    pub(super) fn jones_view(
        &mut self,
        ui: &mut Ui,
        p: &mut Project,
        end: V,
        height: f32,
        photo: Option<&Photo>,
        save: &mut ToolExport,
    ) {
        let key = self.key(p, end, None);
        let Some(request) = self.jones.controls(ui, key, photo) else {
            self.jones.suspend();
            return;
        };
        let cache = self.jones.job.result.clone();
        let ready = self
            .jones
            .job
            .update(ui.ctx(), request, move |ctx, k, _, cancel| {
                k.prepare(ctx, cache.as_deref(), cancel)
            });
        if !ready {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.weak(if self.jones.job.result.is_some() {
                    "Updating Jones pupil · last result shown while computing"
                } else {
                    "Updating Jones pupil…"
                });
            });
        } else if let Some(e) = &self.jones.job.error {
            ui.colored_label(ui.visuals().warn_fg_color, e);
            self.focus_reset(ui);
            return;
        }
        let Some(report) = self.jones.job.result.clone() else {
            return;
        };
        if report.request.drawing.plane != self.jones.drawing.plane {
            return;
        }
        let (span, minimum) = report.range;
        self.focus_controls(ui, p, span, minimum, ready.then_some(report.focus.z_mm));
        let zoom = *self.jones.zoom(&mut self.zoom);
        self.jones.show(ui, &report, height, zoom);
        if ready {
            self.jones.exports(ui, &report, save);
        }
        if report.measurement.response.gain > 1e-14 {
            ui.collapsing("Transfer after analyzer", |ui| {
                self.sensor_controls(ui, p, false);
                let sensor = Sensor {
                    pitch_mm: 0.001 * p.imaging.camera.pitch,
                    fill: self.fill,
                };
                if ready {
                    self.pin_transfer(ui, &report, sensor);
                }
                plots::transfer(
                    ui,
                    &report.profile,
                    sensor,
                    &mut self.cycles,
                    (height * 0.34).clamp(177., 330.),
                );
            });
        }
        self.jones.details(ui, &report);
    }
}
