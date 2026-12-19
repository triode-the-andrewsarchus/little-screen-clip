//! Lossless uniaxial plates in air. Tangential wave vector, E and H are
//! continuous at each plane boundary. Each channel carries unit normal
//! Poynting flux, so the real scattering matrix conserves the sum of powers.
//! See Weidlich & Wilkie, "Realistic rendering of birefringency in
//! uniaxial crystals" (2008). Optical activity is omitted.
mod coherent;
mod ray;
use crate::field::jones::reference;
use nalgebra::{Matrix4, Vector3, Vector4};
pub use ray::Arm;
use serde::{Deserialize, Serialize};
type V = Vector3<f64>;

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
    k: V,   // wave vector in units of 2π/λ₀
    ray: V, // group direction
    e: V,   // unit electric field (orthogonal to ray)
}

impl Wave {
    fn boundary(self, n: V, a: V, b: V) -> Vector4<f64> {
        let h = self.k.cross(&self.e);
        let scale = n.dot(&self.e.cross(&h)).abs().sqrt();
        Vector4::new(self.e.dot(&a), self.e.dot(&b), h.dot(&a), h.dot(&b)) / scale
    }
}

/// Lossless planar air/crystal boundary, viewed looking into the plate.
/// Both incoming and outgoing port order is air S, air P, ordinary,
/// extraordinary. Two outgoing crystal modes can have different ray and
/// wave-normal directions even at normal incidence.
pub struct Face {
    ports: Matrix4<f64>,
    air: V,
    inner: [Wave; 2],
}

fn air_modes(ray: V) -> [Wave; 2] {
    let s = reference(ray);
    [s, ray.cross(&s)].map(|e| Wave { k: ray, ray, e })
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
        let ko = u + n * (self.ordinary.powi(2) - u.norm_squared()).sqrt();
        let a = n.dot(&self.metric(n));
        let b = n.dot(&self.metric(u));
        let c = u.dot(&self.metric(u)) - 1.;
        let ke = u + n * (((b * b - a * c).sqrt() - b) / a);
        let ro = ko.normalize();
        let re = self.metric(ke).normalize();
        let ordinary = |k: V| {
            self.axis
                .cross(&k)
                .try_normalize(1e-10)
                .unwrap_or_else(|| reference(k.normalize()))
        };
        [
            Wave {
                k: ko,
                ray: ro,
                e: ordinary(ko),
            },
            Wave {
                k: ke,
                ray: re,
                e: re.cross(&ordinary(ke)).normalize(),
            },
        ]
    }

    /// Solve the boundary conditions for a plate in air, with unit normal
    /// pointing into the plate. The tangential wave vector is conserved
    /// through any number of internal reflections. It must be propagating
    /// in air (the model excludes side incidence and evanescent coupling).
    pub fn face(self, n: V, tangent: V) -> Option<Face> {
        let c2 = 1. - tangent.norm_squared();
        if c2 <= 1e-14 || tangent.dot(&n).abs() > 1e-8 || (n.norm_squared() - 1.).abs() > 1e-8 {
            return None;
        }
        let axial = n * c2.sqrt();
        let air = tangent - axial;
        let inner = self.waves(n, tangent);
        let a = reference(n);
        let b = n.cross(&a);
        let matrix = |air: V, inside: [Wave; 2]| {
            let [s, p] = air_modes(air).map(|w| w.boundary(n, a, b));
            let [o, e] = inside.map(|w| w.boundary(n, a, b));
            Matrix4::from_columns(&[s, p, -o, -e])
        };
        let outgoing = matrix(air, inner);
        let incoming = matrix(tangent + axial, self.waves(-n, tangent));
        let ports = -outgoing.lu().solve(&incoming)?;
        Some(Face { ports, air, inner })
    }
}

#[cfg(test)]
mod tests;
