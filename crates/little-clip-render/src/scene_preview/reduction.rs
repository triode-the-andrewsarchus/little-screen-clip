//! Keep connected faces in the finite display orbit. Taking every Nth
//! triangle of a dense solid turns it into a collection of disconnected dots.
use little_clip_core::model3d::{Model3d, Triangle, Vec3};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};

/// Reduce only the bake worker's private geometry. Source meshes, cached
/// models and the fallback projection's budget remain independent.
pub(super) fn prepare(mesh: &mut Model3d, budget: usize, token: &AtomicBool) -> bool {
    if mesh.triangles.is_empty() || !mesh.details.marks.is_empty() {
        return false;
    }
    if mesh.triangles.len() <= budget {
        return true;
    }
    let mut cells = (budget as f32).sqrt().round();
    // Try progressively coarser grids. An unsuitable input (e.g. many
    // coincident faces) stays on the existing bounded wireframe path.
    for _ in 0..6 {
        if token.load(Ordering::Relaxed) || cells < 2. {
            return false;
        }
        if let Some(faces) = cluster(mesh, cells, budget, token) {
            if faces.is_empty() {
                return false;
            }
            mesh.triangles = faces;
            return true;
        }
        cells = (cells * 0.7).floor();
    }
    false
}

#[derive(Default)]
struct Cell {
    center: [f64; 3],
    count: u32,
}

impl Cell {
    fn include(&mut self, point: Vec3) {
        for (sum, value) in self.center.iter_mut().zip([point.x, point.y, point.z]) {
            *sum += f64::from(value);
        }
        self.count += 1;
    }
    fn position(&self) -> Vec3 {
        let [x, y, z] = self.center.map(|sum| (sum / f64::from(self.count)) as f32);
        Vec3::new(x, y, z)
    }
}

// Snap all occurrences of a shared corner to the same representative.
// Only surviving faces allocate space, so scratch use follows the budget.
fn cluster(mesh: &Model3d, cells: f32, budget: usize, token: &AtomicBool) -> Option<Vec<Triangle>> {
    let scale = cells / mesh.max_dimension;
    let key = |point: Vec3| {
        let p = (point - mesh.min_bounds).scale(scale);
        [p.x, p.y, p.z].map(|v| v.round() as u32)
    };
    let mut points = HashMap::<_, Cell>::new();
    let mut kept = Vec::new();
    for (i, face) in mesh.triangles.iter().enumerate() {
        if i % 4096 == 0 && token.load(Ordering::Relaxed) {
            return None;
        }
        let vertices = [face.v1, face.v2, face.v3];
        let ids = vertices.map(key);
        let [a, b, c] = ids;
        if a == b || a == c || b == c {
            continue;
        }
        if kept.len() == budget {
            return None;
        }
        for (id, point) in ids.into_iter().zip(vertices) {
            points.entry(id).or_default().include(point);
        }
        kept.push((ids, face));
    }
    Some(
        kept.into_iter()
            .map(|(ids, face)| {
                let [v1, v2, v3] = ids.map(|idx| points[&idx].position());
                Triangle {
                    v1,
                    v2,
                    v3,
                    ..*face
                }
            })
            .collect(),
    )
}
