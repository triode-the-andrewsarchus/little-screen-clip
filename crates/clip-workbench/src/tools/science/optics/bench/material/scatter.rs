//! Transmission diffusers. The fan is the original section Gaussian.
//! Lambert samples cosine-weighted projected area. Rayleigh samples the
//! transmitted hemisphere uniformly and applies the dipole phase matrix in
//! the actual scattering plane. Transmission specifies hemispherical power.
//!
//! See [Rayleigh scattering](https://nick.argpages.usask.ca/skoptics/theory/polarization/atmospheric_polzn/rayleigh_scattering.html).
use super::super::{
    V,
    fresnel::{Frame, Outcome},
    light::Stokes,
    trace::scatter_angle,
};
use super::*;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(in super::super) enum Distribution {
    #[default]
    Fan,
    Lambert,
    Rayleigh,
}

impl Finish {
    pub fn scattering_controls(&mut self, ui: &mut egui::Ui) {
        let before = self.distribution;
        ui.horizontal_wrapped(|ui| {
            for (value, label) in [
                (Distribution::Fan, "Fan"),
                (Distribution::Lambert, "Lambert"),
                (Distribution::Rayleigh, "Rayleigh"),
            ] {
                ui.selectable_value(&mut self.distribution, value, label);
            }
        });
        if self.distribution != before {
            self.depolarize = match self.distribution {
                Distribution::Fan => 0.75,
                Distribution::Lambert => 1.,
                Distribution::Rayleigh => 0.,
            };
        }
        ui.weak(match self.distribution {
            Distribution::Fan=>"Truncated Gaussian fan in the bench section. Z direction cosine stays constant.",
            Distribution::Lambert=>"Cosine-weighted transmitted hemisphere. A perfect diffuser erases polarization.",
            Distribution::Rayleigh=>"Single dipole scattering into the transmitted hemisphere. The 2D section normalizes each polarization separately.",
        });
    }
}

impl Part {
    /// Return the direction and its relative quadrature weight. The two
    /// hemisphere models use equally spaced midpoints to avoid grazing bins.
    pub fn fan(&self, incoming: V, phase: Option<f64>) -> Vec<(f64, V)> {
        let n = self.diffuser_rays.clamp(3, 9) as usize;
        let axis = self.axis();
        let facing = axis.dot(&incoming);
        if facing.abs() < 1e-8 {
            return Vec::new();
        }
        let heading = incoming.y.atan2(incoming.x);
        let mut fan = Vec::with_capacity(n);
        for k in 0..n {
            if self.finish.distribution == Distribution::Fan {
                let fraction = phase.map_or(k as f64 / (n - 1) as f64, |offset| {
                    (k as f64 + offset) / n as f64
                });
                let u = 2. * fraction - 1.;
                let theta = heading + u * self.diffuser_spread.to_radians();
                let d = V::new(theta.cos(), theta.sin());
                if d.dot(&axis) * facing > 0.05 {
                    fan.push(((-0.5 * (u / 0.55).powi(2)).exp(), d));
                }
            } else {
                let f = (k as f64 + phase.unwrap_or(0.5).clamp(1e-6, 1. - 1e-6)) / n as f64;
                let (s, c) = ((f - 0.5) * PI).sin_cos();
                let w = if self.finish.distribution == Distribution::Lambert {
                    c
                } else {
                    1.
                };
                fan.push((w, axis * (c * facing.signum()) + self.tangent() * s));
            }
        }
        fan
    }

    pub fn scatter_3d(&self, d: Vec3, sample: f64, station: usize) -> Vec3 {
        if self.finish.distribution == Distribution::Fan {
            let offset = (sample + station as f64 * 0.61803398875).fract();
            let (sin, cos) = (scatter_angle(offset) * self.diffuser_spread.to_radians()).sin_cos();
            return Vec3::new(d.x * cos - d.y * sin, d.y * cos + d.x * sin, d.z);
        }
        let u = random(sample, station, 1);
        let (s, c) = (TAU * random(sample, station, 2)).sin_cos();
        let normal = if self.finish.distribution == Distribution::Lambert {
            u.sqrt()
        } else {
            u
        };
        let radius = (1. - normal * normal).sqrt();
        Vec3::new(d.x.signum() * normal, radius * s, radius * c)
    }

    pub fn diffuse_light(&self, mut light: Stokes, from: Vec3, to: Vec3, section: bool) -> Stokes {
        // The diffuser's entrance is a diattenuator with S along projected
        // bench Z. Keep the grain orientation independent of the sampled ray.
        light.diattenuate(self.finish.diffuse_s, self.finish.diffuse_p, 0.);
        let frame = Frame::incident(from, to, light);
        if self.finish.distribution == Distribution::Rayleigh {
            // Around the 3D hemisphere the mean square of any transverse
            // projection is 2/3. On a section semicircle S stays perpendicular
            // and the mean of cos² for P is 1/2, even for a shifted fan.
            let [a, b] = if section {
                [1., 2_f64.sqrt()]
            } else {
                [1.5_f64.sqrt(); 2]
            };
            light = frame.scatter(to, [C::from(a), C::from(b * from.dot(&to))]);
        } else {
            light = frame.outgoing(to, frame.local);
        }
        light.depolarize_partial(self.finish.depolarize);
        light.scale(self.diffuser_transmission);
        light
    }

    pub fn grating_light(&self, light: Stokes, from: Vec3, to: Vec3) -> Stokes {
        let specular = if self.grating_reflective {
            light.reflected(from, self.axis().push(0.))
        } else {
            Outcome {
                direction: from,
                light,
            }
        };
        specular.light.redirect(specular.direction, to)
    }
}
