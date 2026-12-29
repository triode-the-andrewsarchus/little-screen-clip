//! Orthographic, depth-tested triangles. Rendering to a transparent egui
//! texture keeps the cabinet usable on both GL and software-backed displays.
use super::super::geometry::Geometry;
use super::{Camera, Finish, V};
use egui::{Color32, ColorImage};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy)]
pub(super) struct CameraFrame {
    right: V,
    down: V,
    eye: V,
    focus: V,
    scale: f32,
    half: V,
}
impl CameraFrame {
    pub(super) fn new(camera: Camera, body: &Geometry, pixels: [usize; 2]) -> Self {
        let (s, c) = camera.yaw.sin_cos();
        let (t, u) = camera.tilt.sin_cos();
        let right = V::new(c, 0., s);
        let down = V::new(s * t, u, -c * t);
        let eye = V::new(s * u, -t, -c * u);
        let extent = V::new(body.width as f32, body.height as f32, body.depth as f32);
        let gap = camera.gap(body);
        let bounds = extent + V::new(2. * gap, 2. * gap, 3.25 * gap);
        let (w, h) = (pixels[0] as f32, pixels[1] as f32);
        let scale =
            0.88 * (w / right.abs().dot(&bounds)).min(h / down.abs().dot(&bounds)) * camera.zoom;
        Self {
            right,
            down,
            eye,
            scale,
            focus: extent * 0.5 - V::new(0., 0., 0.6 * gap),
            half: V::new(w * (0.5 + camera.pan[0]), h * (0.5 + camera.pan[1]), 0.),
        }
    }
    // Render a lathed part in its local (depth, height, inward) frame.
    pub(super) fn side(mut self, width: f32, right: bool) -> Self {
        if right {
            self.focus.x = width - self.focus.x;
            self.right.x *= -1.;
            self.down.x *= -1.;
            self.eye.x *= -1.;
        }
        for v in [
            &mut self.focus,
            &mut self.right,
            &mut self.down,
            &mut self.eye,
        ] {
            v.swap_rows(0, 2);
        }
        self
    }
    pub(super) fn project(&self, v: V) -> V {
        let v = v - self.focus;
        self.half + V::new(v.dot(&self.right), v.dot(&self.down), v.dot(&self.eye)) * self.scale
    }
    pub(super) fn normal(&self) -> V {
        self.eye
    }
}

#[derive(Clone, Copy)]
pub(super) struct Vertex {
    pub(super) pos: V,
    pub(super) attr: V,
}
#[derive(Clone, Copy)]
pub(super) enum Surface {
    Shaded,
    Wood { baffle: bool },
}

pub(super) struct Canvas<'a> {
    pub frame: CameraFrame,
    pub body: &'a Geometry,
    pub finish: Finish,
    pub pixels: ColorImage,
    depth: Vec<f32>,
    cancel: &'a AtomicBool,
    wood: V,
    pub side: bool,
}

