//! Opt-in surface inspection. Use the viewer's OBJ triangle order, weld
//! identical STL coordinates, and keep the stored winding and normals.
mod intersections;
use glam::DVec3;
use std::{
    collections::HashMap,
    fs::File,
    io::Cursor,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_BYTES: usize = 8 << 20;
pub(super) const MAX_FACES: usize = 120_000;
pub(super) const MAX_POINTS: usize = 3 * MAX_FACES;

pub struct Diagnostics {
    pub dimensions: [f64; 3],
    pub boundary: usize,
    pub non_manifold: usize,
    pub degenerate: usize,
    pub flipped: Option<usize>,
    pub self_crossing: Option<usize>,
    pub area: f64,
    pub volume: Option<f64>,
    pub centroid: Option<[f64; 3]>,
    pub closed: bool,
}

#[derive(Default)]
pub(super) struct Mesh {
    pub vertices: Vec<DVec3>,
    pub faces: Vec<Face>,
}

pub(super) struct Face {
    pub corners: [u32; 3],
    pub normal: Option<DVec3>,
}
impl Face {
    fn points(&self, m: &Mesh) -> [DVec3; 3] {
        self.corners.map(|v| m.vertices[v as usize])
    }
}

/// Inspect a guarded source. The stricter pair budget applies only to the
/// optional intersection check. Large or incomplete files stay unknown.
pub fn diagnostics(
    file: &mut File,
    ext: &str,
    triangles: u64,
    intersections: bool,
    cancel: &AtomicBool,
) -> Option<Diagnostics> {
    if triangles == 0 || triangles > MAX_FACES as u64 || cancel.load(Ordering::Relaxed) {
        return None;
    }
    let (bytes, _) = crate::file_source::read_held_snapshot(file, MAX_BYTES).ok()?;
    let mesh = match ext {
        "stl" => Mesh::stl(&bytes, cancel)?,
        "obj" => super::obj::indexed(&bytes, cancel)?,
        _ => return None,
    };
    if mesh.faces.len() as u64 != triangles {
        return None;
    }
    mesh.measure(intersections, cancel)
}

impl Mesh {
    fn stl(bytes: &[u8], cancel: &AtomicBool) -> Option<Self> {
        let mut cursor = Cursor::new(bytes);
        let mut unique = HashMap::new();
        let mut mesh = Self::default();
        for face in stl_io::create_stl_reader(&mut cursor).ok()? {
            if mesh.faces.len() >= MAX_FACES || cancel.load(Ordering::Relaxed) {
                return None;
            }
            let t = face.ok()?;
            let mut corners = [0; 3];
            for (dst, v) in corners.iter_mut().zip(t.vertices) {
                let p = glam::Vec3::from(v.0);
                if !p.is_finite() {
                    return None;
                }
                let key = v.0.map(|x| if x == 0. { 0 } else { x.to_bits() });
                *dst = *unique.entry(key).or_insert_with(|| {
                    let id = mesh.vertices.len() as u32;
                    mesh.vertices.push(p.as_dvec3());
                    id
                });
            }
            let n = glam::Vec3::from(t.normal.0);
            let normal = (n.is_finite() && n != glam::Vec3::ZERO).then(|| n.as_dvec3());
            mesh.faces.push(Face { corners, normal });
        }
        Some(mesh)
    }

    fn measure(&self, test_crossings: bool, cancel: &AtomicBool) -> Option<Diagnostics> {
        let mut bounds = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        let mut edges = HashMap::with_capacity(2 * self.faces.len());
        let origin = self.faces.first()?.points(self)[0];
        let mut sums = Sums::default();
        for f in &self.faces {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let p = f.points(self);
            for v in p {
                bounds.0 = bounds.0.min(v);
                bounds.1 = bounds.1.max(v);
            }
            sums.add(p, origin, f.normal);
            for k in 0..3 {
                let a = f.corners[k];
                let b = f.corners[(k + 1) % 3];
                let entry = edges.entry((a.min(b), a.max(b))).or_insert((0u32, 0i32));
                entry.0 += 1;
                entry.1 += if a < b { 1 } else { -1 };
            }
        }
        let boundary = edges.values().filter(|v| v.0 == 1).count();
        let non_manifold = edges.values().filter(|v| v.0 > 2).count();
        let closed = boundary == 0 && non_manifold == 0 && sums.degenerate == 0;
        let consistent = closed && edges.values().all(|v| v.1 == 0);
        drop(edges);
        let span = bounds.1 - bounds.0;
        let self_crossing = if test_crossings {
            intersections::count(self, span, cancel)
        } else {
            None
        };
        Some(Diagnostics {
            dimensions: span.to_array(),
            boundary,
            non_manifold,
            closed,
            degenerate: sums.degenerate,
            flipped: (sums.normals > 0).then_some(sums.flipped),
            self_crossing,
            area: sums.twice_area * 0.5,
            volume: consistent.then_some(sums.six_volume.abs() / 6.),
            centroid: (sums.twice_area > 0.)
                .then(|| (sums.moment / (sums.twice_area * 3.)).to_array()),
        })
    }
}

#[derive(Default)]
struct Sums {
    twice_area: f64,
    six_volume: f64,
    moment: DVec3,
    normals: usize,
    flipped: usize,
    degenerate: usize,
}
impl Sums {
    fn add(&mut self, [a, b, c]: [DVec3; 3], origin: DVec3, normal: Option<DVec3>) {
        let cross = (b - a).cross(c - a);
        let area = cross.length();
        if area == 0. {
            self.degenerate += 1;
            return;
        }
        if let Some(n) = normal {
            self.normals += 1;
            self.flipped += usize::from(cross.dot(n) < 0.);
        }
        self.twice_area += area;
        self.moment += area * (a + b + c);
        self.six_volume += (a - origin).dot(cross);
    }
}
