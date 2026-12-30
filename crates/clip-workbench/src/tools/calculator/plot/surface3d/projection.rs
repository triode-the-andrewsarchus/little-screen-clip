//! Orthographic surface projection. The camera fits a normalized bounding
//! box, so changes in height do not crop the surface or move the axes.
use super::Mesh;
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Response, Stroke, Ui, vec2};

const HALF_HEIGHT: f32 = 0.72;

#[derive(Clone)]
pub(super) struct View {
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            yaw: 0.65,
            pitch: 0.74,
            zoom: 1.,
        }
    }
}

impl View {
    pub(super) fn interact(&mut self, ui: &Ui, response: &Response) {
        if response.dragged() {
            let d = response.drag_delta();
            self.yaw += d.x * 0.008;
            self.pitch = (self.pitch + d.y * 0.008).clamp(-1.45, 1.45);
        }
        if response.hovered() {
            // A Wayland wheel may only send a delta on the start event.
            // Consume the smoothed motion too, or the tape scrolls underneath.
            let scroll = clip_ui::ui_ext::wheel_delta_including_start(ui.ctx()).y;
            ui.input_mut(|input| input.smooth_scroll_delta.y = 0.);
            self.zoom = (self.zoom * (scroll * 0.002).exp()).clamp(0.4, 3.0);
        }
    }

    pub(super) fn paint(&self, ui: &Ui, rect: Rect, mesh: Option<&Mesh>) {
        let painter = ui.painter().with_clip_rect(rect);
        let visuals = ui.visuals();
        painter.rect_filled(rect, 4., visuals.extreme_bg_color);
        let camera = Camera::new(self, rect);
        let ink = visuals.text_color();
        camera.axes(&painter, ink);
        if let Some(mesh) = mesh {
            painter.add(camera.triangles(mesh, visuals.dark_mode));
        }
        painter.rect_stroke(
            rect,
            4.,
            visuals.widgets.noninteractive.bg_stroke,
            egui::StrokeKind::Inside,
        );
    }
}

struct Camera {
    center: Pos2,
    scale: f32,
    sy: f32,
    cy: f32,
    sp: f32,
    cp: f32,
}

#[derive(Clone, Copy)]
struct Vertex {
    point: Pos2,
    depth: f32,
    height: f32,
}

impl Camera {
    fn new(view: &View, rect: Rect) -> Self {
        let (sy, cy) = view.yaw.sin_cos();
        let (sp, cp) = view.pitch.sin_cos();
        let half_w = sy.abs() + cy.abs();
        let half_h = half_w * sp.abs() + HALF_HEIGHT * cp;
        let inner = rect.shrink(28.);
        let scale = 0.5
            * view.zoom
            * (inner.width() / half_w)
                .min(inner.height() / half_h)
                .max(1.);
        Self {
            center: rect.center(),
            scale,
            sy,
            cy,
            sp,
            cp,
        }
    }

    fn project(&self, x: f32, y: f32, height: f32) -> Vertex {
        let z = (2. * height - 1.) * HALF_HEIGHT;
        let rx = x * self.cy - y * self.sy;
        let ry = x * self.sy + y * self.cy;
        let point = self.center + self.scale * vec2(rx, ry * self.sp - z * self.cp);
        Vertex {
            point,
            depth: ry * self.cp + z * self.sp,
            height,
        }
    }