impl<'a> Canvas<'a> {
    pub(super) fn new(
        body: &'a Geometry,
        camera: Camera,
        finish: Finish,
        size: [usize; 2],
        cancel: &'a AtomicBool,
    ) -> Self {
        Self {
            body,
            finish,
            frame: CameraFrame::new(camera, body, size),
            pixels: ColorImage::filled(size, Color32::TRANSPARENT),
            depth: vec![f32::NEG_INFINITY; size[0] * size[1]],
            cancel,
            wood: finish.wood(),
            side: false,
        }
    }
    pub(super) fn vertex(&self, position: V, attr: V) -> Vertex {
        Vertex {
            pos: self.frame.project(position),
            attr,
        }
    }
    pub(super) fn quad(&mut self, [a, b, c, d]: [Vertex; 4], surface: Surface) {
        self.triangle(a, b, c, surface);
        self.triangle(a, c, d, surface);
    }
    pub(super) fn triangle(&mut self, a: Vertex, b: Vertex, c: Vertex, surface: Surface) {
        let u = b.pos - a.pos;
        let v = c.pos - a.pos;
        let det = u.x * v.y - u.y * v.x;
        if det.abs() < 1e-5 || self.cancel.load(Ordering::Relaxed) {
            return;
        }
        let [w, h] = self.pixels.resolution();
        let min = a.pos.inf(&b.pos).inf(&c.pos);
        let max = a.pos.sup(&b.pos).sup(&c.pos);
        let x0 = min.x.floor().max(0.) as usize;
        let x1 = (max.x.ceil() as usize).min(w);
        let y0 = min.y.floor().max(0.) as usize;
        let y1 = (max.y.ceil() as usize).min(h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let du = b.attr - a.attr;
        let dv = c.attr - a.attr;
        // Evaluate barycentric coordinates in screen space. Orthographic
        // projection keeps this interpolation exact for coordinates and depth.
        let inv = det.recip();
        for y in y0..y1 {
            let dy = y as f32 + 0.5 - a.pos.y;
            for x in x0..x1 {
                let dx = x as f32 + 0.5 - a.pos.x;
                let bu = (dx * v.y - dy * v.x) * inv;
                let bv = (dy * u.x - dx * u.y) * inv;
                if bu < -1e-5 || bv < -1e-5 || bu + bv > 1.00001 {
                    continue;
                }
                let z = a.pos.z + u.z * bu + v.z * bv;
                let i = y * w + x;
                if z < self.depth[i] {
                    continue;
                }
                let attr = a.attr + du * bu + dv * bv;
                if let Some(rgb) = self.shade(attr, surface) {
                    self.depth[i] = z;
                    self.pixels.pixels_mut()[i] =
                        Color32::from_rgb(rgb.x as u8, rgb.y as u8, rgb.z as u8);
                }
            }
        }
    }
    fn shade(&self, attr: V, surface: Surface) -> Option<V> {
        let Surface::Wood { baffle } = surface else {
            return Some(attr);
        };
        if baffle
            && self.body.openings.iter().any(|a| {
                if self.side != self.body.side(*a) {
                    return false;
                }
                let x = (attr.x - a.center[0] as f32).abs();
                let y = (attr.y - a.center[1] as f32).abs();
                let r = a.cut[0] as f32 * 0.5;
                if a.slot {
                    x < r && y < a.cut[1] as f32 * 0.5
                } else {
                    x * x + y * y < r * r
                }
            })
        {
            return None;
        }
        let grain = if self.finish == Finish::Graphite {
            1.
        } else {
            grain(attr.x, attr.y)
        };
        Some(self.wood * (attr.z * grain))
    }
}

// Deterministic interleaved earlywood and latewood bands. A small tile avoids
// running trigonometric functions for every visible sample on every orbit.
fn grain(x: f32, y: f32) -> f32 {
    const W: usize = 512;
    static TILE: OnceLock<Vec<f32>> = OnceLock::new();
    let tile = TILE.get_or_init(|| {
        let mut noise = 17_u32;
        (0..W * W)
            .map(|i| {
                let (u, v) = ((i % W) as f32, (i / W) as f32);
                let a = v * std::f32::consts::TAU / W as f32;
                let r = u + 0.9 * a.sin() + 0.45 * (2. * a + u * 0.02).sin();
                let f = r * std::f32::consts::TAU / W as f32;
                noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
                let dust = noise as f32 / u32::MAX as f32 - 0.5;
                1. + 0.040 * (f * 8.).sin()
                    + 0.032 * (f * 35. + (f * 5.).sin()).cos()
                    + 0.025 * (f * 91.).sin()
                    + 0.065 * dust
            })
            .collect()
    });
    let col = ((x * 1.85) as i32 as usize) & (W - 1);
    let row = ((y * 0.9) as i32 as usize) & (W - 1);
    tile[row * W + col]
}
