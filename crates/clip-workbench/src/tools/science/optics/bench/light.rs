//! Stokes vectors in the local s/p frame, with s perpendicular to the bench.
//! A retarder changes phase within a ray. Independent paths sum incoherently.
use super::{
    catalog::{AGED, CUSTOM, index},
    trace::{Kind, Part},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Settings {
    pub tint: [u8; 3],
    pub power: f64,
    pub axis: f64,
    pub gradient: f64,
    pub degree: f64,
    pub highlights: bool,
    pub ellipticity: f64,
    pub delay: f64,
    pub split: f64,
    pub nd: f64,
    pub abbe: f64,
    #[serde(default)]
    pub curve: super::imaging::Curve,
    #[serde(default)]
    pub leakage: f64,
    #[serde(default)]
    pub birefringence: f64,
    #[serde(default)]
    pub thickness_um: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spectral: bool,
    #[serde(
        default,
        skip_serializing_if = "super::spectrum::SpectralCurve::is_default"
    )]
    pub spd: super::spectrum::SpectralCurve,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            tint: [255; 3],
            power: 1.,
            axis: 0.,
            gradient: 0.,
            degree: 0.,
            highlights: false,
            ellipticity: 0.,
            delay: 137.5,
            split: 0.5,
            nd: 1.52,
            abbe: 60.,
            curve: Default::default(),
            leakage: 0.,
            birefringence: 0.009,
            thickness_um: 0.,
            spectral: false,
            spd: Default::default(),
        }
    }
}