    fn axes(&self, painter: &Painter, ink: Color32) {
        let frame = Stroke::new(1., ink.gamma_multiply(0.48));
        let grid = Stroke::new(1., ink.gamma_multiply(0.13));
        let floor = if self.sp >= 0. { 0. } else { 1. };
        let base = |x, y| self.project(x, y, floor).point;
        for k in -4_i32..=4 {
            let f = k as f32 / 4.;
            let stroke = if k.abs() == 4 { frame } else { grid };
            painter.line_segment([base(-1., f), base(1., f)], stroke);
            painter.line_segment([base(f, -1.), base(f, 1.)], stroke);
        }
        let (left_x, left_y) = (-self.cy.signum(), self.sy.signum());
        let top = self.project(left_x, left_y, 1. - floor).point;
        painter.line_segment([base(left_x, left_y), top], frame);
        let left = top - vec2(11., 0.);
        // Offset each label along its edge's outward normal, even in a
        // near-vertical view where both edges can run almost horizontally.
        let outward = 13. * self.sp.signum();
        let nx = vec2(-self.sy * self.sp, self.cy).normalized() * self.cy.signum();
        let ny = vec2(self.cy * self.sp, self.sy).normalized() * self.sy.signum();
        for (pos, name) in [
            (base(0., self.cy.signum()) + nx * outward, "x"),
            (base(self.sy.signum(), 0.) + ny * outward, "y"),
            (left, "z"),
        ] {
            painter.text(
                pos,
                Align2::CENTER_CENTER,
                name,
                FontId::monospace(14.),
                ink,
            );
        }
    }

    fn triangles(&self, mesh: &Mesh, dark: bool) -> egui::Mesh {
        let stride = mesh.n + 1;
        let mut geometry = egui::Mesh::default();
        geometry.reserve_vertices(mesh.zs.len());
        geometry.reserve_triangles(2 * mesh.n * mesh.n);
        let position = |i: usize| (i as f32 / mesh.n as f32) * 2. - 1.;
        let mut vertices = Vec::with_capacity(mesh.zs.len());
        for (k, z) in mesh.zs.iter().enumerate() {
            let v = self.project(
                position(k % stride),
                position(k / stride),
                z.map_or(0.5, |z| mesh.fraction(z)),
            );
            geometry.colored_vertex(v.point, height_color(v.height, dark));
            vertices.push(v);
        }

        // Each triangle is convex at every viewing angle, including at a
        // silhouette where the four projected corners of a cell can fold.
        let mut faces = Vec::with_capacity(mesh.n * mesh.n * 2);
        for j in 0..mesh.n {
            for i in 0..mesh.n {
                let a = j * stride + i;
                let b = a + 1;
                let c = b + stride;
                let d = a + stride;
                for ids in [[a, b, c], [a, c, d]] {
                    if ids.iter().all(|&k| mesh.zs[k].is_some()) {
                        let depth = ids.map(|k| vertices[k].depth).iter().sum::<f32>();
                        faces.push((depth, ids));
                    }
                }
            }
        }
        faces.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (_, [a, b, c]) in faces {
            geometry.add_triangle(a as u32, b as u32, c as u32);
            contour(&mut geometry, [vertices[a], vertices[b], vertices[c]]);
        }
        geometry
    }
}

// Interpolate constant-height lines on each face. Independent short strips
// avoid sharp stroke joins. Adding them in depth order keeps hidden lines hidden.
fn contour(geometry: &mut egui::Mesh, [a, b, c]: [Vertex; 3]) {
    let min = a.height.min(b.height).min(c.height);
    let max = a.height.max(b.height).max(c.height);
    for step in ((min * 12.).floor() as u8 + 1)..=(max * 12.).floor() as u8 {
        let h = f32::from(step) / 12.;
        let mut edges = [(a, b), (b, c), (c, a)]
            .into_iter()
            .filter(|(a, b)| (a.height < h) != (b.height < h))
            .map(|(a, b)| {
                a.point
                    .lerp(b.point, (h - a.height) / (b.height - a.height))
            });
        let (Some(p), Some(q)) = (edges.next(), edges.next()) else {
            continue;
        };
        let side = (p - q).normalized().rot90() * 0.48;
        let i = geometry.vertices.len() as u32;
        let color = Color32::from_black_alpha(72);
        for point in [p - side, p + side, q + side, q - side] {
            geometry.colored_vertex(point, color);
        }
        geometry.add_triangle(i, i + 1, i + 2);
        geometry.add_triangle(i, i + 2, i + 3);
    }
}

