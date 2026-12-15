//! One cancellable calculation per design. Never label a previous or
//! provisional sweep as the response of the new geometry.
use super::{Curve, Geometry, Model, Project, Study};
use crate::BackgroundJobs;
use egui::Ui;
use little_clip_core::jobs::task::Task;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Settings {
    pub spatial: bool,
    pub angle: f64,
    pub q: f64,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            spatial: true,
            angle: 0.,
            q: 15.,
        }
    }
}
impl Settings {
    pub fn controls(&mut self, ui: &mut Ui) {
        ui.selectable_value(&mut self.spatial, true, "Spatial")
            .on_hover_text("Rigid cabinet, internal reflections, finite baffle and directional radiation at 1 m");
        ui.selectable_value(&mut self.spatial, false, "Classic")
            .on_hover_text("Uniform pressure in the chamber and an infinite baffle at 1 m");
        if self.spatial {
            ui.separator();
            ui.label("Listener");
            ui.add(
                egui::Slider::new(&mut self.angle, -180.0..=180.)
                    .suffix("°")
                    .integer(),
            )
            .on_hover_text("0° faces the front, +90° is the right side, ±180° is behind the box.");
            let quality = egui::DragValue::new(&mut self.q)
                .range(2.0..=80.)
                .speed(0.1)
                .prefix("Mode Q ")
                .fixed_decimals(1);
            ui.add(quality).on_hover_text("Higher Q means less damping of internal standing waves. This estimate is separate from vent leakage.");
        }
    }
}

type ResultCurve = Result<Arc<Curve>, String>;
#[derive(Default)]
pub(super) struct Simulation {
    request: Option<(Project, Settings, Instant)>,
    pending: Option<Task<ResultCurve>>,
    ready: Option<ResultCurve>,
}
impl Simulation {
    pub fn study(
        &mut self,
        ui: &Ui,
        p: Project,
        settings: Settings,
    ) -> Result<Study, &'static str> {
        if self
            .request
            .is_none_or(|(old, params, _)| old != p || params != settings)
        {
            self.request = Some((p, settings, Instant::now()));
            self.pending = None;
            self.ready = None;
        }
        let size = p.size()?;
        let body = Geometry::new(&p, size);
        let model = Model::new(&p, size)?;
        let faults = body.faults(&p);
        if settings.spatial && faults.is_empty() {
            self.update(ui, model, &body);
        }
        let mut status = None;
        let curve = match &self.ready {
            Some(Ok(c)) => Arc::clone(c),
            result => {
                if settings.spatial {
                    status = Some(match result {
                        Some(Err(err)) => err.clone(),
                        _ => faults.first().cloned().unwrap_or_else(|| "Solving…".into()),
                    });
                }
                Arc::new(model.curve())
            }
        };
        Ok(Study {
            size,
            body,
            curve,
            faults,
            status,
        })
    }
    fn update(&mut self, ui: &Ui, model: Model, g: &Geometry) {
        let Some((p, settings, start)) = self.request else {
            return;
        };
        if let Some(result) = self.pending.as_ref().and_then(Task::poll) {
            self.ready = Some(result.unwrap_or_else(|err| Err(err.to_string())));
            self.pending = None;
        }
        if self.ready.is_some() {
            return;
        }
        if self.pending.is_none() && start.elapsed() >= Duration::from_millis(75) {
            let body = g.clone();
            self.pending = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |cancel| {
                    model
                        .spatial(&p, &body, settings.angle, settings.q, cancel)
                        .map(Arc::new)
                },
            ));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(25));
    }
}
impl Study {
    pub fn caption(&self, ui: &mut Ui) {
        if let Some(status) = &self.status {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                if self.faults.is_empty() {
                    format!("Classic preview · {status}")
                } else {
                    "Classic preview · Check fit".to_string()
                },
            )
            .on_hover_text(status);
        } else {
            self.curve.mode_caption(ui);
        }
    }
}

impl Curve {
    pub fn mode_caption(&self, ui: &mut Ui) {
        if !self.modes.is_empty() {
            let modes = self
                .modes
                .iter()
                .map(|hz| format!("{hz:.0}"))
                .collect::<Vec<_>>()
                .join(" · ");
            ui.weak(format!("Cavity modes   {modes} Hz")).on_hover_text("First three estimated rigid-wall modes. A mode may be above the plot range or weakly excited.");
        }
    }
}
