//! Single-scatter GGX under a directional lamp, plus a smooth-interface
//! approximation for the environment and body exit. Each term uses its own
//! incidence plane, then adds incoherently in the horizontal reference frame.
//! In Estimated mode only the normalized Stokes fractions are used.
use super::{
    super::{fresnel::Coefficients, lens::Vec3},
    model::{Design, Surface},
};
use std::f64::consts::PI;

type Rgb = [f64; 3];

#[derive(Clone, Copy, Default)]
pub(super) struct Light {
    pub i: Rgb,
    pub q: Rgb,
    pub u: Rgb,
    pub specular: Rgb,
}

/// Orthogonal azimuth of the s-axis, in doubled-angle coordinates.
fn basis(normal: Vec3) -> [f64; 2] {
    let x = normal.x;
    let y = normal.y;
    let l = (x * x + y * y).max(1e-24);
    [(y * y - x * x) / l, -2. * x * y / l]
}

#[derive(Clone, Copy)]
struct Reflected {
    mean: Rgb,
    difference: Rgb,
}

impl Surface {
    fn reflection(self, cos: f64) -> Reflected {
        let [s, p] = Coefficients::bare([1., self.n], cos)
            .r
            .map(|c| c.norm_sqr());
        let mut r = Reflected {
            mean: [0.5 * (s + p); 3],
            difference: [0.5 * (s - p); 3],
        };
        if self.finish.metal {
            for (k, nm) in [650., 550., 450.].into_iter().enumerate() {
                let [s, p] = self.finish.mirror(nm, cos).map(|c| c.norm_sqr());
                r.mean[k] = 0.5 * (s + p);
                r.difference[k] = 0.5 * (s - p);
            }
        }
        r
    }
}

struct Coating {
    surface: Surface,
    albedo: Rgb,
    lamp: Reflected,
}

impl Coating {
    fn light(&self, s: &Shading, normal: Vec3, brightness: f64) -> Light {
        let cos = normal.z.clamp(1e-7, 1.);
        let nl = s.lamp.dot(&normal).clamp(0., 1.);
        let nh = s.half.dot(&normal).clamp(0., 1.);
        let f = self.surface.finish;
        // Finite roughness represents an unresolved source even for a
        // polished highlight. Use alpha, not perceptual roughness.
        let surface = clip_optics::microfacet::Ggx(f.roughness.max(0.025));
        let d = surface.density(nh);
        let g = surface.masking(cos) * surface.masking(nl);
        let direct = s.energy * d * g / (4. * cos);
        let env = self.surface.reflection(cos);
        let [x, y] = basis(normal);
        let [hx, hy] = s.direct_axis;
        let mut out = Light::default();
        let gloss = 1. + s.highlights * (3. * brightness - 1.);
        let clear = if f.metal {
            0.
        } else {
            self.surface.transmission
        };
        let diffuse = if f.metal {
            0.
        } else {
            self.surface.diffuse * (1. - clear)
        };
        let body = diffuse * (s.energy * nl / PI + s.ambient);
        let depol_env = 1. - f.roughness * f.roughness;
        for (k, &albedo) in self.albedo.iter().enumerate() {
            let exit = body * albedo + clear * s.ambient;
            let reflected = (s.ambient * env.mean[k] + direct * self.lamp.mean[k]) * gloss;
            let environment = (s.ambient * gloss - exit) * env.difference[k] * depol_env;
            let beam = gloss * direct * self.lamp.difference[k];
            out.i[k] = reflected + exit * (1. - env.mean[k]);
            out.q[k] = x * environment + hx * beam;
            out.u[k] = y * environment + hy * beam;
            out.specular[k] = reflected;
        }
        out
    }
}

pub(super) struct Shading {
    lamp: Vec3,
    half: Vec3,
    direct_axis: [f64; 2],
    energy: f64,
    ambient: f64,
    highlights: f64,
    coatings: [Coating; 2],
}

impl Shading {
    pub fn new(d: &Design) -> Self {
        let lamp = d.illumination.vector();
        let half = (lamp + Vec3::z()).normalize();
        let coatings = d.surfaces.map(|surface| Coating {
            albedo: surface
                .albedo
                .map(|v| egui::ecolor::linear_f32_from_gamma_u8(v) as f64),
            lamp: surface.reflection(half.z),
            surface,
        });
        Self {
            lamp,
            half,
            direct_axis: basis(half),
            energy: d.lamp,
            ambient: d.ambient,
            highlights: if d.mode == super::model::Mode::Estimated {
                d.highlights
            } else {
                0.
            },
            coatings,
        }
    }

    pub fn at(&self, normal: Vec3, mix: f64, brightness: f64) -> Light {
        let side = |i: usize| self.coatings[i].light(self, normal, brightness);
        if mix <= 0. {
            return side(0);
        }
        if mix >= 1. {
            return side(1);
        }
        let (a, b) = (side(0), side(1));
        let blend = |a: Rgb, b: Rgb| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * mix);
        Light {
            i: blend(a.i, b.i),
            q: blend(a.q, b.q),
            u: blend(a.u, b.u),
            specular: blend(a.specular, b.specular),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_glass_at_brewster_polarizes_in_the_local_s_plane() {
        let mut d = Design {
            lamp: 0.,
            ambient: 1.,
            ..Default::default()
        };
        let glass = &mut d.surfaces[0];
        glass.finish.roughness = 0.;
        glass.diffuse = 0.;
        glass.transmission = 0.;
        let n = glass.n;
        let sh = Shading::new(&d);
        for azimuth in [0_f64, 0.4, 1.2, 2.4] {
            let (y, x) = azimuth.sin_cos();
            let r = sh.at(Vec3::new(n * x, n * y, 1.).normalize(), 0., 0.5);
            assert!(r.i[0] > 0.);
            assert!((r.q[0] / r.i[0] + (2. * azimuth).cos()).abs() < 1e-10);
            assert!((r.u[0] / r.i[0] + (2. * azimuth).sin()).abs() < 1e-10);
        }
    }

    #[test]
    fn front_view_of_an_isotropic_surface_has_no_privileged_rotation() {
        let d = Design {
            lamp: 0.,
            ambient: 1.,
            ..Default::default()
        };
        let s = Shading::new(&d);
        for mix in [0., 0.33, 1.] {
            let r = s.at(Vec3::z(), mix, 0.5);
            assert!(r.i.iter().all(|v| *v > 0.));
            assert_eq!([r.q, r.u], [[0.; 3]; 2]);
        }
    }
}
