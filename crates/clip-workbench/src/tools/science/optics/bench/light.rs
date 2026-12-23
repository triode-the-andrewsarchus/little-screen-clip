//! Stokes vectors relative to projected bench Z and k × S. At an
//! interface use the actual scattering plane and rotate back on departure.
//! A retarder changes phase within a ray. Independent paths sum incoherently.
use super::{
    catalog::{AGED, CUSTOM, index},
    trace::{Kind, Part},
};
use serde::{Deserialize, Serialize};

/// Positive unit Q, U and V states as (azimuth, ellipticity) in degrees.
/// Together with unpolarized light these span a linear Stokes response.
pub(super) const BASIS: [(f64, f64); 3] = [(0., 0.), (45., 0.), (0., 45.)];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Settings {
    pub tint: [u8; 3],
    pub power: f64,
    pub axis: f64,
    pub gradient: f64,
    pub degree: f64,
    pub highlights: bool,
    /// Relative angular radiance L(θ)/L(0) = cos(θ)^m within the emission cone.
    #[serde(default)]
    pub cosine_power: f64,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stress: Option<clip_optics::photoelastic::Plate>,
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
            cosine_power: 0.,
            ellipticity: 0.,
            delay: 137.5,
            split: 0.5,
            nd: 1.52,
            abbe: 60.,
            curve: Default::default(),
            leakage: 0.,
            birefringence: 0.009,
            thickness_um: 0.,
            stress: None,
            spectral: false,
            spd: Default::default(),
        }
    }
}

impl Settings {
    /// Local plate axes and signed optical paths in nanometers. The
    /// stress-optical law supplies only a difference, with mean set to zero.
    pub fn retarder(self, xy: [f64; 2], cos: f64) -> (f64, [f64; 2]) {
        if let Some(plate) = self.stress {
            let stress = plate.at(xy, self.axis);
            let d = stress.difference_nm * 0.5;
            (stress.axis_deg, [d, -d])
        } else {
            (self.axis, [0., self.retardance_nm(xy[1], cos)])
        }
    }

    /// Relative P delay in nanometers, shared by ray and Jones propagation.
    pub fn retardance_nm(self, h: f64, cos: f64) -> f64 {
        let delay = if self.thickness_um > 0. {
            let internal_cos = (1. - (1. - cos * cos) / self.nd.powi(2)).max(1e-8).sqrt();
            self.thickness_um * 1000. * self.birefringence / internal_cos
        } else {
            self.delay
        };
        delay + self.gradient * h
    }
}

impl Part {
    pub fn angular_radiance(&self, cos: f64) -> f64 {
        if self.emission == super::Emission::Photo && self.light.cosine_power > 0. {
            cos.clamp(0., 1.).powf(self.light.cosine_power)
        } else {
            1.
        }
    }

    pub fn refractive(&self) -> bool {
        matches!(
            self.kind,
            Kind::Thick | Kind::Prism | Kind::Slab | Kind::GlassShape | Kind::Grin | Kind::Fresnel
        )
    }
    pub fn coatable(&self) -> bool {
        self.refractive() && self.crystal.is_none()
    }
    pub fn reflector(&self) -> bool {
        matches!(self.kind, Kind::Mirror | Kind::Flat | Kind::Retroreflector)
    }
    pub fn dispersive(&self) -> bool {
        self.refractive()
            || self.reflector() && self.finish.metal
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
        (1. + self.air_shift) * (self.index_offset + self.base_index(nm))
    }

    /// Material dispersion before the shared glass offset and ambient-air correction.
    pub(super) fn base_index(&self, nm: f64) -> f64 {
        self.spectra.bulk[0].as_ref().map_or_else(
            || match self.glass {
                AGED => cauchy(1.70, 48., nm),
                CUSTOM => cauchy(self.light.nd, self.light.abbe, nm),
                _ => index(self.glass, nm),
            },
            |c| c.at(nm).re,
        )
    }
    /// Flux fraction of the transmitted port of an ordinary or dichroic splitter.
    pub fn split_transmission(&self, nm: f64) -> f64 {
        if self.kind == Kind::Dichroic {
            self.transmission(nm)
        } else {
            1. - self.light.split
        }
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
    pub q: f64,
    pub u: f64,
    pub v: f64,
}
impl Stokes {
    pub fn emit(p: &Part, row: f64, nm: f64) -> Self {
        Self::emission(p.light, row, p.light.power * p.transmission(nm))
    }
    pub fn emission(l: Settings, row: f64, i: f64) -> Self {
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
    #[cfg(test)]
    pub fn glass(&mut self, ratio: f64, cos: f64, out_cos: Option<f64>) {
        let c = super::fresnel::Coefficients::bare([ratio, 1.], cos);
        self.apply(if out_cos.is_some() { c.t } else { c.r });
    }
    #[cfg(test)]
    pub fn filter(&mut self, p: &Part, h: f64, nm: f64) {
        self.filter_at(p, [0., h], nm, p.axis().push(0.));
    }

    /// Project each physical optic axis directly onto the transverse plane.
    /// The sign of the propagation direction also reverses the apparent roll.
    pub fn filter_at(&mut self, p: &Part, xy: [f64; 2], nm: f64, dir: super::lens::Vec3) {
        let l = p.light;
        let h = xy[1];
        let cos = dir.xy().dot(&p.axis());
        match p.kind {
            Kind::Polarizer => {
                let axis = p.projected_axis(dir, l.axis + l.gradient * h);
                self.rotate(-axis);
                self.diattenuate(1., l.leakage, 0.);
                self.rotate(axis);
            }
            Kind::Retarder => {
                let (angle, [a, b]) = l.retarder(xy, cos);
                let axis = p.projected_axis(dir, angle);
                self.rotate(-axis);
                self.phase(std::f64::consts::TAU * (b - a) / nm);
                self.rotate(axis);
            }
            Kind::Rotator => self.rotate((l.axis + l.gradient * h) * cos.signum()),
            Kind::Depolarizer => {
                self.q = 0.;
                self.u = 0.;
                self.v = 0.;
            }
            Kind::Filter => self.scale(p.filter_transmission(h, nm)),
            _ => {}
        }
    }
    pub fn split(&mut self, p: &Part, nm: f64, axis: f64) -> Self {
        let mut reflected = *self;
        match p.kind {
            Kind::PolarSplit => {
                self.polarize(axis);
                reflected.polarize(axis + 90.);
            }
            Kind::CopyBeam => {}
            _ => {
                let pass = p.split_transmission(nm);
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
