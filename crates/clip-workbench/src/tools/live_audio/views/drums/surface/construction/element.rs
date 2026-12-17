//! Kirchhoff–Love shell of revolution. Radius and height are measured
//! in outer radii. For order m the displacement in the cylindrical frame
//! is (u cos mθ, v sin mθ, w cos mθ). The partner is rotated by π/(2m).
//! We keep in-plane inertia. It matters at the bell and the turned lip.
use super::eigen::Forms;
use std::f64::consts::TAU;

#[derive(Clone, Copy)]
pub(super) struct Alloy {
    pub density: f64,
    pub young: f64,
    pub poisson: f64,
}

pub(super) struct Disc {
    pub alloy: Alloy,
    pub radius: f64,
    pub thickness: f64,
    pub taper: f64,
    pub bore: f64,
    pub support: f64,
}

// Radial cubic Hermite elements. Each node holds three displacements
// and three scaled slopes. No kinematic constraint at the outer rim.
const DOF: usize = 6;
const LOCAL: usize = 2 * DOF;
const GAUSS: [(f64, f64); 5] = [
    (-0.906179845938664, 0.2369268850561891),
    (-0.5384693101056831, 0.4786286704993665),
    (0., 0.5688888888888889),
    (0.5384693101056831, 0.4786286704993665),
    (0.906179845938664, 0.2369268850561891),
];

#[derive(Clone, Copy, Default)]
pub(super) struct State {
    pub displacement: [f64; 3],
    pub membrane: [f64; 3],
    pub bending: [f64; 3],
    pub rotation: [f64; 2],
}

impl State {
    /// The last component of each strain is engineering shear. Its
    /// angular factor is in quadrature with the two direct strains.
    fn new(r: f64, slope: f64, second: f64, m: f64, derivatives: [[f64; 3]; 3]) -> Self {
        let [displacement, [du, dv, dw], [ddu, _, ddw]] = derivatives;
        let [u, v, w] = displacement;
        let p = slope;
        let s = (1. + p * p).sqrt();
        // The two projections of the change in the normal. Keeping the
        // surface metric here avoids treating the flange as a shallow cap.
        let rotation = (dw - p * du) / (s * s);
        let twist = (p * (m * u + v) - m * w) / (s * r);
        Self {
            displacement,
            rotation: [rotation, twist],
            membrane: [
                (du + p * dw) / (s * s),
                (u + m * v) / r,
                (r * dv - m * u - v - m * p * w) / (s * r),
            ],
            bending: [
                (ddw - p * ddu - p * second * rotation) / (s * s * s),
                (p * ((m * m + 1.) * u + 2. * m * v) - m * m * w + r * rotation) / (s * r * r),
                2. * ((p * (m * du + dv) - m * dw) / s - twist) / (s * r),
            ],
        }
    }
}

fn hermite(t: f64, length: f64, scale: f64) -> [[f64; 3]; 4] {
    let u = 1. - t;
    let a = length * scale;
    let mut basis = [
        [u * u * (1. + 2. * t), -6. * u * t, 12. * t - 6.],
        [t * u * u * a, u * (1. - 3. * t) * a, (6. * t - 4.) * a],
        [t * t * (1. + 2. * u), 6. * u * t, 6. - 12. * t],
        [-t * t * u * a, t * (3. * t - 2.) * a, (6. * t - 2.) * a],
    ];
    for b in &mut basis {
        b[1] /= length;
        b[2] /= length * length;
    }
    basis
}

pub(super) struct Station {
    pub r: f64,
    pub slope: f64,
    second: f64,
    pub mass: f64,
    pub volume: f64,
    pub thickness: f64,
    membrane: f64,
    bending: f64,
    poisson: f64,
    start: usize,
    basis: [[f64; 3]; 4],
}

impl Station {
    fn unit(&self, order: usize, column: usize) -> State {
        let derivatives = self.basis[column / 3].map(|v| {
            let mut d = [0.; 3];
            d[column % 3] = v;
            d
        });
        State::new(self.r, self.slope, self.second, order as f64, derivatives)
    }

    pub fn evaluate(&self, order: usize, vector: &[f64]) -> State {
        let mut d = [[0.; 3]; 3];
        for (k, b) in self.basis.iter().enumerate() {
            for a in 0..3 {
                for j in 0..3 {
                    d[a][j] += b[a] * vector[self.start + 3 * k + j];
                }
            }
        }
        State::new(self.r, self.slope, self.second, order as f64, d)
    }

