//! Batch ray ribbons into a textured mesh. The egui fragment shader
//! interpolates the transverse profile and multiplies by additive vertex
//! color. One lookup per fragment, independent of the number of rays.
//! The same mesh works with the desktop GL and offscreen wgpu painters.
use super::*;
use egui::{Mesh, TextureHandle, epaint::Vertex, pos2};
use std::{cell::RefCell, rc::Rc};

pub(super) struct Glow {
    texture: TextureHandle,
    mesh: RefCell<Mesh>,
}

// Balance the sum of display colors for an equal-power white beam.
// The renderer retains its own linear color matching functions.
pub(super) fn balanced(nm: f64) -> Color32 {
    static GAINS: std::sync::OnceLock<[f32; 3]> = std::sync::OnceLock::new();
    let gains = GAINS.get_or_init(|| {
        let mut sums = [0.; 3];
        for band in spectrum::integration_bands() {
            let c = spectrum::wavelength_to_srgb(band.nm);
            for (sum, value) in sums.iter_mut().zip(c.to_array()) {
                *sum += value as f32;
            }
        }
        let min = sums.into_iter().fold(f32::MAX, f32::min);
        sums.map(|sum| min / sum)
    });
    let c = spectrum::wavelength_to_srgb(nm).to_array();
    let [r, g, b] = std::array::from_fn(|i| (c[i] as f32 * gains[i]).round() as u8);
    Color32::from_rgb(r, g, b)
}

fn profile() -> egui::ColorImage {
    let weights = (0..513)
        .map(|i| {
            let x = (i as f32 - 256.) / 256.;
            let gaussian = |radius: f32| (-(x / radius).powi(2)).exp();
            let v = 0.66 * gaussian(0.055) + 0.23 * gaussian(0.16) + 0.11 * gaussian(0.48);
            Color32::from_white_alpha((255. * v).round() as u8)
        })
        .collect();
    egui::ColorImage::new([513, 1], weights)
}

impl Glow {
    pub fn new(ui: &Ui) -> Rc<Self> {
        let id = ui.make_persistent_id("beam-profile");
        let texture = ui
            .data(|d| d.get_temp::<TextureHandle>(id))
            .unwrap_or_else(|| {
                let t =
                    ui.ctx()
                        .load_texture("Beam spread", profile(), egui::TextureOptions::LINEAR);
                ui.data_mut(|d| d.insert_temp(id, t.clone()));
                t
            });
        Rc::new(Self {
            mesh: RefCell::new(Mesh::with_texture(texture.id())),
            texture,
        })
    }

    fn strip(&self, a: Pos2, b: Pos2, radius: f32, color: Color32) {
        if a.distance_sq(b) < 1e-6 {
            return;
        }
        let d = (b - a).normalized().rot90() * radius;
        let mut mesh = self.mesh.borrow_mut();
        let i = mesh.vertices.len() as u32;
        for (pos, x) in [(a - d, 0.), (b - d, 0.), (a + d, 1.), (b + d, 1.)] {
            mesh.vertices.push(Vertex {
                pos,
                uv: pos2(x, 0.5),
                color,
            });
        }
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 2, i + 1, i + 3);
    }

    pub fn beam(&self, a: Pos2, b: Pos2, color: Color32, gain: f32, single: bool) {
        let ink = Color32::from_rgb_additive(color.r(), color.g(), color.b()).gamma_multiply(gain);
        self.strip(a, b, if single { 25. } else { 14. }, ink);
    }

    pub fn glass(&self, paint: &Painter, points: &[Pos2], kind: Kind) {
        if points.len() < 3 {
            return;
        }
        let mut mesh = Mesh::default();
        let bounds = Rect::from_points(points);
        let center = bounds.center();
        for &p in points {
            let x = (p.x - center.x) / bounds.width().max(1.);
            let y = (p.y - center.y) / bounds.height().max(1.);
            let v = (22. + 28. * (x - y) + 45. * (x + y).abs()).clamp(8., 76.) as u8;
            mesh.colored_vertex(p, Color32::from_rgba_unmultiplied(155, 189, 218, v));
        }
        let n = points.len() as u32;
        if kind == Thick {
            // Two opposite sag profiles in contour order.
            for i in 0..n / 2 - 1 {
                mesh.add_triangle(i, i + 1, n - 1 - i);
                mesh.add_triangle(i + 1, n - 2 - i, n - 1 - i);
            }
        } else {
            for i in 2..n {
                mesh.add_triangle(0, i - 1, i);
            }
        }
        paint.add(Shape::mesh(mesh));
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let normal = (b - a).normalized().rot90();
            let edge = Color32::from_rgb_additive(84, 104, 125)
                .gamma_multiply(0.25 + 0.55 * normal.y.abs());
            self.strip(a, b, 9., edge);
            paint.line_segment(
                [a + normal * 2., b + normal * 2.],
                (0.8, Color32::from_white_alpha(40)),
            );
        }
    }

    pub fn flush(&self, paint: &Painter) {
        let mesh = self.mesh.replace(Mesh::with_texture(self.texture.id()));
        if !mesh.vertices.is_empty() {
            paint.add(Shape::mesh(mesh));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dispersion {
    Off,
    Spectral,
    Capped,
}

// Keep calibrated photographic rays on the detector's RGB channels.
// Count launched rays per wavelength, including both sides of each fan.
pub(super) fn dispersion(project: &Project, glow: bool) -> Dispersion {
    if !project.rgb {
        return Dispersion::Off;
    }
    let scene = &project.scene;
    if spectrum::uses_spectral(scene) {
        return Dispersion::Spectral;
    }
    if !glow {
        return Dispersion::Off;
    }
    let count = project.count;
    let mut rays = 0;
    let mut glass = false;
    for p in scene.iter().filter(|p| !p.muted) {
        glass |= p.refractive();
        if p.kind == Source {
            rays += match p.emission {
                Emission::Photo => return Dispersion::Off,
                Emission::SingleRay => 1,
                _ => 2 * count + 1,
            };
        }
    }
    if !glass {
        Dispersion::Off
    } else if rays > 41 {
        Dispersion::Capped
    } else {
        Dispersion::Spectral
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectral_glow_respects_ray_budget_and_preserves_photo_channels() {
        use Dispersion::*;
        let mut p = Project::default();
        p.scene[1] = Part::new(Prism, 50.);
        assert_eq!(dispersion(&p, true), Off);
        p.scene[0].emission = Emission::Collimated;
        p.count = 20;
        assert_eq!(dispersion(&p, true), Spectral);
        let mut extra = Part::new(Source, 10.);
        extra.emission = Emission::SingleRay;
        p.scene.push(extra);
        assert_eq!(dispersion(&p, true), Capped);
        assert_eq!(dispersion(&p, false), Off);
        p.rgb = false;
        assert_eq!(dispersion(&p, true), Off);
        p.rgb = true;
        p.scene[0].light.spectral = true;
        assert_eq!(dispersion(&p, true), Spectral);
        p.scene[0].muted = true;
        assert_eq!(dispersion(&p, true), Spectral);
        p.scene[1].muted = true;
        assert_eq!(dispersion(&p, true), Off);
    }
}
