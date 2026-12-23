//! Shared plate geometry and branch selection for section and full-field rays.
mod controls;
use super::{
    Part,
    branch::{Mode, random},
    fresnel::Outcome,
    lens::Vec3,
    light::Stokes,
};
use clip_optics::{
    crystal::{Arm, Crystal, Eigenwave, Material},
    fresnel::layers::Layer,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct Plate {
    pub material: Material,
    /// Measured from the block normal toward the bench tangent.
    pub axis_deg: f64,
    /// Out-of-plane tilt toward +z (normal to the bench plane), in degrees (-90..=90).
    #[serde(default)]
    pub tilt_deg: f64,
    /// Roll of x/y principal axes around the tilted z axis, in degrees (-180..=180).
    #[serde(default)]
    pub roll_deg: f64,
}

impl Default for Plate {
    fn default() -> Self {
        Self {
            material: Material::Calcite,
            axis_deg: 42.,
            tilt_deg: 0.,
            roll_deg: 0.,
        }
    }
}

impl Plate {
    pub fn valid(self) -> bool {
        self.axis_deg.abs() <= 180.
            && self.tilt_deg.abs() <= 90.
            && self.roll_deg.abs() <= 180.
            && self.material.principal_indices(550.).is_some()
    }

    pub fn basis(self, p: &Part) -> nalgebra::Matrix3<f64> {
        let (sa, ca) = self.axis_deg.to_radians().sin_cos();
        let (st, ct) = self.tilt_deg.to_radians().sin_cos();
        let z_ax = (p.axis() * (ca * ct) + p.tangent() * (sa * ct))
            .push(st)
            .normalize();
        let y0 = if ct.abs() > 1e-6 {
            Vec3::new(-z_ax.y, z_ax.x, 0.).normalize()
        } else {
            p.tangent().push(0.)
        };
        let x0 = y0.cross(&z_ax);
        let (sr, cr) = self.roll_deg.to_radians().sin_cos();
        let x = x0 * cr + y0 * sr;
        let y = y0 * cr - x0 * sr;
        nalgebra::Matrix3::from_columns(&[x, y, z_ax])
    }

    pub fn axis(self, p: &Part) -> Vec3 {
        self.basis(p).column(2).into_owned()
    }

    pub fn medium(self, p: &Part, nm: f64) -> Option<Crystal> {
        Crystal::from_basis(self.material, nm, self.basis(p))
    }

    pub fn mean_index(self, nm: f64) -> Option<f64> {
        self.material
            .principal_indices(nm)
            .map(|[nx, ny, nz]| (nx + ny + nz) / 3.)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Transit {
    pub mode: Eigenwave,
    wave_vector: Vec3,
}

#[derive(Clone, Copy)]
pub(super) struct Contact {
    medium: Crystal,
    normal: Vec3,
    tangent: Vec3,
    input: Option<Eigenwave>,
    layers: [Layer; 6],
    nm: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Departure {
    pub out: Outcome,
    pub transit: Option<Transit>,
    pub index: f64,
    pub reflected: bool,
}

fn stokes([i, q, u, v]: [f64; 4]) -> Stokes {
    Stokes { i, q, u, v }
}

impl Contact {
    pub fn new(
        p: &Part,
        nm: f64,
        dir: Vec3,
        surface_normal: Vec3,
        inside: Option<Transit>,
    ) -> Option<Self> {
        let medium = p.crystal?.medium(p, nm)?;
        let n_unit = surface_normal.try_normalize(1e-12)?;
        let dot = dir.dot(&n_unit);
        if dot.abs() < 1e-10 {
            return None;
        }
        let sense = if inside.is_some() { -1. } else { 1. };
        let normal = n_unit * (sense * dot.signum());
        let k_in = inside.map_or(dir, |t| t.wave_vector);
        let tangent = k_in - normal * k_in.dot(&normal);
        Some(Self {
            medium,
            normal,
            tangent,
            input: inside.map(|t| t.mode),
            layers: p.film_at(nm).to_layers(),
            nm,
        })
    }

    fn arms(self, s: Stokes) -> Option<[Arm; 3]> {
        Some(
            self.medium
                .face_coated(self.normal, self.tangent, &self.layers, self.nm)?
                .separate(self.input, [s.i, s.q, s.u, s.v]),
        )
    }

    pub fn branch(
        self,
        s: Stokes,
        mode: Mode,
        sample: f64,
        depth: usize,
    ) -> Option<impl Iterator<Item = Departure>> {
        let mut arms = self.arms(s)?;
        let reflected = move |arm: &Arm| arm.mode.is_some() == self.input.is_some();
        // Prioritize transmitted paths, then stronger arms within each group.
        // The same ordering and draws must be used for all four basis launches.
        arms.sort_unstable_by(|a, b| {
            reflected(a)
                .cmp(&reflected(b))
                .then(b.probability.total_cmp(&a.probability))
        });
        let total_reflection = self.input.is_some() && 1. - self.tangent.norm_squared() <= 1e-14;
        let mut pick = random(sample, depth, 0);
        Some(arms.into_iter().filter_map(move |arm| {
            let reflect = reflected(&arm);
            let mut light = stokes(arm.stokes);
            match mode {
                Mode::Direct if reflect && !total_reflection => return None,
                Mode::Sample => {
                    let previous = pick;
                    pick -= arm.probability;
                    if previous < 0. || pick >= 0. {
                        return None;
                    }
                    light.scale(1. / arm.probability);
                }
                _ => {}
            }
            (light.i > 0.).then_some(Departure {
                out: Outcome {
                    direction: arm.direction,
                    light,
                },
                transit: arm.mode.map(|mode| Transit {
                    mode,
                    wave_vector: arm.wave_vector,
                }),
                index: arm.phase_index,
                reflected: reflect,
            })
        }))
    }
}

#[cfg(test)]
mod tests;
