//! Flux-normalized Fresnel amplitudes for fields with exp(-iωt) time dependence.
//! The transverse basis is (s, k × s). Reflected p therefore reverses its
//! tangential component. Positive V means 2 Im(Ep conj(Es)) > 0.
use super::{imaging::Stack, lens::Vec3, light::Stokes};
use num_complex::Complex64 as C;

#[derive(Clone, Copy, Debug)]
pub(super) struct Coefficients {
    pub r: [C; 2],
    pub t: [C; 2],
    pub cos_t: Option<f64>,
}

impl Coefficients {
    pub fn bare([a, b]: [f64; 2], cos: f64) -> Self {
        let c = cos.abs().min(1.);
        if a == b {
            return Self {
                r: [C::default(); 2],
                t: [C::from(1.); 2],
                cos_t: Some(c),
            };
        }
        let q = b * b - a * a * (1. - c * c);
        if q <= 0. {
            let k = C::new(0., (-q).sqrt());
            let rs = (a * c - k) / (a * c + k);
            let rp = (b * b * c - a * k) / (b * b * c + a * k);
            return Self {
                r: [rs, rp],
                t: [C::default(); 2],
                cos_t: None,
            };
        }
        let bc = q.sqrt();
        let ct = bc / b;
        let den = [a * c + bc, b * c + a * ct];
        let flux = 2. * (a * c * bc).sqrt();
        Self {
            r: [
                C::from((a * c - bc) / den[0]),
                C::from((b * c - a * ct) / den[1]),
            ],
            t: den.map(|d| C::from(flux / d)),
            cos_t: Some(ct),
        }
    }

    pub fn conductor(index: C, cos: f64) -> [C; 2] {
        let c = cos.abs().min(1.);
        let n2 = index * index;
        let kz = (n2 - (1. - c * c)).sqrt();
        [(c - kz) / (c + kz), (n2 * c - kz) / (n2 * c + kz)]
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Boundary {
    pub media: [f64; 2],
    pub cosine: f64,
    pub film: Stack,
    pub nm: f64,
}
impl Boundary {
    pub fn new(media: [f64; 2], cosine: f64, film: Stack, nm: f64) -> Self {
        let film = if media.contains(&1.) {
            film
        } else {
            Stack::default()
        };
        Self {
            media,
            cosine: cosine.abs().min(1.),
            film,
            nm,
        }
    }

    pub fn amplitudes(self) -> Coefficients {
        self.film.amplitudes(self.media, self.cosine, self.nm)
    }
}

impl Stokes {
    pub fn apply(&mut self, [s, p]: [C; 2]) {
        let z = p * s.conj();
        let a = 0.5 * (self.i + self.q) * s.norm_sqr();
        let b = 0.5 * (self.i - self.q) * p.norm_sqr();
        (self.i, self.q) = (a + b, a - b);
        (self.u, self.v) = (self.u * z.re - self.v * z.im, self.u * z.im + self.v * z.re);
    }
}

// Project the fixed bench Z axis into the plane normal to the ray. At its
// poles use Y. A normal-incidence reflection keeps the same transverse S.
pub(super) fn reference(dir: Vec3) -> Vec3 {
    let anchor = if dir.z.abs() < 1. - 1e-12 {
        Vec3::z()
    } else {
        Vec3::y()
    };
    (anchor - dir * dir.dot(&anchor)).normalize()
}

pub(super) fn angle(dir: Vec3, axis: Vec3) -> f64 {
    let s = reference(dir);
    axis.dot(&dir.cross(&s)).atan2(axis.dot(&s)).to_degrees()
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub s: Vec3,
    pub local: Stokes,
}

impl Frame {
    pub fn incident(dir: Vec3, normal: Vec3, mut light: Stokes) -> Self {
        let s = dir
            .cross(&normal)
            .try_normalize(1e-9)
            .unwrap_or_else(|| reference(dir));
        light.rotate(-angle(dir, s));
        Self { s, local: light }
    }

    pub fn outgoing(self, dir: Vec3, mut light: Stokes) -> Stokes {
        light.rotate(angle(dir, self.s));
        light
    }

    pub fn scatter(self, dir: Vec3, coeff: [C; 2]) -> Stokes {
        let mut result = self.local;
        result.apply(coeff);
        self.outgoing(dir, result)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Outcome {
    pub direction: Vec3,
    pub light: Stokes,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Scatter {
    pub boundary: Boundary,
    pub coefficients: Coefficients,
    pub reflected: Outcome,
    pub transmitted: Option<Outcome>,
}

#[derive(Clone, Copy)]
pub(super) struct Incidence {
    pub dir: Vec3,
    pub light: Stokes,
    pub normal: Vec3,
    pub facet: Vec3,
    pub finish: super::material::Finish,
}

impl Incidence {
    fn send(self, frame: Frame, dir: Vec3, coeff: [C; 2], sign: f64) -> Outcome {
        let mut light = frame.scatter(dir, coeff);
        if self.finish.roughness > 0. {
            light.scale(self.finish.masking(dir.dot(&self.normal) * sign));
        }
        Outcome {
            direction: dir,
            light,
        }
    }

    pub fn mirror(self, nm: f64) -> Outcome {
        let frame = Frame::incident(self.dir, self.facet, self.light);
        let cos = self.dir.dot(&self.facet);
        self.send(
            frame,
            self.dir - 2. * cos * self.facet,
            self.finish.mirror(nm, cos),
            -1.,
        )
    }

    pub fn glass(self, media: [f64; 2], film: Stack, nm: f64) -> Scatter {
        let frame = Frame::incident(self.dir, self.facet, self.light);
        let cos = self.dir.dot(&self.facet);
        let boundary = Boundary::new(media, cos, film, nm);
        let coefficients = boundary.amplitudes();
        let reflected = self.send(frame, self.dir - 2. * cos * self.facet, coefficients.r, -1.);
        let transmitted = coefficients.cos_t.map(|ct| {
            let dir = (self.dir - self.facet * cos) * (media[0] / media[1]) + self.facet * ct;
            self.send(frame, dir, coefficients.t, 1.)
        });
        Scatter {
            boundary,
            coefficients,
            reflected,
            transmitted,
        }
    }
}

impl Scatter {
    /// Returns a primary path and an optional side arm, before budget pruning.
    pub fn choose(
        self,
        mode: super::branch::Mode,
        sample: f64,
        depth: usize,
    ) -> (Outcome, bool, Option<Outcome>) {
        let [r, t] = mode.weights(self.coefficients, sample, depth);
        let mut side = self.reflected;
        side.light.scale(r);
        if let Some(mut pass) = self.transmitted.filter(|_| t > 0.) {
            pass.light.scale(t);
            (pass, false, (side.light.i > 0.).then_some(side))
        } else {
            (side, true, None)
        }
    }
}

impl super::Part {
    pub fn incidence(
        &self,
        dir: Vec3,
        light: Stokes,
        normal: Vec3,
        sample: f64,
        depth: usize,
        section: bool,
    ) -> Incidence {
        let normal = normal * dir.dot(&normal).signum();
        let facet = self.finish.facet(dir, normal, sample, depth, section);
        Incidence {
            dir,
            light,
            normal,
            facet,
            finish: self.finish,
        }
    }
}

#[cfg(test)]
mod tests;
