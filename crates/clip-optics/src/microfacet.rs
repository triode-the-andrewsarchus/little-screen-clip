//! Isotropic Trowbridge–Reitz (GGX) surface with separable Smith masking.
//! The incident factor is already in the density of visible normals. After
//! sampling, multiply the Fresnel power by the outgoing factor once. Power
//! intercepted by other facets is lost in this single-scattering model.
//!
//! See [Heitz, 2018](https://jcgt.org/published/0007/04/01/paper.pdf).

use nalgebra::Vector3;
use std::f64::consts::{PI, TAU};

type V = Vector3<f64>;

/// Slope scale α. At normal incidence it is the median slope magnitude.
/// α = 0 denotes a perfectly smooth boundary.
#[derive(Clone, Copy, Debug)]
pub struct Ggx(pub f64);

impl Ggx {
    /// Normal density per projected area (D). Smooth boundaries have a
    /// delta distribution and must be handled by specular transport.
    pub fn density(self, cosine: f64) -> f64 {
        if cosine <= 0. || self.0 <= 0. {
            return 0.;
        }
        let c = cosine.min(1.);
        let a = self.0 * c;
        self.0.powi(2) / (PI * ((1. - c) * (1. + c) + a * a).powi(2))
    }

    /// Smith G₁ evaluated on the macroscopic side of the expected arm.
    /// A ray below that horizon cannot leave the interface directly.
    pub fn masking(self, cosine: f64) -> f64 {
        if cosine <= 0. {
            return 0.;
        }
        let c = cosine.min(1.);
        2. * c / (c + (c * c + self.0.powi(2) * (1. - c * c)).sqrt())
    }

    /// Sample a visible normal using two independent uniform variates.
    /// Both directions are unit vectors and point into the same half-space.
    /// The returned normal faces the incident direction.
    pub fn visible(self, dir: V, normal: V, uniform: [f64; 2]) -> V {
        let alpha = self.0;
        if alpha <= 0. {
            return normal;
        }
        let c = dir.dot(&normal).clamp(0., 1.);
        let projected = dir - normal * c;
        let view = (projected * alpha + normal * c).normalize();
        let t1 = normal.cross(&dir).try_normalize(1e-12).unwrap_or_else(|| {
            let anchor = if normal.z.abs() < 0.9 { V::z() } else { V::y() };
            normal.cross(&anchor).normalize()
        });
        let t2 = view.cross(&t1);
        let radius = uniform[0].sqrt();
        let (sin, cos) = (TAU * uniform[1]).sin_cos();
        let x = radius * cos;
        let blend = 0.5 * (1. + view.dot(&normal));
        let y = (1. - blend) * (1. - x * x).max(0.).sqrt() + blend * radius * sin;
        let h = t1 * x + t2 * y + view * (1. - x * x - y * y).max(0.).sqrt();
        let z = h.dot(&normal);
        let m = (h - normal * z) * alpha + normal * z.max(0.);
        m.try_normalize(1e-15).unwrap_or(normal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_incidence_integrates_to_the_projected_ggx_distribution() {
        // At normal incidence P(slope < α sqrt(t/(1-t))) = t.
        let n = V::z();
        for alpha in [0.001, 0.25, 0.7, 1.] {
            let surface = Ggx(alpha);
            for t in [1e-6, 0.01, 0.2, 0.5, 0.95, 0.999999] {
                let m = surface.visible(n, n, [t, 0.61]);
                assert!((m.xy().norm() / m.z / alpha - (t / (1. - t)).sqrt()).abs() < 1e-6);
            }
            assert!((surface.density(1.) * PI * alpha * alpha - 1.).abs() < 1e-11);
        }
    }

    #[test]
    fn tilted_visible_normals_are_rotation_covariant_and_on_the_correct_side() {
        let rotation = nalgebra::Rotation3::from_euler_angles(0.83, -0.35, 1.79);
        let n = V::z();
        for surface in [Ggx(0.), Ggx(0.003), Ggx(0.42), Ggx(1.)] {
            for c in [1e-9_f64, 0.2, 0.68, 0.97] {
                let d = V::new(0., (1. - c * c).sqrt(), c);
                for i in 0..512 {
                    let u = [(i as f64 + 0.5) / 512., (i as f64 * 0.61803398875).fract()];
                    let m = surface.visible(d, n, u);
                    let r = surface.visible(rotation * d, rotation * n, u);
                    assert!((r - rotation * m).norm() < 1e-10);
                    assert!(m.z >= 0. && m.dot(&d) >= 0.);
                    assert!((m.norm() - 1.).abs() < 1e-12);
                }
            }
        }
    }

    #[test]
    fn masking_is_a_passive_single_arm_weight() {
        for surface in [Ggx(0.), Ggx(0.5), Ggx(1.)] {
            assert_eq!(surface.masking(1.), 1.);
            for i in -10..=1001 {
                let c = i as f64 / 1000.;
                let weight = surface.masking(c);
                assert!((0.0..=1.).contains(&weight));
                if c <= 0. {
                    assert_eq!(weight, 0.);
                } else if surface.0 == 0. {
                    assert_eq!(weight, 1.);
                }
            }
        }
    }
}
