//! Interactive 3D surfaces. Mesh jobs own a single immutable parameter snapshot.
//! Orbit and zoom only reproject the last complete mesh.

mod projection;

use super::{Result, measure};
use crate::tools::calculator::{check, expression::Expr};
use egui::{Sense, Ui};
use little_clip_core::{
    BackgroundJobs,
    jobs::{JobError, task::Task},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const DRAG_GRID: usize = 28;
const SETTLED_GRID: usize = 44;
const SAMPLE_TIMEOUT: Duration = Duration::from_secs(6);

struct Mesh {
    n: usize,
    zs: Vec<Option<f64>>,
    z_min: f64,
    z_max: f64,
}

impl Mesh {
    fn sample(
        bound: &Expr,
        x_dom: [f64; 2],
        y_dom: [f64; 2],
        n: usize,
        cancelled: &AtomicBool,
    ) -> Result<Self> {
        let axis = |[lo, hi]: [f64; 2], i: usize| lo + (hi - lo) * (i as f64 / n as f64);
        let mut zs = Vec::with_capacity((n + 1) * (n + 1));
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;
        for j in 0..=n {
            if cancelled.load(Ordering::Relaxed) {
                return Err("Surface sampling cancelled.".into());
            }
            let y = axis(y_dom, j);
            for i in 0..=n {
                let x = axis(x_dom, i);
                let z = check::value_in(bound, &|name| match name {
                    "x" => Some(x),
                    "y" => Some(y),
                    _ => None,
                });
                if let Some(z) = z {
                    z_min = z_min.min(z);
                    z_max = z_max.max(z);
                }
                zs.push(z);
            }
        }
        if !z_min.is_finite() || !(z_max - z_min).is_finite() {
            return Err("No finite surface in this range. Check the formula and bounds.".into());
        }
        Ok(Self {
            n,
            zs,
            z_min,
            z_max,
        })
    }

    fn fraction(&self, z: f64) -> f32 {
        if self.z_max == self.z_min {
            0.5
        } else {
            ((z - self.z_min) / (self.z_max - self.z_min)) as f32
        }
    }
}

enum MeshJob {
    Waiting(usize),
    Running(usize, Task<Result<Mesh>>),
    Ready,
    Failed(String),
}

impl Clone for MeshJob {
    fn clone(&self) -> Self {
        match self {
            Self::Ready => Self::Ready,
            Self::Failed(e) => Self::Failed(e.clone()),
            Self::Waiting(n) | Self::Running(n, _) => Self::Waiting(*n),
        }
    }
}

#[derive(Clone)]
pub(super) struct Surface3D {
    expr: Expr,
    pub x_domain: [f64; 2],
    y_domain: [f64; 2],
    params: BTreeMap<String, f64>,
    view: projection::View,
    mesh: Option<Arc<Mesh>>,
    job: MeshJob,
}

impl Surface3D {
    pub fn new(e: &Expr) -> Result<Self> {
        let [z_expr, bx, by] = e.1.as_slice() else {
            return Err("3D plot expects plot3d expr, x=a..b, y=c..d.".into());
        };
        let range = |bounds: &Expr, name: &str| -> Result<[f64; 2]> {
            let [var, lo, hi] = bounds.1.as_slice() else {
                return Err("Missing surface bounds.".into());
            };
            if bounds.0 != "list" || var.0 != name || !var.1.is_empty() {
                return Err(format!("Expected range for {name}."));
            }
            let lo =
                check::value(lo, "", 0.).ok_or_else(|| format!("Invalid {name} lower bound."))?;
            let hi =
                check::value(hi, "", 0.).ok_or_else(|| format!("Invalid {name} upper bound."))?;
            if lo >= hi || !(hi - lo).is_finite() {
                return Err("Enter increasing, finite 3D plot intervals.".into());
            }
            Ok([lo, hi])
        };
        let mut params = BTreeMap::new();
        measure::bind_with(z_expr, &["x", "y"], &mut params);
        Ok(Self {
            expr: z_expr.clone(),
            x_domain: range(bx, "x")?,
            y_domain: range(by, "y")?,
            params,
            view: Default::default(),
            mesh: None,
            job: MeshJob::Waiting(SETTLED_GRID),
        })
    }

    fn poll(&mut self, pool: &BackgroundJobs, dragging: bool) {
        match &self.job {
            MeshJob::Waiting(grid) => {
                let n = *grid;
                let expr = measure::bind_with(&self.expr, &["x", "y"], &mut self.params);
                let (xd, yd) = (self.x_domain, self.y_domain);
                let task = Task::start(pool, SAMPLE_TIMEOUT, move |cancelled| {
                    Mesh::sample(&expr, xd, yd, n, cancelled)
                })
                .with_response_deadline(SAMPLE_TIMEOUT);
                self.job = MeshJob::Running(n, task);
            }
            MeshJob::Running(n, task) => {
                let Some(result) = task.poll() else { return };
                self.job = match result {
                    Ok(Ok(mesh)) => {
                        self.mesh = Some(Arc::new(mesh));
                        MeshJob::Ready
                    }
                    Err(JobError::QueueFull) => MeshJob::Waiting(*n),
                    Ok(Err(error)) => MeshJob::Failed(error),
                    Err(error) => MeshJob::Failed(error.to_string()),
                };
                if matches!(self.job, MeshJob::Failed(_)) {
                    self.mesh = None;
                }
            }
            _ => {}
        }
        // A coarse job can finish after the slider was released. Schedule
        // refinement before deciding whether this frame needs another poll.
        if !dragging
            && matches!(self.job, MeshJob::Ready)
            && self.mesh.as_ref().is_some_and(|m| m.n < SETTLED_GRID)
        {
            self.job = MeshJob::Waiting(SETTLED_GRID);
        }
    }

    fn controls(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        let mut dragging = false;
        ui.horizontal_wrapped(|ui| {
            for (name, value) in &mut self.params {
                let response = ui
                    .add(
                        egui::Slider::new(value, -10.0..=10.0)
                            .text(name.as_str())
                            .clamping(egui::SliderClamping::Never),
                    )
                    .on_hover_text("Double-click or middle-click to reset to 1");
                changed |= response.changed();
                dragging |= response.dragged();
                if crate::tools::view::slider_double_clicked(ui, &response) {
                    *value = 1.0;
                    changed = true;
                }
            }
            if ui.small_button("Reset view").clicked() {
                self.view = Default::default();
            }
            ui.weak("Drag to orbit · Scroll to zoom");
        });
        // Replacing the task drops its receiver and signals cancellation.
        // No superseded result can be applied to a newer slider position.
        if changed {
            self.job = MeshJob::Waiting(if dragging { DRAG_GRID } else { SETTLED_GRID });
        }
        dragging
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let dragging = self.controls(ui);
        let height = (ui.clip_rect().height() * 0.61).clamp(240.0, 525.0);
        let width = ui.available_width().max(1.);
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());
        if ui.is_rect_visible(rect) {
            self.poll(BackgroundJobs::global(), dragging);
            self.view.interact(ui, &resp);
            self.view.paint(ui, rect, self.mesh.as_deref());
        }
        ui.horizontal_wrapped(|ui| {
            ui.monospace(format!(
                "x ∈ [{:.3}, {:.3}]   y ∈ [{:.3}, {:.3}]",
                self.x_domain[0], self.x_domain[1], self.y_domain[0], self.y_domain[1]
            ));
            match &self.job {
                MeshJob::Failed(message) => {
                    ui.colored_label(ui.visuals().error_fg_color, message);
                    if ui.small_button("Retry").clicked() {
                        self.job = MeshJob::Waiting(SETTLED_GRID);
                        ui.ctx().request_repaint();
                    }
                }
                MeshJob::Waiting(_) | MeshJob::Running(..) => {
                    if ui.is_rect_visible(rect) {
                        ui.spinner();
                        ui.weak("Sampling surface…");
                        ui.ctx().request_repaint_after(Duration::from_millis(20));
                    }
                }
                MeshJob::Ready => {
                    if let Some(mesh) = &self.mesh {
                        ui.monospace(format!("z ∈ [{:.3}, {:.3}]", mesh.z_min, mesh.z_max));
                    }
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tools::calculator::expression::Scope;

    #[test]
    fn surface_jobs_refine_after_release_and_keep_only_the_latest_parameters() {
        let input = Scope::default()
            .compile("plot3d a*(x^2-y^2), x=-2..2, y=-2..2")
            .unwrap();
        let mut surf = Surface3D::new(&input.expr).unwrap();
        assert_eq!(surf.params.len(), 1);
        assert!(surf.mesh.is_none());
        let pool = BackgroundJobs::new(1, 2);
        surf.poll(&pool, false);
        assert!(matches!(surf.job, MeshJob::Running(SETTLED_GRID, _)));
        let mut copy = surf.clone();
        assert!(matches!(copy.job, MeshJob::Waiting(SETTLED_GRID)));

        // Simulate a slider edit and release while the first sample is pending.
        surf.params.insert("a".into(), 3.);
        surf.job = MeshJob::Waiting(DRAG_GRID);
        surf.poll(&pool, true);
        let start = std::time::Instant::now();
        for (surface, extent) in [(&mut surf, 12.), (&mut copy, 4.)] {
            while !matches!(surface.job, MeshJob::Ready) {
                assert!(start.elapsed() < SAMPLE_TIMEOUT);
                surface.poll(&pool, false);
                std::thread::yield_now();
            }
            let mesh = surface.mesh.as_ref().unwrap();
            assert_eq!(mesh.n, SETTLED_GRID);
            assert_eq!((mesh.z_min, mesh.z_max), (-extent, extent));
        }
    }

    #[test]
    fn cancelled_and_undefined_surfaces_cannot_publish_partial_meshes() {
        let expr = crate::tools::calculator::expression::parse("sqrt(x)").unwrap();
        let sample = |cancelled| {
            Mesh::sample(
                &expr,
                [-2., -1.],
                [0., 1.],
                DRAG_GRID,
                &AtomicBool::new(cancelled),
            )
        };
        assert!(sample(true).err().unwrap().contains("cancelled"));
        assert!(sample(false).err().unwrap().contains("No finite surface"));
    }
}
