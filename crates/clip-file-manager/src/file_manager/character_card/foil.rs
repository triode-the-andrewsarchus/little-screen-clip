//! A small projected mesh puts the artwork and the moving reflection in the
//! same plane. This never changes, uploads or copies source pixels on hover.
use super::elided;
use egui::{
    Align2, Color32, FontId, Id, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle, Ui, Vec2,
    epaint::{TextShape, Vertex},
    pos2, vec2,
};

pub(super) const ASPECT: f32 = 5.0 / 7.0;
const GOLD: Color32 = Color32::from_rgb(235, 206, 142);
const INK: Color32 = Color32::from_rgb(20, 24, 41);

pub(super) fn tilt(ui: &Ui, rect: Rect, id: Id) -> Vec2 {
    let offset = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|p| rect.contains(*p))
        .map_or(Vec2::ZERO, |p| (p - rect.center()) * 2.0 / rect.size());
    let smooth = |id, target| ui.ctx().animate_value_with_time(id, target, 0.085);
    vec2(
        smooth(id.with("yaw"), offset.x),
        smooth(id.with("pitch"), offset.y),
    )
}

struct Plane {
    rect: Rect,
    right: [f32; 3],
    down: [f32; 3],
}

impl Plane {
    fn new(rect: Rect, tilt: Vec2) -> Self {
        let (sy, cy) = (tilt.x * 0.38).sin_cos();
        let (sx, cx) = (tilt.y * 0.29).sin_cos();
        Self {
            rect,
            right: [cy, 0.0, -sy],
            down: [-sy * sx, cx, -cy * sx],
        }
    }
    fn at(&self, u: f32, v: f32) -> Pos2 {
        let xy = vec2(u - 0.5, v - 0.5) * self.rect.size();
        let axis = |i: usize| self.right[i] * xy.x + self.down[i] * xy.y;
        let perspective = 1.0 / (1.0 - axis(2) / (self.rect.height() * 2.5));
        self.rect.center() + vec2(axis(0), axis(1)) * perspective
    }
    fn rim(&self, inset: f32) -> Vec<Pos2> {
        let (l, t) = (inset, inset * ASPECT);
        let (r, b) = (1.0 - l, 1.0 - t);
        let (dx, dy) = (0.055, 0.055 * ASPECT);
        [
            (l + dx, t),
            (r - dx, t),
            (r, t + dy),
            (r, b - dy),
            (r - dx, b),
            (l + dx, b),
            (l, b - dy),
            (l, t + dy),
        ]
        .map(|(u, v)| self.at(u, v))
        .to_vec()
    }
}

