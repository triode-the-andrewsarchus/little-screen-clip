//! Share the actual surfaces, angles and flux of the geometric tracer.
//! A scalar path keeps the common coating phase. A Jones path instead
//! retains both transmitted amplitudes in the moving transverse frame.
use super::*;
use crate::tools::science::optics::bench::fresnel::{Frame, angle};
use clip_optics::{
    C,
    field::{jones::Matrix, phasor},
    hybrid::vector::VectorPupil,
};

pub(in super::super::super) struct Polarized<'a>(Sampler<'a>);

impl<'a> Polarized<'a> {
    pub fn new(t: &'a Train<'a>) -> Result<Self, String> {
        Sampler::build(t, true).map(Self)
    }

    pub fn sample(
        &self,
        object: V,
        nm: f64,
        side: usize,
        cancel: &AtomicBool,
    ) -> Result<VectorPupil, String> {
        self.field_point(object, nm, side, cancel)?
            .ok_or_else(|| "No light reached this point on the detector.".to_owned())
    }

    pub fn geometry(&self) -> &Sampler<'a> {
        &self.0
    }

    pub fn field_point(
        &self,
        object: V,
        nm: f64,
        side: usize,
        cancel: &AtomicBool,
    ) -> Result<Option<VectorPupil>, String> {
        let samples = disk(side, cancel, |uv, w| {
            let (mut ray, m) = self.trace(object, uv, nm)?;
            ray.power *= w;
            (ray.power > 0.).then_some((ray, m))
        })?;
        if samples.is_empty() {
            return Ok(None);
        }
        VectorPupil::new(side, nm, self.0.model, samples).map(Some)
    }

    pub(super) fn trace(&self, object: V, uv: V, nm: f64) -> Option<(PupilRay, Matrix)> {
        let mut path = Path {
            matrix: Some(Matrix::IDENTITY),
            ..Path::scalar(self.0.model, nm)
        };
        let ray = self.0.follow(object, uv, nm, &mut path)?;
        Some((ray, path.matrix?))
    }
}

pub(super) struct Path {
    pub mm: f64,
    nm: f64,
    model: Model,
    matrix: Option<Matrix>,
}

fn transition(from: Vec3, to: Vec3, s: Vec3, t: [C; 2]) -> Matrix {
    Matrix::between(angle(from, s), angle(to, s), t)
}

impl Path {
    pub fn scalar(model: Model, nm: f64) -> Self {
        Self {
            mm: 0.,
            nm,
            model,
            matrix: None,
        }
    }

    /// Identify a common source plane and detector plane by the same
    /// shortest-arc rotation as the ideal ray bend.
    pub fn bend(&mut self, from: Vec3, to: Vec3) {
        if let Some(m) = &mut self.matrix {
            *m = m.then(transition(
                from,
                to,
                Frame::axis(from, to),
                [C::from(1.); 2],
            ));
        }
    }

    fn glass(&mut self, incidence: Incidence, event: Scatter) -> Option<()> {
        let t = event.coefficients.t;
        if let Some(m) = &mut self.matrix {
            let s = Frame::axis(incidence.dir, incidence.facet);
            *m = m.then(transition(
                incidence.dir,
                event.transmitted?.direction,
                s,
                t,
            ));
        } else if event.boundary.film.coated() {
            let b = event.boundary;
            let normal = b.film.amplitudes(b.media, 1., self.nm).t;
            let relative = t[0] * normal[0].conj() + t[1] * normal[1].conj();
            if relative.norm_sqr() <= 1e-24 {
                return None;
            }
            self.mm += relative.arg() * self.nm * 1e-6 / TAU;
        }
        Some(())
    }

    pub fn interact(
        &mut self,
        s: &Surface<'_>,
        ray: &mut Ray,
        light: &mut Stokes,
        hit: (Vec3, Vec3, f64),
    ) -> Option<()> {
        let p = s.part;
        let point = hit.0;
        let before = ray.direction;
        if p.kind == Thin {
            self.mm -= 0.5 * (point.y * point.y + point.z * point.z) / p.signed_focal();
        }
        if p.kind == Thin && self.model == Model::Refracted {
            s.phase_plate(ray, light, point, p.signed_focal())?;
        } else {
            let mut ok = Some(());
            s.interact(
                ray,
                light,
                self.nm,
                (false, false),
                hit,
                |incidence, event| {
                    ok = self.glass(incidence, event);
                },
            )?;
            ok?;
        }
        if p.kind == Thin {
            self.bend(before, ray.direction);
        } else if let Some(m) = &mut self.matrix
            && let Some(action) = plate(p, point, before, self.nm)
        {
            *m = m.then(action);
        }
        Some(())
    }
}

fn plate(p: &Part, point: Vec3, dir: Vec3, nm: f64) -> Option<Matrix> {
    let h = point.y / p.half;
    let cos = dir.xy().dot(&p.axis());
    let l = p.light;
    let roll = l.axis + l.gradient * h;
    let (axis, gains) = match p.kind {
        Polarizer => (roll, [C::from(1.), C::from(l.leakage.sqrt())]),
        Retarder => {
            let (angle, path) = l.retarder([point.z / p.half, h], cos);
            (angle, path.map(|d| phasor(d / nm)))
        }
        Rotator => return Some(Matrix::between(0., roll * cos.signum(), [C::from(1.); 2])),
        _ => return None,
    };
    let axis = p.projected_axis(dir, axis);
    Some(Matrix::between(axis, axis, gains))
}
