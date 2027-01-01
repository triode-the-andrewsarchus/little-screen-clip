//! Use one lighting model for the cached spheres and live hover previews.
//! The live surface is a bounded vertex mesh, independent of display scale.
use super::Material;
use egui::{Color32, Mesh, Painter, Rect, Ui, Vec2, vec2};

pub(super) const RADIUS: f32 = 0.9;
pub(super) const TILES: u32 = 12;

pub(super) fn checker(x: u32, y: u32) -> u8 {
    if (x + y).is_multiple_of(2) { 61 } else { 76 }
}

#[derive(Clone, Copy)]
pub(in crate::file_manager) struct Light {
    direction: [f32; 3],
    halfway: [f32; 3],
}

fn unit([x, y, z]: [f32; 3]) -> [f32; 3] {
    let length = (x * x + y * y + z * z).sqrt();
    [x / length, y / length, z / length]
}

impl Default for Light {
    fn default() -> Self {
        Self::new([-0.45, 0.65, 0.61])
    }
}

impl Light {
    fn new(direction: [f32; 3]) -> Self {
        let direction = unit(direction);
        let [x, y, z] = direction;
        Self {
            direction,
            halfway: unit([x, y, z + 1.0]),
        }
    }

    pub(in crate::file_manager) fn hover(ui: &Ui, rect: Rect) -> Option<Self> {
        if !super::super::ui::preview_hovered(ui, rect) {
            return None;
        }
        let point = ui.ctx().pointer_hover_pos()?;
        let relative = (point - rect.center()) * 2.0 / rect.size().max(Vec2::splat(1.0));
        Some(Self::at(relative))
    }

    fn at(offset: Vec2) -> Self {
        // Project onto the front hemisphere, keeping the rim lit at the edges.
        let z = (1.0 - offset.length_sq()).max(0.08).sqrt();
        Self::new([offset.x, -offset.y, z])
    }

    pub(super) fn shade(self, material: &Material, normal: [f32; 3]) -> [f32; 3] {
        let cosine =
            |[x, y, z]: [f32; 3]| (x * normal[0] + y * normal[1] + z * normal[2]).clamp(0., 1.);
        let diffuse = cosine(self.direction);
        let gloss = if diffuse > 0.0 && material.specular != [0.; 3] {
            // Fade grazing highlights with incident light. Very broad lobes
            // (including Ns 0) spread their energy over more of the sphere.
            let power = material.shininess.max(1.);
            diffuse * cosine(self.halfway).powf(power) * (power / (power + 4.))
        } else {
            0.
        };
        std::array::from_fn(|i| {
            (material.diffuse[i] * (0.18 + 0.74 * diffuse) + material.specular[i] * gloss * 0.85)
                .clamp(0., 1.)
        })
    }

    pub(in crate::file_manager) fn paint(self, painter: &Painter, rect: Rect, material: &Material) {
        let mut mesh = Mesh::default();
        let tile = rect.size() / TILES as f32;
        for y in 0..TILES {
            for x in 0..TILES {
                mesh.add_colored_rect(
                    Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * tile, tile),
                    Color32::from_gray(checker(x, y)),
                );
            }
        }
        self.surface(&mut mesh, rect, material);
        painter.add(mesh);
    }

    fn surface(self, mesh: &mut Mesh, rect: Rect, material: &Material) {
        let rings = if rect.width() < 128. { 14 } else { 40 };
        let sectors = rings * 4;
        let start = mesh.vertices.len() as u32;
        mesh.reserve_vertices((1 + rings * sectors) as usize);
        mesh.reserve_triangles((2 * rings * sectors) as usize);
        let radius = RADIUS * rect.width() * 0.5;
        let color =
            |normal| super::tint(self.shade(material, normal)).gamma_multiply(material.opacity);
        mesh.colored_vertex(rect.center(), color([0., 0., 1.]));
        for ring in 1..=rings {
            let angle = std::f32::consts::FRAC_PI_2 * ring as f32 / rings as f32;
            let (r, z) = angle.sin_cos();
            let first = start + 1 + (ring - 1) * sectors;
            for i in 0..sectors {
                let p = Vec2::angled(std::f32::consts::TAU * i as f32 / sectors as f32) * r;
                mesh.colored_vertex(rect.center() + p * radius, color([p.x, -p.y, z]));
                let a = first + i;
                let b = first + (i + 1) % sectors;
                if ring == 1 {
                    mesh.add_triangle(start, a, b);
                } else {
                    mesh.add_triangle(a - sectors, a, b);
                    mesh.add_triangle(a - sectors, b, b - sectors);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glossy() -> Material {
        Material {
            name: "Lacquer".into(),
            diffuse: [0.1, 0.3, 0.4],
            specular: [0.75; 3],
            shininess: 120.,
            opacity: 0.5,
            optical_density: 1.4,
            textures: Vec::new(),
        }
    }

    #[test]
    fn pointer_moves_gloss_and_diffuse_lobes_in_screen_coordinates() {
        let mut m = glossy();
        let top_left = Light::at(vec2(-0.7, -0.7));
        let bottom_right = Light::at(vec2(0.7, 0.7));
        assert!(top_left.halfway[0] < 0. && top_left.halfway[1] > 0.);
        let spot = top_left.halfway;
        assert!(top_left.shade(&m, spot)[0] > bottom_right.shade(&m, spot)[0] + 0.45);
        m.specular = [0.; 3];
        let n = bottom_right.direction;
        assert!(bottom_right.shade(&m, n)[2] > top_left.shade(&m, n)[2] + 0.25);
    }

    #[test]
    fn broad_highlight_has_no_hard_edge_at_the_terminator() {
        let mut m = glossy();
        m.shininess = 0.;
        let light = Light::at(vec2(0.8, 0.));
        let grazing = light.shade(&m, [-0.5999, 0., 0.8001]);
        let dark = light.shade(&m, [-0.6001, 0., 0.7999]);
        assert!((grazing[0] - dark[0]).abs() < 0.001);
    }

    #[test]
    fn live_mesh_keeps_opacity_and_is_bounded_at_hidpi_sizes() {
        let m = glossy();
        for size in [42., 320., 4096.] {
            let mut mesh = Mesh::default();
            let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(size));
            Light::at(vec2(1., -1.)).surface(&mut mesh, rect, &m);
            assert!(mesh.is_valid());
            assert!(mesh.vertices.len() <= 6500);
            assert!(
                mesh.vertices
                    .iter()
                    .all(|v| { rect.contains(v.pos) && (127..=128).contains(&v.color.a()) })
            );
            let center = mesh.vertices.first().unwrap();
            assert_eq!(center.pos, rect.center());
            assert!(center.color.b() > center.color.r());
        }
    }
}
