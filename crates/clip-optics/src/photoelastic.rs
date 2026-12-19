//! Thin plane-stress models for photoelastic plates. Coordinates are normalized
//! to the plate half-height. Grid x is bench S, grid y is opposite P. Positive
//! loading angles rotate from S towards P, consistent with a Jones analyzer.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Load {
    /// Uniaxial stress or compression, independent of position.
    Uniform,
    /// Exact linear stress gradient for constant moment bending.
    Bending,
    /// Kirsch stress field outside a circular hole in an infinite sheet.
    Hole,
    /// Constant in-plane normal and shear stress. Main stress supplies σxx.
    Tensor { transverse_mpa: f64, shear_mpa: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Plate {
    pub load: Load,
    /// Longitudinal stress, outer fiber stress or remote stress.
    pub stress_mpa: f64,
    pub thickness_mm: f64,
    /// Stress-optical coefficient in 10⁻¹² Pa⁻¹.
    pub coefficient: f64,
    pub hole_radius: f64,
}

impl Default for Plate {
    fn default() -> Self {
        Self {
            load: Load::Hole,
            stress_mpa: 6.,
            thickness_mm: 2.,
            coefficient: 65.,
            hole_radius: 0.22,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Principal {
    pub axis_deg: f64,
    pub difference_mpa: f64,
    /// Optical path on principal axis 1 minus axis 2. The stress-optic law
    /// fixes the difference only. Use zero mean phase in coherent fields.
    pub difference_nm: f64,
}

impl Plate {
    pub fn valid(self) -> bool {
        let allowed = |x: f64| x.abs() <= 500.;
        allowed(self.stress_mpa)
            && (0.01..=50.).contains(&self.thickness_mm)
            && self.coefficient.abs() <= 200.
            && (0.02..=0.8).contains(&self.hole_radius)
            && match self.load {
                Load::Tensor {
                    transverse_mpa,
                    shear_mpa,
                } => allowed(transverse_mpa) && allowed(shear_mpa),
                _ => true,
            }
    }

    /// Computes the major principal stress axis and differential optical
    /// path using Mohr's circle. A clear hole has zero retardance.
    pub fn at(self, [x, y]: [f64; 2], angle_deg: f64) -> Principal {
        let angle = angle_deg.to_radians();
        let (sin, cos) = angle.sin_cos();
        let s = self.stress_mpa;
        let u = x * cos - y * sin;
        let v = -x * sin - y * cos;
        // Components of the deviatoric tensor (σ11−σ22, 2τ12) in the
        // coordinate frame oriented at 'basis' relative to S.
        let (basis, a, b) = match self.load {
            Load::Uniform => (angle, s, 0.),
            Load::Bending => (angle, s * v, 0.),
            Load::Tensor {
                transverse_mpa,
                shear_mpa,
            } => (angle, s - transverse_mpa, 2. * shear_mpa),
            Load::Hole => {
                let [theta, a, b] = kirsch(u, v, self.hole_radius);
                (angle + theta, s * a, s * b)
            }
        };
        let difference_mpa = a.hypot(b);
        Principal {
            axis_deg: (basis + 0.5 * b.atan2(a)).to_degrees(),
            difference_mpa,
            difference_nm: difference_mpa * self.coefficient * self.thickness_mm,
        }
    }
}

// Polar stresses from Kirsch's solution. See Roylance, Closed-Form Solutions,
// MIT 3.11, Eq. 19. Only differences enter the stress-optical law.
fn kirsch(u: f64, v: f64, radius: f64) -> [f64; 3] {
    let r2 = u * u + v * v;
    if r2 < radius * radius {
        return [0.; 3];
    }
    let t = radius * radius / r2;
    let cos = (u * u - v * v) / r2;
    let sin = 2. * u * v / r2;
    [
        v.atan2(u),
        -t + (1. - 2. * t + 3. * t * t) * cos,
        -(1. + 2. * t - 3. * t * t) * sin,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hole_boundary_has_threefold_transverse_stress_and_zero_stress_in_the_void() {
        let p = Plate::default();
        let r = p.hole_radius;
        let top = p.at([0., -r], 0.);
        assert!((top.difference_mpa - 3. * p.stress_mpa).abs() < 1e-10);
        assert!(top.axis_deg.to_radians().sin().abs() < 1e-10);
        assert_eq!(p.at([r, 0.], 0.).difference_mpa, p.stress_mpa);
        assert_eq!(p.at([0., 0.], 0.).difference_nm, 0.);
        assert!((p.at([1e6, -1e6], 0.).difference_mpa - p.stress_mpa).abs() < 1e-10);
    }
    #[test]
    fn pure_shear_principal_axes_and_calibrated_delay_rotate_together() {
        let mut p = Plate {
            load: Load::Tensor {
                transverse_mpa: 5.,
                shear_mpa: 3.,
            },
            stress_mpa: 5.,
            thickness_mm: 2.,
            coefficient: 10.,
            ..Plate::default()
        };
        let stress = p.at([0., 0.], 15.);
        assert_eq!(stress.difference_nm, 120.);
        assert!((stress.axis_deg - 60.).abs() < 1e-11);
        p.load = Load::Bending;
        assert!((p.at([0.5, 0.], 90.).difference_nm - 50.).abs() < 1e-10);
        assert_eq!(p.at([0., 0.], 90.).difference_nm, 0.);
    }
}
