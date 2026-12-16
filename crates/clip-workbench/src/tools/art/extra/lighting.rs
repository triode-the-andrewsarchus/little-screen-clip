//! Orthographic shading reference with a directional key and a broad rim.
//! Surface normals are analytic and the contact shadow is illustrative, with no model weights.
use super::*;
use crate::tools::view::value_slider;
use egui::{Context, Rect, Sense, TextureHandle, pos2};
use image::{Rgba, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, PartialEq)]
struct Scene {
    azimuth: f32,
    elevation: f32,
    ambient: f32,
    key: f32,
    rim: f32,
    gloss: f32,
    color: usize,
    surface: usize,
    shape: usize,
}
impl Default for Scene {
    fn default() -> Self {
        Self {
            azimuth: -52.,
            elevation: 38.,
            ambient: 0.08,
            key: 1.1,
            rim: 0.35,
            gloss: 0.38,
            color: 0,
            surface: 0,
            shape: 0,
        }
    }
}
type Vector = [f32; 3];
fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normalize(a: Vector) -> Vector {
    let norm = dot(a, a).sqrt().max(1e-6);
    a.map(|v| v / norm)
}
fn normal(shape: usize, x: f32, y: f32) -> Option<Vector> {
    match shape {
        0 => {
            let z = 1. - x * x - y * y;
            (z >= 0.).then(|| [x, y, z.sqrt()])
        }
        1 => {
            if x.abs() > 0.8 {
                return None;
            }
            let z = (1. - (x / 0.8).powi(2)).sqrt();
            if (y - 0.74).abs() < 0.22 * z {
                Some([0., 0.9615, 0.2747])
            } else if (-0.74 - 0.22 * z..=0.74).contains(&y) {
                Some([x / 0.8, -0.2747 * z, 0.9615 * z])
            } else {
                None
            }
        }
        _ => {
            if x.abs() > 0.95 {
                return None;
            }
            let top = 0.98 - 0.33 * x.abs();
            let mid = 0.353 + 0.33 * x.abs();
            if y > top || y < mid - 1.33 {
                None
            } else if y > mid {
                Some([0., 0.884, 0.468])
            } else {
                Some([if x < 0. { -0.707 } else { 0.707 }, -0.331, 0.625])
            }
        }
    }
}
struct Lights {
    light: Vector,
    half: Vector,
    key: Vector,
    surface: Vector,
    ambient: f32,
    gloss: f32,
    rim: f32,
}
impl Lights {
    fn new(s: &Scene) -> Self {
        let (x, z) = s.azimuth.to_radians().sin_cos();
        let (y, flat) = s.elevation.to_radians().sin_cos();
        let light = [x * flat, y, z * flat];
        let key = [
            [1., 0.97, 0.92],
            [1., 0.52, 0.23],
            [0.38, 0.63, 1.],
            [1., 0.20, 0.43],
        ][s.color];
        let surface = [[0.58; 3], [0.70, 0.33, 0.16], [0.07, 0.25, 0.4], [0.055; 3]][s.surface];
        Self {
            light,
            half: normalize([light[0], light[1], light[2] + 1.]),
            surface,
            key: key.map(|v| v * s.key),
            ambient: s.ambient,
            gloss: s.gloss,
            rim: s.rim,
        }
    }
    fn shade(&self, n: Vector) -> Vector {
        let diffuse = dot(self.light, n).max(0.);
        let spec = dot(self.half, n).max(0.).powf(8. + self.gloss * 190.) * self.gloss * diffuse;
        let edge = dot(n, [0.82, 0.33, -0.47]).max(0.) * self.rim;
        std::array::from_fn(|i| {
            self.surface[i] * (self.ambient * (1. + 0.55 * n[1]) + self.key[i] * diffuse)
                + spec * self.key[i]
                + [0.50, 0.74, 1.][i] * edge
        })
    }
}
impl Scene {
    fn render(&self, size: u32, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        let lighting = Lights::new(self);
        let mut img = RgbaImage::new(size, size);
        for (j, row) in img.rows_mut().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let y = 1.27 - 2.54 * (j as f32 + 0.5) / size as f32;
            for (i, p) in row.enumerate() {
                let x = 2.54 * (i as f32 + 0.5) / size as f32 - 1.27;
                let rgb = if let Some(n) = normal(self.shape, x, y) {
                    lighting.shade(n)
                } else {
                    let ambient = (0.065 + 0.018 * y) * (0.6 + self.ambient * 2.);
                    let shadow = (-5. * x * x - 95. * (y + 0.99).powi(2)).exp() * 0.82;
                    [ambient * (1. - shadow); 3]
                };
                let [r, g, b] = color::bytes(color::encode(rgb));
                *p = Rgba([r, g, b, 255]);
            }
        }
        Ok(img)
    }
}
#[derive(Clone)]
struct Request(Scene, Context);
impl PartialEq for Request {
    fn eq(&self, rhs: &Self) -> bool {
        self.0 == rhs.0
    }
}
fn preview(req: Request, cancel: &AtomicBool) -> Result<TextureHandle, String> {
    Ok(super::super::palette::artwork::texture(
        &req.1,
        &req.0.render(512, cancel)?,
    ))
}
#[derive(Default)]
pub(super) struct Studio {
    scene: Scene,
    preview: Cache<Request, TextureHandle>,
    undo: Undoer<Scene>,
}
impl Studio {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, files: &mut Files) {
        ui.horizontal_wrapped(|ui| {
            choices(ui, &mut self.scene.shape, &["Sphere", "Cylinder", "Cube"]);
            ui.separator();
            for (name, az, el) in [
                ("Front", 0., 0.),
                ("Side", 90., 15.),
                ("Above", -20., 78.),
                ("Back", -135., 22.),
            ] {
                if ui.button(name).clicked() {
                    self.scene.azimuth = az;
                    self.scene.elevation = el;
                }
            }
            history(ui, &mut self.undo, &mut self.scene);
            if ui.button("Reset").clicked() {
                self.scene = Scene::default();
            }
        });
        ui.separator();
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            let side = ui.available_width().min((height - 100.).max(200.));
            let (area, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::click_and_drag());
            let response = response
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text("Drag to move the light · double-click to reset its direction");
            let rect = Rect::from_center_size(area.center(), vec2(side, side));
            if response.double_clicked() {
                let default = Scene::default();
                self.scene.azimuth = default.azimuth;
                self.scene.elevation = default.elevation;
            }
            if response.dragged() {
                let delta = response.drag_delta() / side;
                self.scene.azimuth =
                    (self.scene.azimuth + delta.x * 280. + 180.).rem_euclid(360.) - 180.;
                self.scene.elevation = (self.scene.elevation - delta.y * 160.).clamp(-90., 90.);
            }
            let key = Request(self.scene.clone(), ui.ctx().clone());
            if let Some(texture) = self
                .preview
                .get(ui, false, key, preview)
                .cloned()
                .or_else(|| self.preview.updating().map(|(_, t)| t.clone()))
            {
                ui.painter().image(
                    texture.id(),
                    rect,
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            ui.weak("Drag across the subject to move the key light");
            let ui = &mut cols[1];
            let s = &mut self.scene;
            ui.heading("Key light");
            ui.horizontal_wrapped(|ui| {
                choices(ui, &mut s.color, &["Neutral", "Amber", "Blue", "Rose"])
            });
            ui.spacing_mut().slider_width = (ui.available_width() - 200.).clamp(95., 410.);
            egui::Grid::new("lighting_levels").show(ui, |ui| {
                let d = Scene::default();
                for (label, control, default, range, suffix) in [
                    ("Azimuth", &mut s.azimuth, d.azimuth, -180.0..=180., "°"),
                    ("Elevation", &mut s.elevation, d.elevation, -90.0..=90., "°"),
                    ("Intensity", &mut s.key, d.key, 0.0..=2.5, ""),
                    ("Ambient fill", &mut s.ambient, d.ambient, 0.0..=0.65, ""),
                    ("Cool rim", &mut s.rim, d.rim, 0.0..=1.0, ""),
                ] {
                    ui.label(label);
                    value_slider(ui, "−888.8°", control, default, |val| {
                        egui::Slider::new(val, range).suffix(suffix)
                    });
                    ui.end_row();
                }
            });
            ui.separator();
            ui.heading("Material");
            ui.horizontal_wrapped(|ui| {
                choices(
                    ui,
                    &mut s.surface,
                    &["Plaster", "Clay", "Slate", "Charcoal"],
                )
            });
            ui.horizontal(|ui| {
                ui.label("Gloss");
                value_slider(ui, "8.88", &mut s.gloss, Scene::default().gloss, |val| {
                    egui::Slider::new(val, 0.0..=1.)
                });
            });
            ui.separator();
            let snapshot = s.clone();
            files.png_export(ui, "lighting.png", move |cancel| {
                snapshot.render(1536, cancel)
            });
            ui.weak("1536 × 1536 px · diffuse and specular reference");
        });
    }
}
#[test]
fn front_light_reaches_the_center() {
    let s = Scene {
        azimuth: 0.,
        elevation: 0.,
        ambient: 0.,
        rim: 0.,
        ..Default::default()
    };
    let light = Lights::new(&s);
    assert!(light.shade(normal(0, 0., 0.).unwrap())[0] > 0.5);
    assert_eq!(light.shade([1., 0., 0.]), [0.; 3]);
    assert!(normal(0, 1., 1.).is_none());
}
