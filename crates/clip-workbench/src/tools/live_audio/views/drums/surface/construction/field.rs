//! Factor a computed field into a radial table, angular harmonics and
//! a sparse change of basis. No copying, FFT or allocation on impact.
use super::{
    Field, Mesh, PARTS, Pair, TAU,
    blank::{MAX_ORDER, Trial},
    ritz::Reduced,
};

const STEPS: usize = 192;
const MAX_TRIAL: usize = PARTS * 4 + PARTS / 2;
pub const RINGS: usize = 40;
pub const SPOKES: usize = 96;

struct Profile {
    order: usize,
    amplitude: [f32; STEPS + 1],
}

struct PointWeight {
    term: usize,
    coefficient: f32,
}

pub(super) struct Expansion {
    profiles: Vec<Profile>,
    rows: Vec<Vec<PointWeight>>,
}

impl Expansion {
    pub fn new(mesh: &Mesh, trial: &[Trial], solution: &Reduced) -> Self {
        // The radial eigenvectors have unit kinetic integral per radian.
        // Normalize each physical partner to 14% of the *remaining*
        // plate mass, in the convention used by the contact solver.
        let reference = (0.14 * solution.mass / TAU).sqrt();
        let profiles = trial
            .iter()
            .map(|t| {
                let gain = if t.order == 0 {
                    reference
                } else {
                    reference * std::f64::consts::SQRT_2
                };
                let amplitude = std::array::from_fn(|i| {
                    (gain * mesh.axial(i as f64 / STEPS as f64, &t.vector)) as f32
                });
                Profile {
                    order: t.order,
                    amplitude,
                }
            })
            .collect();
        let rows = solution
            .branches
            .iter()
            .flatten()
            .map(|branch| {
                branch
                    .iter()
                    .flat_map(|b| b.weights.iter())
                    .map(|(axis, value)| PointWeight {
                        term: axis.mode * 2 + axis.sine,
                        coefficient: *value as f32,
                    })
                    .collect()
            })
            .collect();
        Self { profiles, rows }
    }

    /// Interleave one plate's modes in the shared radiation and display grid.
    pub(super) fn write_grid(
        &self,
        grid: &mut [Field],
        first: usize,
        stride: usize,
        cancel: &impl Fn() -> bool,
    ) -> Option<()> {
        for (j, row) in grid.as_chunks_mut::<SPOKES>().0.iter_mut().enumerate() {
            if cancel() {
                return None;
            }
            for (k, v) in row.iter_mut().enumerate() {
                self.evaluate(
                    j as f32 / RINGS as f32,
                    (TAU * k as f64 / SPOKES as f64) as f32,
                    v,
                    first,
                    stride,
                );
            }
        }
        Some(())
    }

    pub fn evaluate(&self, r: f32, theta: f32, field: &mut Field, first: usize, stride: usize) {
        let u = r.clamp(0., 1.) * STEPS as f32;
        let index = (u as usize).min(STEPS - 1);
        let t = u - index as f32;
        let angular: [Pair; MAX_ORDER + 1] = std::array::from_fn(|m| {
            let (s, c) = (theta * m as f32).sin_cos();
            [c, s]
        });
        let mut smooth = [0.; 2 * MAX_TRIAL];
        for (dest, p) in smooth.as_chunks_mut::<2>().0.iter_mut().zip(&self.profiles) {
            let [u, v] = [p.amplitude[index], p.amplitude[index + 1]];
            let y = u + (v - u) * t;
            let [c, s] = angular[p.order];
            dest[0] = c * y;
            dest[1] = s * y;
        }
        for (a, rows) in field[first..]
            .iter_mut()
            .step_by(stride)
            .zip(self.rows.as_chunks::<2>().0.iter())
        {
            for (v, row) in a.iter_mut().zip(rows) {
                *v = row.iter().map(|w| smooth[w.term] * w.coefficient).sum();
            }
        }
    }
}