fn height_color(t: f32, dark: bool) -> Color32 {
    let low = if dark {
        Color32::from_rgb(75, 83, 192)
    } else {
        Color32::from_rgb(54, 58, 158)
    };
    let mid = if dark {
        Color32::from_rgb(28, 181, 169)
    } else {
        Color32::from_rgb(19, 153, 153)
    };
    let high = Color32::from_rgb(245, 208, 72);
    if t < 0.5 {
        low.lerp_to_gamma(mid, t * 2.)
    } else {
        mid.lerp_to_gamma(high, t * 2. - 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::calculator::expression::parse;
    use std::{f64::consts::PI, sync::atomic::AtomicBool};

    #[test]
    fn surface_consumes_first_and_subsequent_wheel_steps_only_while_hovered() {
        use clip_ui::test_support::{run_ui, scroll};
        use egui::{Event, RawInput, Sense, TouchPhase, pos2};

        let ctx = egui::Context::default();
        let mut view = View::default();
        let mut frame = |events| {
            let mut offset = 0.;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500., 340.))),
                events,
                ..Default::default()
            };
            let _ = run_ui(&ctx, input, |ui| {
                let tape = egui::ScrollArea::vertical().show(ui, |ui| {
                    let (_, response) =
                        ui.allocate_exact_size(vec2(400., 210.), Sense::click_and_drag());
                    view.interact(ui, &response);
                    ui.add_space(900.);
                });
                offset = tape.state.clamped_offset().y;
            });
            (view.zoom, offset)
        };
        let step = scroll(vec2(0., -100.));
        let mut start = step.clone();
        if let Event::MouseWheel { phase, .. } = &mut start {
            *phase = TouchPhase::Start;
        }

        frame(vec![Event::PointerMoved(pos2(250., 140.))]);
        let (zoom, offset) = frame(vec![start]);
        assert!((zoom - (-0.2_f32).exp()).abs() < 1e-5);
        assert_eq!(offset, 0.);
        let (zoom, offset) = frame(vec![step.clone()]);
        assert!((zoom - (-0.4_f32).exp()).abs() < 1e-5);
        assert_eq!(offset, 0.);
        let (unchanged, scrolled) = frame(vec![Event::PointerMoved(pos2(250., 285.)), step]);
        assert_eq!(unchanged, zoom);
        assert!(scrolled > 0.);
    }

    #[test]
    fn fitted_surface_and_contours_stay_inside_the_plot_during_orbit() {
        let n = super::super::SETTLED_GRID;
        let mesh = Mesh::sample(
            &parse("sin(x)*cos(y)").unwrap(),
            [-PI, PI],
            [-PI, PI],
            n,
            &AtomicBool::new(false),
        )
        .unwrap();
        for size in [vec2(800., 480.), vec2(260., 300.)] {
            let rect = Rect::from_min_size(egui::pos2(30., 100.), size);
            for (yaw, pitch) in [(0., 0.), (0.65, 0.56), (1.86, 1.45), (-1., -1.45)] {
                let camera = Camera::new(
                    &View {
                        yaw,
                        pitch,
                        zoom: 1.,
                    },
                    rect,
                );
                let geometry = camera.triangles(&mesh, true);
                assert!(geometry.is_valid());
                assert!(geometry.vertices.iter().all(|v| rect.contains(v.pos)));
                let faces = geometry
                    .indices
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .filter(|tri| tri.iter().all(|&i| (i as usize) < mesh.zs.len()))
                    .count();
                assert_eq!(faces, 2 * n * n);
                assert!(geometry.indices.len() > faces * 3, "missing contours");
            }
        }
    }

    #[test]
    fn flat_surface_has_no_contours_and_does_not_bridge_missing_samples() {
        let camera = Camera::new(
            &View::default(),
            Rect::from_min_size(Pos2::ZERO, vec2(400., 300.)),
        );
        let mut plane = Mesh::sample(
            &parse("1").unwrap(),
            [-1., 1.],
            [-1., 1.],
            2,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(camera.triangles(&plane, false).indices.len(), 8 * 3);
        plane.zs[4] = None;
        let mesh = camera.triangles(&plane, false);
        assert_eq!(mesh.indices.len(), 2 * 3);
        assert!(!mesh.indices.contains(&4));
    }
}
