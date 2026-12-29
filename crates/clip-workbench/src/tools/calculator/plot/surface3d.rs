//! Interactive 3D surface plotting (`plot3d sin(x)*cos(y)` / `plot z = x^2 - y^2`)
//! with bounded mesh sampling, painter's-algorithm depth sorting, orbit/zoom, and
//! live parameter sliders.

use super::{Result, has_loop_op, measure};
use crate::tools::calculator::{check::value, expression::Expr};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, epaint::PathShape};
use little_clip_core::{BackgroundJobs, jobs::task::Task};
use std::collections::BTreeMap;

const DRAG_GRID: usize = 28;
const SETTLED_GRID: usize = 44;

#[derive(Clone)]
struct Mesh {
    nx: usize,
    ny: usize,
    xs: Vec<f64>,
    ys: Vec<f64>,
    zs: Vec<Option<f64>>,
    z_min: f64,
    z_max: f64,
}

impl Mesh {
    fn sample(
        bound: &Expr,
        vx: &str,
        vy: &str,
        x_dom: [f64; 2],
        y_dom: [f64; 2],
        n: usize,
    ) -> Self {
        let xs: Vec<f64> = (0..=n)
            .map(|i| x_dom[0] + (x_dom[1] - x_dom[0]) * (i as f64 / n as f64))
            .collect();
        let ys: Vec<f64> = (0..=n)
            .map(|j| y_dom[0] + (y_dom[1] - y_dom[0]) * (j as f64 / n as f64))
            .collect();
        let mut zs = Vec::with_capacity((n + 1) * (n + 1));
        let mut z_min = f64::INFINITY;
        let mut z_max = f64::NEG_INFINITY;
        for &y in &ys {
            for &x in &xs {
                let zv = eval_xy(bound, vx, x, vy, y);
                if let Some(z) = zv
                    && z.is_finite()
                {
                    z_min = z_min.min(z);
                    z_max = z_max.max(z);
                    zs.push(Some(z));
                } else {
                    zs.push(None);
                }
            }
        }
        if !z_min.is_finite() || !z_max.is_finite() {
            z_min = -1.0;
            z_max = 1.0;
        } else if (z_max - z_min).abs() < 1e-9 {
            z_min -= 0.5;
            z_max += 0.5;
        }
        Self {
            nx: n,
            ny: n,
            xs,
            ys,
            zs,
            z_min,
            z_max,
        }
    }

    fn z_at(&self, i: usize, j: usize) -> Option<f64> {
        self.zs[j * (self.nx + 1) + i]
    }
}

fn eval_xy(expr: &Expr, vx: &str, x: f64, vy: &str, y: f64) -> Option<f64> {
    let sub_y = super::super::expression::substitute_var_in_expr(
        expr.clone(),
        vy,
        &Expr(y.to_string(), vec![]),
    );
    value(&sub_y, vx, x)
}

enum MeshJob {
    Idle,
    Running(Task<Mesh>),
}

pub(super) struct Surface3D {
    pub expr: Expr,
    bound: Expr,
    pub var_x: String,
    pub var_y: String,
    pub x_domain: [f64; 2],
    pub y_domain: [f64; 2],
    pub params: BTreeMap<String, f64>,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    mesh: Mesh,
    coarse: bool,
    job: MeshJob,
}

impl Clone for Surface3D {
    fn clone(&self) -> Self {
        Self {
            expr: self.expr.clone(),
            bound: self.bound.clone(),
            var_x: self.var_x.clone(),
            var_y: self.var_y.clone(),
            x_domain: self.x_domain,
            y_domain: self.y_domain,
            params: self.params.clone(),
            yaw: self.yaw,
            pitch: self.pitch,
            zoom: self.zoom,
            mesh: self.mesh.clone(),
            coarse: self.coarse,
            job: MeshJob::Idle,
        }
    }
}

impl Surface3D {
    pub fn new(e: &Expr) -> Result<Self> {
        let [z_expr, bx, by] = e.1.as_slice() else {
            return Err("3D plot expects plot3d expr, x=a..b, y=c..d.".into());
        };
        if bx.0 != "list" || bx.1.len() != 3 || by.0 != "list" || by.1.len() != 3 {
            return Err("3D plot bounds must be lists [var, lo, hi].".into());
        }
        let var_x = bx.1[0].0.clone();
        let var_y = by.1[0].0.clone();
        let xlo = value(&bx.1[1], "", 0.0).ok_or("Invalid x lower bound.")?;
        let xhi = value(&bx.1[2], "", 0.0).ok_or("Invalid x upper bound.")?;
        let ylo = value(&by.1[1], "", 0.0).ok_or("Invalid y lower bound.")?;
        let yhi = value(&by.1[2], "", 0.0).ok_or("Invalid y upper bound.")?;
        if xlo >= xhi || ylo >= yhi || !(xhi - xlo).is_finite() || !(yhi - ylo).is_finite() {
            return Err("Enter increasing, finite 3D plot intervals.".into());
        }
        let mut params = BTreeMap::new();
        let bound = measure::bind_with(z_expr, &[var_x.as_str(), var_y.as_str()], &mut params);
        let mesh = Mesh::sample(&bound, &var_x, &var_y, [xlo, xhi], [ylo, yhi], DRAG_GRID);
        if mesh.zs.iter().all(Option::is_none) {
            return Err("No real values for 3D surface in this domain.".into());
        }
        Ok(Self {
            expr: z_expr.clone(),
            bound,
            var_x,
            var_y,
            x_domain: [xlo, xhi],
            y_domain: [ylo, yhi],
            params,
            yaw: 0.65,
            pitch: 0.52,
            zoom: 1.0,
            mesh,
            coarse: true,
            job: MeshJob::Idle,
        })
    }