    // Return direct and quadrature terms separately. A perforation
    // removes a different fraction of each angular component.
    pub fn forms(&self, a: &State, b: &State) -> [[f64; 2]; 3] {
        let n = self.poisson;
        let elastic = |x: [f64; 3], y: [f64; 3], k: f64| {
            [
                k * (x[0] * (y[0] + n * y[1]) + x[1] * (y[1] + n * y[0])),
                0.5 * k * (1. - n) * x[2] * y[2],
            ]
        };
        let ([x, y, z], [u, v, w]) = (a.displacement, b.displacement);
        [
            [self.mass * (x * u + z * w), self.mass * y * v],
            elastic(a.membrane, b.membrane, self.membrane),
            elastic(a.bending, b.bending, self.bending),
        ]
    }

    fn assemble(&self, order: usize, out: &mut Forms) {
        let shapes: [_; LOCAL] = std::array::from_fn(|i| self.unit(order, i));
        for (j, b) in shapes.iter().enumerate() {
            for (i, a) in shapes[..=j].iter().enumerate() {
                let [[x, y], [e, f], [g, h]] = self.forms(a, b);
                let index = (self.start + i, self.start + j);
                out.mass[index] += x + y;
                out.stiffness[index] += e + f + g + h;
            }
        }
    }
}

pub(super) struct Mesh {
    knots: Vec<f64>,
    pub radius: f64,
    pub points: Vec<Station>,
    pub mass: f64,
    pub support: f64,
}

impl Mesh {
    #[cfg(test)]
    pub fn new(disc: &Disc, elements: usize, curve: impl Fn(f64) -> [f64; 2]) -> Self {
        Self::profile(disc, elements, &[], curve, |_| 1.)
    }

    pub fn profile(
        disc: &Disc,
        elements: usize,
        folds: &[f64],
        curve: impl Fn(f64) -> [f64; 2],
        stock: impl Fn(f64) -> f64,
    ) -> Self {
        let start = disc.bore / disc.radius;
        let mut knots: Vec<_> = (0..=elements)
            .map(|j| start + (1. - start) * j as f64 / elements as f64)
            .collect();
        // Align nodes with changes of curvature. Very short extra
        // elements are poorly conditioned, so snap a nearby knot.
        for &fold in folds {
            if fold > start + 0.012 && fold < 0.988 {
                let i = (((fold - start) / (1. - start) * elements as f64).round() as usize)
                    .clamp(1, elements - 1);
                knots[i] = fold;
            }
        }
        let mut points = Vec::with_capacity(elements * GAUSS.len());
        let mut total = 0.;
        let alloy = disc.alloy;
        for (index, ends) in knots.windows(2).enumerate() {
            let length = ends[1] - ends[0];
            for (x, weight) in GAUSS {
                let t = 0.5 + 0.5 * x;
                let r = ends[0] + t * length;
                let [slope, second] = curve(r);
                let h = disc.thickness * (1. - disc.taper * r) * stock(r);
                let volume = 0.5 * length * weight * r * slope.hypot(1.) * h;
                let mass = alloy.density * volume * disc.radius.powi(2);
                let membrane = alloy.young * volume / (1. - alloy.poisson.powi(2));
                total += mass;
                points.push(Station {
                    r,
                    slope,
                    second,
                    mass,
                    volume,
                    thickness: h,
                    membrane,
                    bending: membrane * (h / disc.radius).powi(2) / 12.,
                    poisson: alloy.poisson,
                    start: index * DOF,
                    basis: hermite(t, length, elements as f64),
                });
            }
        }
        Self {
            knots,
            radius: disc.radius,
            points,
            mass: total * TAU,
            support: disc.support,
        }
    }

    pub fn forms(&self, order: usize) -> Forms {
        let mut out = Forms::new(self.knots.len() * DOF);
        for point in &self.points {
            point.assemble(order, &mut out);
        }
        // The inner bore rests on a compliant washer. Distribute the
        // specified axial spring stiffness over its circumference.
        for (i, factor) in [0.2, 0.2, 1.].into_iter().enumerate() {
            out.stiffness[(i, i)] += self.support * factor / TAU;
        }
        out.mass.fill_lower_triangle_with_upper_triangle();
        out.stiffness.fill_lower_triangle_with_upper_triangle();
        out
    }

    pub fn axial(&self, r: f64, vector: &[f64]) -> f64 {
        let n = self.knots.len() - 1;
        let i = self
            .knots
            .partition_point(|&x| x < r)
            .saturating_sub(1)
            .min(n - 1);
        let length = self.knots[i + 1] - self.knots[i];
        let t = ((r - self.knots[i]) / length).clamp(0., 1.);
        let basis = hermite(t, length, n as f64);
        basis
            .iter()
            .enumerate()
            .map(|(j, b)| vector[DOF * i + 3 * j + 2] * b[0])
            .sum()
    }
}
