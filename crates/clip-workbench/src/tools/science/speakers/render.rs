//! Physical panels, through-holes, turned drivers and open ducts, all in mm.
//! X is right, Y is down, and Z increases from the front face into the box.
mod hardware;
mod panels;
mod raster;
use super::{design::Shape, geometry::Geometry};
use egui::ColorImage;
use nalgebra::Vector3;
use raster::{Canvas, Surface};
use std::sync::atomic::{AtomicBool, Ordering};
type V = Vector3<f32>;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Finish {
    #[default]
    Walnut,
    Birch,
    Graphite,
}
impl Finish {
    fn wood(self) -> V {
        match self {
            Self::Walnut => V::new(159., 105., 74.),
            Self::Birch => V::new(226., 188., 136.),
            Self::Graphite => V::new(95., 98., 100.),
        }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub tilt: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub explode: f32,
    pub open: bool,
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.52,
            tilt: 0.27,
            zoom: 1.,
            pan: [0., 0.],
            explode: 0.,
            open: false,
        }
    }
}
impl Camera {
    fn gap(self, g: &Geometry) -> f32 {
        self.explode * g.width.min(g.height) as f32 * 0.29
    }
    pub fn reset(&mut self, open: bool) {
        *self = Self {
            open,
            yaw: if open { 1.13 } else { 0.52 },
            tilt: if open { 0.36 } else { 0.27 },
            ..Self::default()
        };
    }
}

pub fn render(
    body: &Geometry,
    camera: Camera,
    finish: Finish,
    size: [usize; 2],
    cancel: &AtomicBool,
) -> Result<ColorImage, String> {
    let mut canvas = Canvas::new(body, camera, finish, size, cancel);
    let gap = camera.gap(body);
    canvas.cabinet(gap, camera.open);
    for &opening in &body.openings {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        if body.side(opening) {
            let frame = canvas.frame;
            for right in [false, true] {
                canvas.frame = frame.side(body.width as f32, right);
                canvas.part(opening, gap);
            }
            canvas.frame = frame;
        } else {
            canvas.part(opening, gap);
        }
    }
    Ok(canvas.pixels)
}

impl Canvas<'_> {
    fn cabinet(&mut self, gap: f32, cut: bool) {
        let g = self.body;
        let (w, h, d, t) = (
            g.width as f32,
            g.height as f32,
            g.depth as f32,
            g.wall as f32,
        );
        self.dividers();
        for rib in &g.ribs {
            self.plank(rib, g.brace_z as f32, t, false);
        }
        if g.shape == Shape::Hexagon {
            return self.hexagon(gap, cut);
        }
        self.board(V::new(0., 0., -gap), V::new(w, h, t), true, 2);
        let view = self.frame.normal();
        let visible = |axis: f32, far: bool| !cut || far != (axis > 0.);
        let mut sides = Vec::new();
        let mut ends = Vec::new();
        for far in [false, true] {
            if visible(view.x, far) {
                sides.push(if far { w - t + gap } else { -gap });
            }
            if visible(view.y, far) {
                ends.push(if far { (h - t, gap) } else { (0., -gap) });
            }
        }
        if g.shape != Shape::Rectangle {
            return self.wedge(gap, &sides, &ends);
        }

        self.board(V::new(0., 0., d - t + gap), V::new(w, h, t), false, 2);
        self.side = true;
        for x in sides {
            self.board(V::new(x, 0., t), V::new(t, h, d - 2. * t), g.opposed, 0);
        }
        for (y, offset) in ends {
            self.board(
                V::new(t, y + offset, t),
                V::new(w - 2. * t, t, d - 2. * t),
                false,
                1,
            );
        }
    }

    /// Each plank has two broad faces and four end/edge faces. A narrow
    /// highlight along the perimeter makes the joint visible when assembled.
    fn board(&mut self, min: V, size: V, baffle: bool, normal: usize) {
        let light = V::new(-0.45, -0.75, -0.48);
        let view = self.frame.normal();
        for i in 0..3 {
            let sign = if view[i] > 0. { 1. } else { -1. };
            let mut origin = min;
            if sign > 0. {
                origin[i] += size[i];
            }
            let (u, v) = match i {
                0 => (2, 1),
                1 => (0, 2),
                _ => (0, 1),
            };
            let mut du = V::zeros();
            let mut dv = V::zeros();
            du[u] = size[u];
            dv[v] = size[v];
            let internal = (origin[i]
                - [self.body.width, self.body.height, self.body.depth][i] as f32 * 0.5)
                * sign
                < 0.;
            let ambient = if internal { 0.72 } else { 1. };
            let shade = ambient * (0.66 + 0.44 * (light[i] * sign).max(0.) + 0.12 * view[i].abs());
            let cut = baffle && i == normal;
            let edge = if normal == i { 1. } else { 1.09 };
            let verts = [origin, origin + du, origin + du + dv, origin + dv].map(|p| {
                let attr = V::new(p[u], p[v], shade * edge);
                self.vertex(p, attr)
            });
            self.quad(verts, Surface::Wood { baffle: cut });
            if normal == i {
                self.seams(origin, du, dv, shade);
            }
        }
    }
    fn seams(&mut self, o: V, u: V, v: V, shade: f32) {
        let lift = self.frame.normal() * 0.04;
        let ink = self.finish.wood() * shade;
        for (a, w, h, k) in [
            (o, u, v, 1.35),
            (o, v, u, 1.18),
            (o + u, v, -u, 0.49),
            (o + v, u, -v, 0.48),
        ] {
            if h.norm() < 3. {
                continue;
            }
            let inset = h.normalize() * 1.25;
            self.quad(
                [a, a + w, a + w + inset, a + inset].map(|p| self.vertex(p + lift, ink * k)),
                Surface::Shaded,
            );
        }
    }
}