    fn resample(&mut self, grid: usize) {
        let heavy = has_loop_op(&self.bound);
        if heavy {
            let b = self.bound.clone();
            let vx = self.var_x.clone();
            let vy = self.var_y.clone();
            let xd = self.x_domain;
            let yd = self.y_domain;
            self.job =
                MeshJob::Running(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                    Mesh::sample(&b, &vx, &vy, xd, yd, grid)
                }));
        } else {
            self.mesh = Mesh::sample(
                &self.bound,
                &self.var_x,
                &self.var_y,
                self.x_domain,
                self.y_domain,
                grid,
            );
            self.coarse = grid <= DRAG_GRID;
        }
    }

    fn poll(&mut self) {
        if let MeshJob::Running(task) = &self.job
            && let Some(res) = task.poll()
        {
            if let Ok(m) = res {
                self.coarse = m.nx <= DRAG_GRID;
                self.mesh = m;
            }
            self.job = MeshJob::Idle;
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        self.poll();
        let mut changed = false;
        let mut dragging_slider = false;
        ui.horizontal_wrapped(|ui| {
            for (name, v) in &mut self.params {
                let r = ui
                    .add(
                        egui::Slider::new(v, -10.0..=10.0)
                            .text(name.as_str())
                            .clamping(egui::SliderClamping::Never),
                    )
                    .on_hover_text("Double-click or middle-click to reset to 1");
                changed |= r.changed();
                dragging_slider |= r.dragged();
                if crate::tools::view::slider_double_clicked(ui, &r) {
                    *v = 1.0;
                    changed = true;
                }
            }
            if ui.small_button("Reset view").clicked() {
                self.yaw = 0.65;
                self.pitch = 0.52;
                self.zoom = 1.0;
            }
            ui.weak("3D Surface · Drag to orbit · Scroll to zoom");
        });
        if changed {
            self.bound = measure::bind_with(
                &self.expr,
                &[self.var_x.as_str(), self.var_y.as_str()],
                &mut self.params,
            );
            self.resample(if dragging_slider {
                DRAG_GRID
            } else {
                SETTLED_GRID
            });
        } else if self.coarse && matches!(self.job, MeshJob::Idle) {
            self.resample(SETTLED_GRID);
        }

        let height = (ui.clip_rect().height() * 0.61).clamp(240.0, 525.0);
        let width = ui.available_width().max(260.0);
        let (rect, resp) =
            ui.allocate_exact_size(egui::vec2(width, height), Sense::click_and_drag());

        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw += d.x * 0.008;
            self.pitch = (self.pitch + d.y * 0.008).clamp(-1.45, 1.45);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.4, 3.0);
            }
        }

        self.paint(ui, rect);
        ui.monospace(format!(
            "{} ∈ [{:.3}, {:.3}]   {} ∈ [{:.3}, {:.3}]   z ∈ [{:.3}, {:.3}]",
            self.var_x,
            self.x_domain[0],
            self.x_domain[1],
            self.var_y,
            self.y_domain[0],
            self.y_domain[1],
            self.mesh.z_min,
            self.mesh.z_max
        ));
    }

    fn paint(&self, ui: &Ui, rect: Rect) {
        let painter = ui.painter().with_clip_rect(rect);
        let bg = ui.visuals().extreme_bg_color;
        painter.rect_filled(rect, 4.0, bg);
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            egui::StrokeKind::Inside,
        );

        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let scale = rect.height().min(rect.width()) * 0.34 * self.zoom;
        let center = rect.center();

        let project = |nx: f64, ny: f64, nz: f64| -> (Pos2, f32) {
            let x = nx as f32;
            let y = ny as f32;
            let z = nz as f32;
            // Rotate around Z (yaw), then around X (pitch)
            let rx = x * cy - y * sy;
            let ry = x * sy + y * cy;
            let py = ry * sp - z * cp;
            let depth = ry * cp + z * sp;
            let persp = 4.2 / (4.2 + depth * 0.55);
            let sx = center.x + rx * scale * persp;
            let sy_scr = center.y + py * scale * persp;
            (Pos2::new(sx, sy_scr), depth)
        };

        let norm = |v: f64, lo: f64, hi: f64| -> f64 {
            let span = (hi - lo).max(1e-9);
            ((v - lo) / span) * 2.0 - 1.0
        };

        let m = &self.mesh;
        let mut quads: Vec<(f32, [Pos2; 4], Color32)> = Vec::with_capacity(m.nx * m.ny);
        for j in 0..m.ny {
            for i in 0..m.nx {
                let (Some(z00), Some(z10), Some(z11), Some(z01)) = (
                    m.z_at(i, j),
                    m.z_at(i + 1, j),
                    m.z_at(i + 1, j + 1),
                    m.z_at(i, j + 1),
                ) else {
                    continue;
                };
                let (p00, d00) = project(
                    norm(m.xs[i], self.x_domain[0], self.x_domain[1]),
                    norm(m.ys[j], self.y_domain[0], self.y_domain[1]),
                    norm(z00, m.z_min, m.z_max),
                );
                let (p10, d10) = project(
                    norm(m.xs[i + 1], self.x_domain[0], self.x_domain[1]),
                    norm(m.ys[j], self.y_domain[0], self.y_domain[1]),
                    norm(z10, m.z_min, m.z_max),
                );
                let (p11, d11) = project(
                    norm(m.xs[i + 1], self.x_domain[0], self.x_domain[1]),
                    norm(m.ys[j + 1], self.y_domain[0], self.y_domain[1]),
                    norm(z11, m.z_min, m.z_max),
                );
                let (p01, d01) = project(
                    norm(m.xs[i], self.x_domain[0], self.x_domain[1]),
                    norm(m.ys[j + 1], self.y_domain[0], self.y_domain[1]),
                    norm(z01, m.z_min, m.z_max),
                );
                let depth = 0.25 * (d00 + d10 + d11 + d01);
                let z_avg = 0.25 * (z00 + z10 + z11 + z01);
                let t = ((z_avg - m.z_min) / (m.z_max - m.z_min)).clamp(0.0, 1.0) as f32;
                let fill = height_color(t, ui.visuals().dark_mode);
                quads.push((depth, [p00, p10, p11, p01], fill));
            }
        }
        // Painter's algorithm: draw farthest quads first
        quads.sort_by(|a, b| b.0.total_cmp(&a.0));
        let wire = Stroke::new(0.6, ui.visuals().text_color().gamma_multiply(0.18));
        for (_, pts, fill) in quads {
            painter.add(PathShape::convex_polygon(pts.to_vec(), fill, wire));
        }

        // Labeled coordinate axes
        let axis_color = ui.visuals().text_color().gamma_multiply(0.65);
        let origin = project(0.0, 0.0, -1.0).0;
        for (end, label) in [
            (project(1.2, 0.0, -1.0).0, self.var_x.as_str()),
            (project(0.0, 1.2, -1.0).0, self.var_y.as_str()),
            (project(0.0, 0.0, 1.25).0, "z"),
        ] {
            painter.line_segment([origin, end], Stroke::new(1.5, axis_color));
            painter.text(
                end,
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::monospace(12.0),
                ui.visuals().text_color(),
            );
        }
    }
}

