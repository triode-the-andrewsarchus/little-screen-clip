//! Lossless uniaxial plates in air. Tangential wave vector, E and H are
//! continuous at each plane boundary. Each channel carries unit normal
//! Poynting flux, so the real scattering matrix conserves the sum of powers.
//! See Weidlich & Wilkie, "Realistic rendering of birefringency in
//! uniaxial crystals" (2008). Optical activity is omitted.
mod coherent;
mod film;
mod ray;
use crate::{C, field::jones::reference};
use nalgebra::{Matrix4, Vector3, Vector4};
pub use ray::Arm;
use serde::{Deserialize, Serialize};
type V = Vector3<f64>;
type Vc = Vector3<C>;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Material {
    Calcite,
    Quartz,
    Constant { ordinary: f64, extraordinary: f64 },
}

impl Material {
    /// Dispersion at room temperature from Ghosh (1999), DOI
    /// 10.1016/S0030-4018(99)00091-7. Sellmeier coefficients from the
    /// CC0 refractiveindex.info database, CaCO3 and SiO2, Ghosh-o/e.
    pub fn indices(self, nm: f64) -> Option<[f64; 2]> {
        let l2 = (nm * 1e-3).powi(2);
        let sellmeier =
            |[a, b, c, d, e]: [f64; 5]| (1. + a + b * l2 / (l2 - c) + d * l2 / (l2 - e)).sqrt();
        match self {
            Self::Calcite if (204.0..=2172.).contains(&nm) => Some([
                sellmeier([0.73358749, 0.96464345, 0.0194325203, 1.82831454, 120.]),
                sellmeier([0.35859695, 0.82427830, 0.0106689543, 0.14429128, 120.]),
            ]),
            Self::Quartz if (198.0..=2053.1).contains(&nm) => Some([
                sellmeier([0.28604141, 1.07044083, 0.0100585997, 1.10202242, 100.]),
                sellmeier([0.28851804, 1.09509924, 0.0102101864, 1.15662475, 100.]),
            ]),
            Self::Constant {
                ordinary,
                extraordinary,
            } => {
                let indices = [ordinary, extraordinary];
                indices
                    .iter()
                    .all(|v| (1.0..=4.).contains(v))
                    .then_some(indices)
            }
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Crystal {
    axis: V,
    ordinary: f64,
    extraordinary: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eigenwave {
    Ordinary,
    Extraordinary,
}

#[derive(Clone, Copy, Debug)]
struct Wave {
    k: Vc,  // wave vector in units of 2π/λ₀ (complex when evanescent)
    ray: V, // unit group/energy direction when propagating
    e: Vc,  // unit electric field
    propagating: bool,
}

impl Wave {
    fn boundary(self, n: V, a: V, b: V) -> Vector4<C> {
        let h = self.k.cross(&self.e);
        let nc = n.cast::<C>();
        let scale = if self.propagating {
            let poynting = self.e.cross(&h.map(|z| z.conj()));
            nc.dot(&poynting).re.abs().sqrt().max(1e-12)
        } else {
            self.e.norm().hypot(h.norm()).max(1e-12)
        };
        let ac = a.cast::<C>();
        let bc = b.cast::<C>();
        Vector4::new(self.e.dot(&ac), self.e.dot(&bc), h.dot(&ac), h.dot(&bc)) / C::from(scale)
    }
}

/// Lossless planar air/crystal boundary, viewed looking into the plate.
/// Both incoming and outgoing port order is air S, air P, ordinary/fast,
/// extraordinary/slow. Supports propagating and evanescent (TIR) ports.
pub struct Face {
    ports: Matrix4<C>,
    air: V,
    air_propagating: bool,
    inner: [Wave; 2],
}

fn air_modes(ray: V) -> [Wave; 2] {
    let s = reference(ray);
    [s, ray.cross(&s)].map(|e| Wave {
        k: ray.cast(),
        ray,
        e: e.cast(),
        propagating: true,
    })
}

fn evanescent_air_modes(n: V, tangent: V, c2: f64) -> [Wave; 2] {
    let kz = C::new(0., (-c2).max(0.).sqrt());
    // Decays into -n (air side) under exp(+i k·r).
    let k = tangent.cast::<C>() - n.cast::<C>() * kz;
    let s = tangent
        .try_normalize(1e-12)
        .map_or_else(|| reference(n), |u| n.cross(&u).normalize())
        .cast::<C>();
    let e_tm = (-k.cross(&s)).normalize();
    [
        Wave {
            k,
            ray: n,
            e: s,
            propagating: false,
        },
        Wave {
            k,
            ray: n,
            e: e_tm,
            propagating: false,
        },
    ]
}

impl Crystal {
    pub fn new(material: Material, nm: f64, axis: V) -> Option<Self> {
        let [ordinary, extraordinary] = material.indices(nm)?;
        Some(Self {
            axis: axis.try_normalize(1e-12)?,
            ordinary,
            extraordinary,
        })
    }

    // The extraordinary wave surface is kᵀ M k = 1. The normal M k is
    // the direction of energy flow. With axial propagation both indices
    // equal n_o and any pair of consistent transverse axes will do.
    fn metric(self, k: V) -> V {
        let a = self.ordinary.powi(-2);
        let b = self.extraordinary.powi(-2);
        k * b + self.axis * ((a - b) * k.dot(&self.axis))
    }

    fn waves(self, n: V, u: V) -> [Wave; 2] {
        let ordinary_dir = |k_re: V| {
            self.axis
                .cross(&k_re)
                .try_normalize(1e-10)
                .unwrap_or_else(|| reference(k_re.try_normalize(1e-10).unwrap_or(n)))
        };
        let ko_sq = self.ordinary.powi(2) - u.norm_squared();
        let o_wave = if ko_sq > 1e-14 {
            let ko = u + n * ko_sq.sqrt();
            let ro = ko.normalize();
            Wave {
                k: ko.cast(),
                ray: ro,
                e: ordinary_dir(ko).cast(),
                propagating: true,
            }
        } else {
            let kz = C::new(0., (-ko_sq).max(0.).sqrt());
            let ko = u.cast::<C>() + n.cast::<C>() * kz;
            let eo = self.axis.cast::<C>().cross(&ko);
            let eo = if eo.norm_squared() > 1e-12 {
                eo.normalize()
            } else {
                ordinary_dir(u + n).cast()
            };
            Wave {
                k: ko,
                ray: n,
                e: eo,
                propagating: false,
            }
        };

        let a = n.dot(&self.metric(n));
        let b = n.dot(&self.metric(u));
        let c = u.dot(&self.metric(u)) - 1.;
        let disc = b * b - a * c;
        let e_wave = if disc > 1e-14 {
            let ke = u + n * ((disc.sqrt() - b) / a);
            let re = self.metric(ke).normalize();
            let ee = re.cross(&ordinary_dir(ke)).normalize();
            Wave {
                k: ke.cast(),
                ray: re,
                e: ee.cast(),
                propagating: true,
            }
        } else {
            let q = C::new(-b / a, (-disc).max(0.).sqrt() / a);
            let ke = u.cast::<C>() + n.cast::<C>() * q;
            let eo = self.axis.cast::<C>().cross(&ke);
            let eo = if eo.norm_squared() > 1e-12 {
                eo.normalize()
            } else {
                ordinary_dir(u + n).cast()
            };
            let d_vec = ke.cross(&eo);
            let inv_no2 = C::from(self.ordinary.powi(-2));
            let inv_ne2 = C::from(self.extraordinary.powi(-2));
            let ac = self.axis.cast::<C>();
            let ee = (d_vec * inv_no2 + ac * ((inv_ne2 - inv_no2) * d_vec.dot(&ac))).normalize();
            Wave {
                k: ke,
                ray: n,
                e: ee,
                propagating: false,
            }
        };
        [o_wave, e_wave]
    }

    /// Solve the boundary conditions for a plane boundary in air, with unit normal
    /// pointing into the crystal. Supports total internal reflection (`|tangent| >= 1`).
    pub fn face(self, n: V, tangent: V) -> Option<Face> {
        if !tangent.iter().all(|v| v.is_finite())
            || tangent.dot(&n).abs() > 1e-7
            || (n.norm_squared() - 1.).abs() > 1e-7
        {
            return None;
        }
        let c2 = 1. - tangent.norm_squared();
        let air_propagating = c2 > 1e-14;
        let inner = self.waves(n, tangent);
        let a = reference(n);
        let b = n.cross(&a);
        let boundary_mat = |outer: [Wave; 2], inside: [Wave; 2]| {
            let [s, p] = outer.map(|w| w.boundary(n, a, b));
            let [o, e] = inside.map(|w| w.boundary(n, a, b));
            Matrix4::from_columns(&[s, p, -o, -e])
        };
        let (air_out_dir, outgoing, incoming) = if air_propagating {
            let axial = n * c2.sqrt();
            let air_out = tangent - axial;
            let air_in = tangent + axial;
            (
                air_out,
                boundary_mat(air_modes(air_out), inner),
                boundary_mat(air_modes(air_in), self.waves(-n, tangent)),
            )
        } else {
            let ev_air = evanescent_air_modes(n, tangent, c2);
            let outgoing = boundary_mat(ev_air, inner);
            let [o_in, e_in] = self.waves(-n, tangent).map(|w| w.boundary(n, a, b));
            let z = Vector4::zeros();
            let incoming = Matrix4::from_columns(&[z, z, -o_in, -e_in]);
            (n, outgoing, incoming)
        };
        let ports = -outgoing.lu().solve(&incoming)?;
        Some(Face {
            ports,
            air: air_out_dir,
            air_propagating,
            inner,
        })
    }
}

#[cfg(test)]
mod tests;
