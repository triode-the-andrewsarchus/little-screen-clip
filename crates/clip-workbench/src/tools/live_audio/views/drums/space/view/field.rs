//! A pressure section is signed. Node lines lie at the cosine zeros;
//! the color range is fixed across slices so a null stays dark.
use super::*;

pub(super) fn pressure(d: &draw::Drawing<'_>, c: &Camera, s: &Study, m: Mode) {
    let (x, y, z) = d.q.view.plane();
    let size = s.g.bounds.size;
    let origin = Point::ith(z, c.depth(s, d.q.view));
    let u = Point::ith(x, size[x]);
    let v = Point::ith(y, size[y]);
    let samples = |axis: usize| usize::from(m.order[axis]) * 9 + 12;
    let (nx, ny) = (samples(x), samples(y));
    let mut mesh = egui::Mesh::default();
    mesh.reserve_triangles(2 * nx * ny);
    mesh.reserve_vertices((nx + 1) * (ny + 1));
    for j in 0..=ny {
        let row = origin + v * (j as f32 / ny as f32);
        for i in 0..=nx {
            let pos = row + u * (i as f32 / nx as f32);
            let a = m.pressure(pos) / m.normalization;
            let color = if a > 0. { d.gold } else { d.blue };
            mesh.colored_vertex(d.q.project(pos), color.gamma_multiply(a.abs() * 0.7));
            if i < nx && j < ny {
                let a = (j * (nx + 1) + i) as u32;
                let b = a + nx as u32 + 1;
                mesh.add_triangle(a, a + 1, b);
                mesh.add_triangle(b, a + 1, b + 1);
            }
        }
    }
    d.p.add(egui::Shape::mesh(mesh));
    for (i, w, h) in [(x, u, v), (y, v, u)] {
        let n = m.order[i];
        for j in 0..n {
            let at = origin + w * ((j as f32 + 0.5) / f32::from(n));
            d.p.add(egui::Shape::dashed_line(
                &[d.q.project(at), d.q.project(at + h)],
                (1., d.bg),
                5.,
                4.,
            ));
        }
    }
    for p in [s.origin, s.mic.position] {
        let mut projected = p;
        projected[z] = origin[z];
        let at = d.q.project(projected);
        d.p.line_segment([d.q.project(p), at], (1., d.faint));
        d.p.circle_stroke(at, 4., (1.5, d.faint));
    }
}
