//! Cell-centred finite volumes with no flux through solid faces. The
//! constant pressure mode is handled analytically using the exact net air
//! volume. Reduce the remaining Neumann problem by inverse iteration on
//! smooth trial functions and the actual aperture forcing vectors.
use super::{Geometry, Port, V, checked};
use nalgebra::{DMatrix, DVector, SymmetricEigen};
use std::{f64::consts::PI, sync::atomic::AtomicBool};

type Vector = DVector<f64>;
struct Edge(usize, usize, f64);
struct Grid {
    cells: Vec<V>,
    links: Vec<Edge>,
    span: V,
    step: V,
}
fn contains(poly: &[[f64; 2]], p: V) -> bool {
    poly.iter()
        .zip(poly.iter().cycle().skip(1))
        .all(|(a, b)| (b[0] - a[0]) * (p.y - a[1]) >= (b[1] - a[1]) * (p.x - a[0]) - 1e-7)
}

impl Grid {
    fn new(g: &Geometry) -> Self {
        let span = V::new(g.width, g.height, g.depth).add_scalar(-2. * g.wall);
        let longest = (span.max() / 85.).ceil().clamp(22., 40.);
        let n = span.map(|v| (longest * v / span.max()).round().max(8.) as usize);
        let step = span.component_div(&n.map(|v| v as f64));
        let mut grid = Self {
            cells: vec![],
            links: vec![],
            span,
            step,
        };
        let profile = g.profile(g.wall);
        let strides = [1, n.x, n.x * n.y];
        let mut ids = vec![None; n.x * n.y * n.z];
        for id in 0..ids.len() {
            let ijk = [id % n.x, (id / n.x) % n.y, id / strides[2]];
            let pos = V::from(ijk.map(|i| i as f64 + 0.5)).component_mul(&step);
            let p = pos.add_scalar(g.wall);
            if !contains(&profile, p) || p.z > g.depth - g.shape.inset(g.height, p.y, g.wall) {
                continue;
            }
            if p.z < g.length
                && g.openings
                    .iter()
                    .any(|o| !o.driver() && o.contains([p.x, p.y]))
            {
                continue;
            }
            let i = grid.cells.len();
            ids[id] = Some(i);
            grid.cells.push(pos);
            for axis in 0..3 {
                if ijk[axis] == 0 {
                    continue;
                }
                let Some(j) = ids[id - strides[axis]] else {
                    continue;
                };
                if axis == 2 && grid.blocked(g, p) {
                    continue;
                }
                grid.links.push(Edge(i, j, (1000. / step[axis]).powi(2)));
            }
        }
        grid
    }
    // Block a full face even when a brace is thinner than a cell.
    fn blocked(&self, g: &Geometry, p: V) -> bool {
        let z = g.brace_z + g.wall / 2.;
        p.z >= z && p.z - self.step.z < z && g.ribs.iter().any(|r| contains(r, p))
    }
    fn apply(&self, x: &Vector, out: &mut Vector) {
        out.fill(0.);
        for &Edge(i, j, w) in &self.links {
            let flux = (x[i] - x[j]) * w;
            out[i] += flux;
            out[j] -= flux;
        }
    }
    // Conjugate gradients are used only to generate the trial space.
    // Frequencies and coupling come from the projected original operator.
    fn inverse(&self, b: &Vector) -> Vector {
        let mut x = Vector::zeros(b.len());
        let mut r = b.clone();
        let mut d = r.clone();
        let mut a = x.clone();
        let mut rr = r.norm_squared();
        for _ in 0..60 {
            self.apply(&d, &mut a);
            let denom = d.dot(&a);
            if denom <= 1e-18 || rr < 1e-12 {
                break;
            }
            let alpha = rr / denom;
            x.axpy(alpha, &d, 1.);
            r.axpy(-alpha, &a, 1.);
            let next = r.norm_squared();
            d.axpy(1., &r, next / rr);
            rr = next;
        }
        x
    }
    fn aperture(&self, port: &Port, wall: f64) -> Vector {
        let mut load = Vector::zeros(self.cells.len());
        for point in &port.inside {
            let target = point.add_scalar(-wall);
            // Distribute load continuously as an aperture moves across
            // cell boundaries. Renormalize where part of the stencil lies
            // inside wood or a duct.
            let mut nearest = (0, f64::INFINITY);
            let mut stencil = Vec::with_capacity(8);
            let mut sum = 0.;
            for (i, cell) in self.cells.iter().enumerate() {
                let delta = (cell - target).abs().component_div(&self.step);
                let dist = delta.norm_squared();
                if dist < nearest.1 {
                    nearest = (i, dist);
                }
                if delta.max() < 1. {
                    let w = (1. - delta.x) * (1. - delta.y) * (1. - delta.z);
                    stencil.push((i, w));
                    sum += w;
                }
            }
            let area = 1. / port.inside.len() as f64;
            if sum == 0. {
                load[nearest.0] += area;
            }
            for (i, w) in stencil {
                load[i] += area * w / sum;
            }
        }
        load
    }
    fn seeds(&self) -> Vec<Vector> {
        let mut seeds = Vec::new();
        for axis in 0..3 {
            for harmonic in 1..=3 {
                let k = PI * harmonic as f64 / self.span[axis];
                seeds.push(Vector::from_iterator(
                    self.cells.len(),
                    self.cells.iter().map(|p| (p[axis] * k).cos()),
                ));
            }
        }
        for (a, b) in [(0, 3), (0, 6), (3, 6)] {
            seeds.push(seeds[a].component_mul(&seeds[b]));
        }
        seeds
    }
    fn modes(&self, loads: &[Vector], cancel: &AtomicBool) -> Result<Vec<Mode>, String> {
        let basis = self.seeds();
        let mut space = vec![];
        for x in basis {
            extend(&mut space, x);
        }
        let mut initial = space.clone();
        for load in loads {
            let mut b = load.clone();
            b.add_scalar_mut(-b.mean());
            initial.push(b);
        }
        for _ in 0..2 {
            let start = space.len();
            for b in initial {
                checked(cancel)?;
                extend(&mut space, self.inverse(&b));
            }
            initial = space[start..].to_vec();
        }
        let n = space.len();
        let mut k = DMatrix::zeros(n, n);
        let mut work = Vector::zeros(self.cells.len());
        for (i, x) in space.iter().enumerate() {
            self.apply(x, &mut work);
            for j in 0..=i {
                k[(i, j)] = space[j].dot(&work);
                k[(j, i)] = k[(i, j)];
            }
        }
        let eig = SymmetricEigen::try_new(k, 1e-12, 10000)
            .ok_or("Cavity eigenproblem failed to converge")?;
        let projection = DMatrix::from_fn(loads.len(), n, |i, j| {
            loads[i].dot(&space[j]) * (self.cells.len() as f64).sqrt()
        });
        let coupling = projection * eig.eigenvectors;
        let mut modes = Vec::new();
        for (i, &v) in eig.eigenvalues.iter().enumerate() {
            if !v.is_finite() || v <= 1e-6 {
                return Err("Check for isolated air pockets.".into());
            }
            modes.push(Mode {
                omega: super::SPEED * v.sqrt(),
                weight: coupling.column(i).into_owned(),
            });
        }
        modes.sort_by(|a, b| a.omega.total_cmp(&b.omega));
        Ok(modes)
    }
}
fn extend(space: &mut Vec<Vector>, mut x: Vector) {
    let length = x.norm();
    for _ in 0..2 {
        x.add_scalar_mut(-x.mean());
        for col in space.iter() {
            x.axpy(-col.dot(&x), col, 1.);
        }
    }
    if let Some(col) = x.try_normalize(length * 1e-6) {
        space.push(col);
    }
}

pub(super) struct Mode {
    pub omega: f64,
    pub weight: Vector,
}
pub(super) fn solve(
    g: &Geometry,
    ports: &[Port],
    cancel: &AtomicBool,
) -> Result<Vec<Mode>, String> {
    let grid = Grid::new(g);
    if grid.cells.len() < 100 || grid.step.max() > 100. {
        return Err("Cabinet exceeds the spatial mesh limits.".into());
    }
    let loads = ports
        .iter()
        .map(|port| grid.aperture(port, g.wall))
        .collect::<Vec<_>>();
    grid.modes(&loads, cancel)
}