pub(super) fn paint(p: &Painter, rect: Rect, texture: &TextureHandle, name: &str, tilt: Vec2) {
    if !rect.is_positive() {
        return;
    }
    let plane = Plane::new(rect, tilt);
    let h = rect.height();
    let width = (h * 0.006).max(1.0);
    let outer = plane.rim(0.0);
    let offset = vec2(0.018 - tilt.x * 0.024, 0.029 - tilt.y * 0.024) * h;
    p.add(Shape::convex_polygon(
        outer.iter().map(|&point| point + offset).collect(),
        Color32::from_black_alpha(85),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(outer, INK, Stroke::new(width, GOLD)));
    p.add(Shape::closed_line(
        plane.rim(0.023),
        Stroke::new((width * 0.5).max(0.65), Color32::from_rgb(139, 201, 211)),
    ));
    let label = h >= 145.0;
    let end = if label { 0.856 } else { 0.95 };
    art(p, &plane, texture, end);
    reflection(p, &plane, tilt);
    for x in [0.052, 0.948] {
        for y in [0.04, end] {
            let points = [
                (0., -0.026),
                (0.009, -0.006),
                (0.028, 0.),
                (0.009, 0.006),
                (0., 0.026),
                (-0.009, 0.006),
                (-0.028, 0.),
                (-0.009, -0.006),
            ];
            // Four separate facets keep each sparkle convex during projection.
            for i in (0..8).step_by(2) {
                let point = |j: usize| plane.at(x + points[j % 8].0, y + points[j % 8].1);
                p.add(Shape::convex_polygon(
                    vec![point(i + 7), point(i), point(i + 1)],
                    GOLD,
                    Stroke::NONE,
                ));
            }
            p.circle_filled(plane.at(x, y), width * 1.4, GOLD);
        }
    }
    if label {
        let color = Color32::from_rgb(255, 233, 186);
        let galley = elided(
            p,
            name,
            FontId::proportional((h * 0.054).clamp(12.0, 25.0)),
            color,
            rect.width() * 0.78,
        );
        let center = plane.at(0.5, 0.911);
        let angle = (plane.at(1., 0.911) - plane.at(0., 0.911)).angle();
        let text = TextShape::new(center - galley.size() * 0.5, galley, color)
            .with_angle_and_anchor(angle, Align2::CENTER_CENTER);
        p.add(Shape::Text(text));
    }
}

fn art(p: &Painter, plane: &Plane, texture: &TextureHandle, end: f32) {
    let frame = Rect::from_min_max(pos2(0.05, 0.04), pos2(0.95, end));
    let pixels = texture.resolution_vec2();
    let aspect = frame.aspect_ratio() * ASPECT / pixels.x * pixels.y;
    let visible = vec2(aspect.min(1.0), aspect.recip().min(1.0));
    let uv = Rect::from_min_size(
        vec2((1.0 - visible.x) * 0.5, (1.0 - visible.y) * 0.3).to_pos2(),
        visible,
    );
    let mut mesh = Mesh::with_texture(texture.id());
    grid(5, 7, |u, v| {
        let in_frame = frame.min + frame.size() * vec2(u, v);
        mesh.vertices.push(Vertex {
            pos: plane.at(in_frame.x, in_frame.y),
            uv: uv.min + uv.size() * vec2(u, v),
            color: Color32::WHITE,
        });
    });
    triangles(&mut mesh, 5, 7);
    p.add(Shape::mesh(mesh));
    let corners = [
        plane.at(0.05, 0.04),
        plane.at(0.95, 0.04),
        plane.at(0.95, end),
        plane.at(0.05, end),
    ];
    p.add(Shape::closed_line(corners.to_vec(), Stroke::new(1., GOLD)));
}

fn reflection(p: &Painter, plane: &Plane, tilt: Vec2) {
    let mut mesh = Mesh::default();
    let size = if plane.rect.height() > 128.0 { 18 } else { 6 };
    let bands = [
        [135, 224, 255],
        [195, 171, 255],
        [255, 194, 191],
        [255, 243, 157],
        [131, 255, 209],
    ];
    grid(size, size, |u, v| {
        let d = u + v * 0.62 - (0.47 + tilt.x * 0.43 + tilt.y * 0.32);
        let light = (1.0 - d.abs() * 3.6).max(0.0);
        let rim = (1.0 - u.min(1.0 - u).min(v.min(1.0 - v)) * 12.).max(0.0);
        let [r, g, b] = bands[((d * 8.0 + 25.0) as usize) % bands.len()];
        let opacity = (light * light * 63. + rim * light * 74. + rim * 22.) as u8;
        mesh.colored_vertex(
            plane.at(0.03 + 0.94 * u, 0.025 + 0.95 * v),
            Color32::from_rgba_unmultiplied(r, g, b, opacity),
        );
    });
    triangles(&mut mesh, size, size);
    p.add(Shape::mesh(mesh));
}

fn grid(cols: u32, rows: u32, mut vertex: impl FnMut(f32, f32)) {
    for y in 0..=rows {
        for x in 0..=cols {
            vertex(x as f32 / cols as f32, y as f32 / rows as f32);
        }
    }
}

fn triangles(mesh: &mut Mesh, cols: u32, rows: u32) {
    for y in 0..rows {
        for x in 0..cols {
            let i = y * (cols + 1) + x;
            let j = i + cols + 1;
            mesh.add_triangle(i, i + 1, j);
            mesh.add_triangle(i + 1, j + 1, j);
        }
    }
}

#[test]
fn moving_across_the_portrait_foreshortens_opposite_edges() {
    let frame = Rect::from_min_size(Pos2::ZERO, vec2(200., 280.));
    let length = |tilt, x| {
        let plane = Plane::new(frame, vec2(tilt, 0.));
        plane.at(x, 1.).distance(plane.at(x, 0.))
    };
    assert_eq!(length(0., 0.), 280.);
    assert!(length(1., 0.) > length(1., 1.));
    assert!(length(-1., 0.) < length(-1., 1.));
}