impl Part {
    pub fn refractive(&self) -> bool {
        matches!(
            self.kind,
            Kind::Thick | Kind::Prism | Kind::Slab | Kind::GlassShape | Kind::Grin | Kind::Fresnel
        )
    }
    pub fn dispersive(&self) -> bool {
        self.refractive()
            || matches!(self.kind, Kind::Retarder | Kind::Dichroic | Kind::Grating)
            || self.light.spectral
            || self.light.curve != super::imaging::Curve::default()
            || self.light.tint.windows(2).any(|p| p[0] != p[1])
            || (self.kind == Kind::Filter
                && self.filter_grad
                && (self.light.tint != self.filter_tint_b
                    || self.filter_tint_b.windows(2).any(|p| p[0] != p[1])))
    }
    pub fn ior(&self, nm: f64) -> f64 {
        (1. + self.air_shift)
            * (self.index_offset
                + match self.glass {
                    AGED => cauchy(1.70, 48., nm),
                    CUSTOM => cauchy(self.light.nd, self.light.abbe, nm),
                    _ => index(self.glass, nm),
                })
    }
    pub fn transmission(&self, nm: f64) -> f64 {
        if self.light.spectral {
            self.light.spd.at(nm)
        } else {
            self.light.curve.at(nm) * tint_at(self.light.tint, nm)
        }
    }
    pub fn filter_transmission(&self, h: f64, nm: f64) -> f64 {
        if !self.filter_grad {
            return self.transmission(nm) * self.filter_density_a.clamp(0., 1.);
        }
        let u = ((h + 1.) * 0.5).clamp(0., 1.);
        let density = (self.filter_density_a * (1. - u) + self.filter_density_b * u).clamp(0., 1.);
        if self.light.spectral {
            let a = self.light.spd.at(nm);
            let b = tint_at(self.filter_tint_b, nm);
            return (a * (1. - u) + b * u) * density;
        }
        let rgb = std::array::from_fn(|k| {
            (f64::from(self.light.tint[k]) * (1. - u) + f64::from(self.filter_tint_b[k]) * u)
                .round()
                .clamp(0., 255.) as u8
        });
        self.light.curve.at(nm) * tint_at(rgb, nm) * density
    }
}
pub(super) fn tint_at(tint: [u8; 3], nm: f64) -> f64 {
    let [r, g, b] = tint.map(|v| f64::from(v) / 255.);
    if nm < 546.1 {
        b + (g - b) * ((nm - 486.1) / 60.).max(0.)
    } else {
        g + (r - g) * ((nm - 546.1) / 110.2).min(1.)
    }
}
// Two-term Cauchy interpolation constrained at d and by (nF - nC).
fn cauchy(nd: f64, abbe: f64, nm: f64) -> f64 {
    let inv = |x: f64| 1. / (x * x);
    nd + (nd - 1.) / abbe * (inv(nm) - inv(587.56)) / (inv(486.1) - inv(656.3))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Stokes {
    pub i: f64,
    q: f64,
    u: f64,
    v: f64,
}
impl Stokes {
    pub fn emit(p: &Part, row: f64, nm: f64) -> Self {
        let l = p.light;
        let i = l.power * p.transmission(nm);
        if l.degree == 0. {
            return Self {
                i,
                q: 0.,
                u: 0.,
                v: 0.,
            };
        }
        let (s, c) = (2. * (l.axis + l.gradient * row)).to_radians().sin_cos();
        let (v, linear) = (2. * l.ellipticity).to_radians().sin_cos();

        let pol = i * l.degree;
        Self {
            i,
            q: pol * linear * c,
            u: pol * linear * s,
            v: pol * v,
        }
    }
    pub fn scale(&mut self, t: f64) {
        self.i *= t;
        self.q *= t;
        self.u *= t;
        self.v *= t;
    }
    pub fn rotate(&mut self, angle: f64) {
        let (s, c) = (2. * angle).to_radians().sin_cos();
        (self.q, self.u) = (self.q * c - self.u * s, self.q * s + self.u * c);
    }
    fn phase(&mut self, delta: f64) {
        let (s, c) = delta.sin_cos();
        (self.u, self.v) = (self.u * c - self.v * s, self.u * s + self.v * c);
    }
    fn polarize(&mut self, angle: f64) {
        let (s, c) = (2. * angle).to_radians().sin_cos();
        self.i = ((self.i + self.q * c + self.u * s) * 0.5).max(0.);
        (self.q, self.u, self.v) = (self.i * c, self.i * s, 0.);
    }
    pub fn mirror(&mut self) {
        self.u = -self.u;
        self.v = -self.v;
    }
    pub fn depolarize_partial(&mut self, amount: f64) {
        let keep = (1. - amount).clamp(0., 1.);
        self.q *= keep;
        self.u *= keep;
        self.v *= keep;
    }
    #[cfg(test)]
    pub fn polarized_fraction(&self) -> f64 {
        if self.i <= 1e-12 {
            0.
        } else {
            (self.q * self.q + self.u * self.u + self.v * self.v).sqrt() / self.i
        }
    }
    pub fn diattenuate(&mut self, s: f64, p: f64, phase: f64) {
        let a = (self.i + self.q) * 0.5 * s;
        let b = (self.i - self.q) * 0.5 * p;
        self.i = a + b;
        self.q = a - b;
        let k = (s * p).sqrt();
        self.u *= k;
        self.v *= k;
        if phase != 0. {
            self.phase(phase);
        }
    }
    pub fn glass(&mut self, ratio: f64, cos: f64, out_cos: Option<f64>) {
        // Fresnel power transmission. Only the transmitted ray is kept
        // below the critical angle. Total internal reflection adds phase.
        if ratio == 1. {
            // Matched media have no interface, even at grazing incidence.
            return;
        }
        if let Some(t) = out_cos {
            let flux = 4. * ratio * cos * t;
            let s = flux / (ratio * cos + t).powi(2);
            let p = flux / (cos + ratio * t).powi(2);
            self.diattenuate(s, p, 0.);
        } else {
            let k = (1. - cos * cos - 1. / (ratio * ratio)).max(0.).sqrt();
            self.phase(2. * (k.atan2(cos) - (k * ratio * ratio).atan2(cos)));
        }
    }
    pub fn filter(&mut self, p: &Part, h: f64, nm: f64) {
        self.oblique_filter(p, h, nm, 1.);
    }
    pub fn oblique_filter(&mut self, p: &Part, h: f64, nm: f64, cos: f64) {
        let l = p.light;
        match p.kind {
            Kind::Polarizer => {
                let a = l.axis + l.gradient * h;
                self.rotate(-a);
                self.diattenuate(1., l.leakage, 0.);
                self.rotate(a);
            }
            Kind::Retarder => {
                self.rotate(-l.axis);
                let delay = if l.thickness_um > 0. {
                    let internal_cos = (1. - (1. - cos * cos) / l.nd.powi(2)).max(1e-8).sqrt();
                    l.thickness_um * 1000. * l.birefringence / internal_cos
                } else {
                    l.delay
                };
                self.phase(std::f64::consts::TAU * (delay + l.gradient * h) / nm);
                self.rotate(l.axis);
            }
            Kind::Rotator => self.rotate(l.axis + l.gradient * h),
            Kind::Depolarizer => {
                self.q = 0.;
                self.u = 0.;
                self.v = 0.;
            }
            Kind::Filter => self.scale(p.filter_transmission(h, nm)),
            _ => {}
        }
    }
    pub fn split(&mut self, p: &Part, nm: f64) -> Self {
        let mut reflected = *self;
        match p.kind {
            Kind::PolarSplit => {
                self.polarize(p.light.axis);
                reflected.polarize(p.light.axis + 90.);
            }
            Kind::CopyBeam => {}
            _ => {
                let pass = if p.kind == Kind::Dichroic {
                    p.transmission(nm)
                } else {
                    1. - p.light.split
                };
                self.scale(pass);
                reflected.scale(1. - pass);
            }
        }
        reflected.mirror();
        reflected
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;
    #[test]
    fn crossed_analyzers_and_retardance() {
        let mut light = Stokes::emit(&Part::new(Source, 0.), 0., 550.);
        let mut analyzer = Part::new(Polarizer, 1.);
        light.filter(&analyzer, 0., 550.);
        assert_eq!(light.i, 0.5);
        analyzer.light.axis = 90.;
        for (delay, i) in [(0., 0.), (137.5, 0.25), (275., 0.5)] {
            let mut wave = Part::new(Retarder, 2.);
            wave.light.axis = 45.;
            wave.light.delay = delay;
            let mut s = light;
            s.filter(&wave, 0., 550.);
            s.filter(&analyzer, 0., 550.);
            assert!((s.i - i).abs() < 1e-9);
        }
    }
    #[test]
    fn custom_dispersion_matches_abbe_and_fresnel() {
        let mut p = Part::new(Slab, 1.);
        p.glass = 4;
        assert_eq!(p.ior(587.56), p.light.nd);
        assert!(((p.ior(587.56) - 1.) / (p.ior(486.1) - p.ior(656.3)) - 60.).abs() < 1e-8);
        let mut s = Stokes::emit(&p, 0., 550.);
        s.glass(1., 0., Some(0.));
        assert_eq!(s.i, 1.);
        s.glass(1.5, 1., Some(1.));
        assert!((s.i - 0.96).abs() < 1e-8);
    }
    #[test]
    fn graduated_filter_varies_transmission_and_color_spatially() {
        let mut f = Part::new(Filter, 100.);
        f.filter_grad = true;
        f.light.tint = [255, 0, 0];
        f.filter_tint_b = [0, 0, 255];
        f.filter_density_a = 1.0;
        f.filter_density_b = 0.4;
        assert!((f.filter_transmission(-1.0, 656.3) - 1.0).abs() < 1e-8);
        assert!(f.filter_transmission(-1.0, 486.1) < 1e-8);
        assert!((f.filter_transmission(1.0, 486.1) - 0.4).abs() < 1e-8);
        assert!(f.filter_transmission(1.0, 656.3) < 1e-8);
    }
}
