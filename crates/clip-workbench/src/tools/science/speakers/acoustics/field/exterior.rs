//! Reciprocal radiation: solve for the pressure of a plane wave arriving
//! from the listener on a closed, rigid cabinet. Aperture averages give
//! each piston's complex far-field gain, including shadow and diffraction.
use super::{C, Geometry, HIGH, Port, SPEED, V, checked};
use nalgebra::{DMatrix, DVector};
use std::{f64::consts::TAU, sync::atomic::AtomicBool};

struct Panel {
    center: V,
    normal_area: V,
}
fn face(mesh: &mut Vec<Panel>, vertices: &[V], inside: V) {
    let center = vertices.iter().sum::<V>() / vertices.len() as f64;
    for (&a, &b) in vertices.iter().zip(vertices.iter().cycle().skip(1)) {
        let (u, v, w) = ((a + b) / 2., (a + center) / 2., (b + center) / 2.);
        for [p, q, r] in [[a, u, v], [u, b, w], [u, w, v], [v, w, center]] {
            let mut normal_area = (q - p).cross(&(r - p)) / 2.;
            if normal_area.dot(&(p - inside)) < 0. {
                normal_area = -normal_area
            }
            if normal_area.norm_squared() > 1e-20 {
                mesh.push(Panel {
                    center: (p + q + r) / 3.,
                    normal_area,
                });
            }
        }
    }
}
fn surface(g: &Geometry) -> Vec<Panel> {
    let origin = V::new(g.width, g.height, g.depth) / 2.;
    let mut mesh = vec![];
    let front = g
        .profile(0.)
        .into_iter()
        .map(|[x, y]| V::new(x, y, 0.))
        .collect::<Vec<_>>();
    face(&mut mesh, &front, origin);
    let (bend, slope) = g.shape.slope(g.height);
    let back = front
        .iter()
        .map(|v| V::new(v.x, v.y, g.depth - g.shape.inset(g.height, v.y, 0.)))
        .collect::<Vec<_>>();
    if bend > 0. && bend < g.height {
        let l = V::new(0., bend, g.depth);
        let r = V::new(g.width, bend, g.depth);
        face(&mut mesh, &[back[0], back[1], r, l], origin);
        face(&mut mesh, &[l, r, back[2], back[3]], origin);
    } else {
        face(&mut mesh, &back, origin);
    }
    for i in 0..front.len() {
        let j = (i + 1) % front.len();
        let mut side = vec![front[i], front[j], back[j]];
        if slope > 0. && bend < g.height && front[i].x == front[j].x {
            side.push(V::new(front[i].x, bend, g.depth));
        }
        side.push(back[i]);
        face(&mut mesh, &side, origin);
    }
    mesh
}

// Twice the normal derivative of the free-space Green function.
// Use the rigid DC identity (row sum −1) to correct centroid quadrature.
fn kernel(mesh: &[Panel], target: V) -> Vec<(f64, f64)> {
    let mut row = mesh
        .iter()
        .map(|panel| {
            let r = target - panel.center;
            let distance = r.norm();
            let weight = if distance < 1e-7 {
                0.
            } else {
                r.dot(&panel.normal_area) / distance.powi(3)
            };
            (weight, distance * 0.001)
        })
        .collect::<Vec<_>>();
    let sum = -row.iter().map(|v| v.0).sum::<f64>();
    for entry in &mut row {
        entry.0 /= sum;
    }
    row
}
fn green((weight, r): (f64, f64), k: C) -> C {
    let a = k * r;
    weight * (1. + a) * (-a).exp()
}

pub(super) struct Radiation {
    samples: Vec<Vec<C>>,
}
impl Radiation {
    pub fn solve(
        g: &Geometry,
        ports: &[Port],
        angle: f64,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let mesh = surface(g);
        let (sin, cos) = angle.to_radians().sin_cos();
        let axis = V::new(sin, 0., -cos) * 0.001;
        let origin = V::new(g.width, g.height, g.depth) * 0.5;
        let distance = |p: V| (p - origin).dot(&axis);
        let rows = mesh
            .iter()
            .map(|p| kernel(&mesh, p.center))
            .collect::<Vec<_>>();
        let probes = ports
            .iter()
            .map(|source| {
                source
                    .outside
                    .iter()
                    .map(|&p| (distance(p), kernel(&mesh, p)))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let n = mesh.len();
        let mut samples = vec![vec![C::ONE; ports.len()]];
        let intervals = (origin.norm() * 0.05).ceil().clamp(24., 80.) as usize;
        for step in 1..=intervals {
            checked(cancel)?;
            // Small limiting absorption regularizes interior resonances of
            // the direct exterior boundary integral equation.
            let k = C::new(0.008, 1.) * (TAU * HIGH / SPEED * step as f64 / intervals as f64);
            let operator = DMatrix::from_fn(n, n, |i, j| {
                if i == j {
                    C::ONE
                } else {
                    -green(rows[i][j], k)
                }
            });
            let rhs = DVector::from_fn(n, |i, _| 2. * (k * distance(mesh[i].center)).exp());
            let field = operator
                .lu()
                .solve(&rhs)
                .ok_or("Exterior pressure solve failed")?;
            let values = probes
                .iter()
                .map(|patch| {
                    let total = patch
                        .iter()
                        .map(|(d, row)| {
                            let scattered = row
                                .iter()
                                .zip(field.iter())
                                .map(|(&pair, &p)| green(pair, k) * p)
                                .sum::<C>();
                            2. * (k * *d).exp() + scattered
                        })
                        .sum::<C>();
                    total / patch.len() as f64
                })
                .collect();
            samples.push(values);
        }
        Ok(Self { samples })
    }
    pub fn gain(&self, hz: f64, i: usize) -> C {
        let t = hz / HIGH * (self.samples.len() - 1) as f64;
        let a = (t as usize).min(self.samples.len() - 2);
        let x = t - a as f64;
        // Continuous first derivatives matter for the group delay probe.
        let v = |j: usize| self.samples[j][i];
        let left = v(a);
        let right = v(a + 1);
        let delta = right - left;
        let m0 = if a == 0 {
            1.5 * delta - 0.5 * (v(2) - right)
        } else {
            (right - v(a - 1)) * 0.5
        };
        let m1 = if a + 2 == self.samples.len() {
            1.5 * delta - 0.5 * (left - v(a - 1))
        } else {
            (v(a + 2) - left) * 0.5
        };
        left + x * (m0 + x * ((3. * delta - 2. * m0 - m1) + x * (m0 + m1 - 2. * delta)))
    }
}
