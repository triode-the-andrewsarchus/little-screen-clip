//! Sweep along the longest axis. Bound both candidate pairs and exact
//! predicates. A dense or interrupted job has no result, never a partial zero.
use super::{AtomicBool, DVec3, Mesh, Ordering};
use robust::{Coord, Coord3D, orient2d, orient3d};

type Tri = [DVec3; 3];

struct Boxed {
    lo: DVec3,
    hi: DVec3,
    index: usize,
}

pub(super) fn count(mesh: &Mesh, span: DVec3, cancel: &AtomicBool) -> Option<usize> {
    let axis = (0..3).max_by(|&a, &b| span[a].total_cmp(&span[b]))?;
    let mut order = mesh
        .faces
        .iter()
        .enumerate()
        .filter_map(|(index, f)| {
            let [a, b, c] = f.points(mesh);
            ((b - a).cross(c - a) != DVec3::ZERO).then_some(Boxed {
                lo: a.min(b).min(c),
                hi: a.max(b).max(c),
                index,
            })
        })
        .collect::<Vec<_>>();
    order.sort_unstable_by(|a, b| a.lo[axis].total_cmp(&b.lo[axis]));
    let mut hits = vec![false; mesh.faces.len()];
    let mut pairs = 900_000usize;
    let mut tests = 50_000usize;
    for (i, a) in order.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        for b in &order[i + 1..] {
            if b.lo[axis] > a.hi[axis] {
                break;
            }
            pairs = pairs.checked_sub(1)?;
            if !(a.lo.cmple(b.hi) & b.lo.cmple(a.hi)).all() {
                continue;
            }
            let f = &mesh.faces[a.index];
            let g = &mesh.faces[b.index];
            if f.corners.iter().any(|p| g.corners.contains(p)) {
                continue;
            }
            tests = tests.checked_sub(1)?;
            if intersects(f.points(mesh), g.points(mesh)) {
                hits[a.index] = true;
                hits[b.index] = true;
            }
        }
    }
    Some(hits.into_iter().filter(|&v| v).count())
}
fn point(p: DVec3) -> Coord3D<f64> {
    Coord3D {
        x: p.x,
        y: p.y,
        z: p.z,
    }
}

fn plane(t: Tri, p: DVec3) -> f64 {
    orient3d(point(t[0]), point(t[1]), point(t[2]), point(p))
}

fn one_side(v: [f64; 3]) -> bool {
    v.iter().all(|x| *x > 0.) || v.iter().all(|x| *x < 0.)
}
fn inside(v: [f64; 3]) -> bool {
    v.iter().all(|x| *x >= 0.) || v.iter().all(|x| *x <= 0.)
}
fn crosses(t: Tri, distances: [f64; 3], other: Tri) -> bool {
    (0..3).any(|i| {
        let j = (i + 1) % 3;
        let (a, b) = (distances[i], distances[j]);
        if a == b || (a > 0. && b > 0.) || (a < 0. && b < 0.) {
            return false;
        }
        inside(std::array::from_fn(|k| {
            plane([t[i], t[j], other[k]], other[(k + 1) % 3])
        }))
    })
}
fn intersects(a: Tri, b: Tri) -> bool {
    let da = a.map(|p| plane(b, p));
    if one_side(da) {
        return false;
    }
    if da == [0.; 3] {
        return coplanar(a, b);
    }
    let db = b.map(|p| plane(a, p));
    !one_side(db) && (crosses(a, da, b) || crosses(b, db, a))
}

fn coplanar(a: Tri, b: Tri) -> bool {
    let normal = (a[1] - a[0]).cross(a[2] - a[0]).abs();
    let xy = |p: DVec3| {
        let (x, y) = if normal.x >= normal.y.max(normal.z) {
            (p.y, p.z)
        } else if normal.y >= normal.z {
            (p.x, p.z)
        } else {
            (p.x, p.y)
        };
        Coord { x, y }
    };
    let side = |t: Tri, k: usize, p: DVec3| orient2d(xy(t[k]), xy(t[(k + 1) % 3]), xy(p));
    let contained = |t: Tri, p| inside(std::array::from_fn(|k| side(t, k, p)));
    if b.iter().any(|&p| contained(a, p)) || a.iter().any(|&p| contained(b, p)) {
        return true;
    }
    // After excluding points on the other triangle, only proper crossings remain.
    let straddles = |t: Tri, i: usize, u: Tri, j: usize| {
        let x = side(t, i, u[j]);
        let y = side(t, i, u[(j + 1) % 3]);
        (x > 0. && y < 0.) || (x < 0. && y > 0.)
    };
    (0..3).any(|i| (0..3).any(|j| straddles(a, i, b, j) && straddles(b, j, a, i)))
}