fn height_color(t: f32, dark_mode: bool) -> Color32 {
    // Smooth Viridis-inspired blue -> teal -> yellow colormap
    let (r, g, b) = if t < 0.5 {
        let u = t * 2.0;
        (0.16 + u * (0.14 - 0.16), 0.22 + u * (0.64 - 0.22), 0.62)
    } else {
        let u = (t - 0.5) * 2.0;
        (
            0.14 + u * (0.95 - 0.14),
            0.64 + u * (0.84 - 0.64),
            0.62 + u * (0.20 - 0.62),
        )
    };
    let alpha = if dark_mode { 225 } else { 215 };
    Color32::from_rgba_unmultiplied(
        (r * 255.0).round() as u8,
        (g * 255.0).round() as u8,
        (b * 255.0).round() as u8,
        alpha,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface3d_samples_and_extracts_parameters() {
        let x = Expr("x".into(), vec![]);
        let y = Expr("y".into(), vec![]);
        let a = Expr("a".into(), vec![]);
        let z = Expr(
            "*".into(),
            vec![
                a,
                Expr(
                    "-".into(),
                    vec![
                        Expr("^".into(), vec![x, Expr("2".into(), vec![])]),
                        Expr("^".into(), vec![y, Expr("2".into(), vec![])]),
                    ],
                ),
            ],
        );
        let e = Expr(
            "plot3d".into(),
            vec![
                z,
                Expr(
                    "list".into(),
                    vec![
                        Expr("x".into(), vec![]),
                        Expr("-2".into(), vec![]),
                        Expr("2".into(), vec![]),
                    ],
                ),
                Expr(
                    "list".into(),
                    vec![
                        Expr("y".into(), vec![]),
                        Expr("-2".into(), vec![]),
                        Expr("2".into(), vec![]),
                    ],
                ),
            ],
        );
        let surf = Surface3D::new(&e).unwrap();
        assert_eq!(surf.params.len(), 1);
        assert!(surf.params.contains_key("a"));
        assert!(surf.mesh.z_max > surf.mesh.z_min);
    }
}
