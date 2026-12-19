//! Flux-normalized Fresnel amplitudes for fields with exp(-iωt) time dependence.
//! The transverse basis is (s, k × s). Reflected p therefore reverses its
//! tangential component. Positive V means 2 Im(Ep conj(Es)) > 0.
use super::{imaging::Stack, lens::Vec3, light::Stokes};
use num_complex::Complex64 as C;

pub(super) use clip_optics::fresnel::Coefficients;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Backing {
    Glass,
    Metal(C),
    IdealMirror,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Boundary {
    pub backing: Backing,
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
            backing: Backing::Glass,
            media,
            cosine: cosine.abs().min(1.),
            film,
            nm,
        }
    }

    pub fn mirror(part: &super::Part, cosine: f64, nm: f64) -> Self {
        let backing = if part.finish.metal {
            Backing::Metal(part.backing(nm))
        } else {
            Backing::IdealMirror
        };
        Self {
            backing,
            media: [1., 1.],
            cosine: cosine.abs().min(1.),
            film: part.film_at(nm),
            nm,
        }
    }

    pub fn amplitudes(self) -> Coefficients {
        let mut coefficients = Coefficients {
            r: [C::from(-1.), C::from(1.)],
            t: [C::default(); 2],
            cos_t: None,
        };
        match self.backing {
            Backing::Glass => self.film.amplitudes(self.media, self.cosine, self.nm),
            Backing::Metal(index) if self.film.coated() => {
                self.film.response(1., index, self.cosine, self.nm).ports
            }
            Backing::Metal(index) => {
                coefficients.r = Coefficients::conductor(index, self.cosine);
                coefficients
            }
            Backing::IdealMirror => coefficients,
        }
    }
}

impl Stokes {
    /// The common normal of the two directions is an invariant axis of the
    /// shortest rotation. This also works at zero bend, where any axis works.
    pub fn redirect(self, from: Vec3, to: Vec3) -> Self {
        let frame = Frame::incident(from, to, self);
        frame.outgoing(to, frame.local)
    }

    /// Factor a reflective grating into a specular reflection and a bend.
    /// The reflected P axis flips exactly once.
    pub fn reflected(self, from: Vec3, normal: Vec3) -> Outcome {
        let frame = Frame::incident(from, normal, self);
        let direction = from - 2. * from.dot(&normal) * normal;
        let mut side = frame.local;
        side.mirror();
        Outcome {
            direction,
            light: frame.outgoing(direction, side),
        }
    }

    pub fn apply(&mut self, coefficients: [C; 2]) {
        [self.i, self.q, self.u, self.v] =
            clip_optics::fresnel::transform([self.i, self.q, self.u, self.v], coefficients);
    }
}

pub(super) use clip_optics::field::jones::reference;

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
    pub fn axis(dir: Vec3, normal: Vec3) -> Vec3 {
        dir.cross(&normal)
            .try_normalize(1e-9)
            .unwrap_or_else(|| reference(dir))
    }

    pub fn incident(dir: Vec3, normal: Vec3, mut light: Stokes) -> Self {
        let s = Self::axis(dir, normal);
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
    roughness: f64,
}

impl Incidence {
    fn send(self, frame: Frame, dir: Vec3, coeff: [C; 2], sign: f64) -> Outcome {
        let mut light = frame.scatter(dir, coeff);
        if self.roughness > 0. {
            light.scale(
                clip_optics::microfacet::Ggx(self.roughness).masking(dir.dot(&self.normal) * sign),
            );
        }
        Outcome {
            direction: dir,
            light,
        }
    }

    pub fn mirror(self, part: &super::Part, nm: f64) -> Scatter {
        self.scatter(Boundary::mirror(part, self.dir.dot(&self.facet), nm))
    }

    pub fn glass(self, media: [f64; 2], film: Stack, nm: f64) -> Scatter {
        self.scatter(Boundary::new(media, self.dir.dot(&self.facet), film, nm))
    }

    pub fn scatter(self, boundary: Boundary) -> Scatter {
        let frame = Frame::incident(self.dir, self.facet, self.light);
        let cos = self.dir.dot(&self.facet);
        let media = boundary.media;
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
    /// Across the plate, 0° follows Z and +90° points along −tangent.
    /// Reverse propagation automatically reverses the apparent roll.
    pub fn projected_axis(&self, dir: Vec3, roll: f64) -> f64 {
        let (s, c) = roll.to_radians().sin_cos();
        angle(dir, (-self.tangent() * s).push(c))
    }

    /// Both engines use identical orthogonal eigenstates at the splitter.
    /// The reflected port reverses handedness in the incidence frame.
    pub fn split_ports(&self, dir: Vec3, normal: Vec3, light: &mut Stokes, nm: f64) -> Outcome {
        let frame = Frame::incident(dir, normal, *light);
        let mut pass = frame.local;
        let roll = if self.finish.project_splitter {
            self.projected_axis(dir, self.light.axis) - angle(dir, frame.s)
        } else {
            self.light.axis
        };
        let side = pass.split(self, nm, roll);
        *light = frame.outgoing(dir, pass);
        let direction = dir - 2. * dir.dot(&normal) * normal;
        Outcome {
            direction,
            light: frame.outgoing(direction, side),
        }
    }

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
            roughness: self.finish.roughness,
        }
    }
}

#[cfg(test)]
mod tests;
