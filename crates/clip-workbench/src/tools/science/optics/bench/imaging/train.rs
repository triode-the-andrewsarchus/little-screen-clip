//! Sequential camera path in 3D. X runs along the bench, Y down the drawing,
//! Z across the photo. Positions and pupil coordinates are in millimetres.
use super::super::{
    Emission,
    Kind::*,
    Part, V,
    lens::{Face, Form, Prescription, Vec3},
    light::Stokes,
};
use super::Settings;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
pub(super) struct Ray {
    pub point: Vec3,
    pub direction: Vec3,
}
#[derive(Clone, Copy)]
pub(super) struct Surface<'a> {
    pub part: &'a Part,
    pub number: usize,
    pub face: usize,
    pub origin: Vec3,
    axis: Vec3,
    tangent: Vec3,
    profile: Face,
    form: Form,
}
impl<'a> Surface<'a> {
    fn new(part: &'a Part, number: usize, face: usize, x: f64, profile: Face, form: Form) -> Self {
        let extend = |v: V| Vec3::new(v.x, v.y, 0.);
        Self {
            part,
            number,
            face,
            origin: extend(part.world(x, 0.)),
            axis: extend(part.axis()),
            tangent: extend(part.tangent()),
            profile,
            form,
        }
    }
    fn local(&self, p: Vec3) -> Vec3 {
        Vec3::new(self.axis.dot(&p), self.tangent.dot(&p), p.z)
    }
    fn vector(&self, v: Vec3) -> Vec3 {
        self.axis * v.x + self.tangent * v.y + Vec3::z() * v.z
    }
    pub fn position(&self, sample: V) -> Vec3 {
        self.origin + self.tangent * sample.y + Vec3::z() * sample.x
    }
    pub fn media(&self, nm: f64) -> (f64, f64) {
        if let Some(lens) = &self.part.lens {
            return lens.media(self.part, self.face, nm);
        }
        let n = self.part.ior(nm);
        if self.face == 0 { (1., n) } else { (n, 1.) }
    }
    fn intersect(&self, ray: &mut Ray) -> Option<(Vec3, Vec3)> {
        let start = self.local(ray.point - self.origin);
        let d = self.local(ray.direction);
        let half = if self.part.kind == Plate {
            f64::INFINITY
        } else {
            self.part.half
        };
        let (t, normal) = self.profile.intersect(start, d, half, self.form)?;
        ray.point += ray.direction * t;
        Some((start + d * t, self.vector(normal)))
    }
}

fn expand<'a>(out: &mut Vec<Surface<'a>>, p: &'a Part, id: usize) {
    if p.kind == Thick {
        let lens = p.lens.unwrap_or_else(|| Prescription::from_part(p));
        for face in 0..=lens.layers {
            out.push(Surface::new(
                p,
                id,
                face,
                lens.vertex(face, p.thick),
                lens.faces[face],
                lens.form,
            ));
        }
    } else if p.kind == Slab {
        for (face, x) in [-0.5 * p.thick, 0.5 * p.thick].into_iter().enumerate() {
            out.push(Surface::new(p, id, face, x, Face::default(), Form::Round));
        }
    } else {
        out.push(Surface::new(p, id, 0, 0., Face::default(), Form::Round));
    }
}

pub(super) struct Train<'a> {
    pub source: &'a Part,
    pub plate: &'a Part,
    pub surfaces: Vec<Surface<'a>>,
    pub settings: &'a Settings,
    pupil: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub point: V,
    pub slope: V,
    pub flux: f64,
}

pub(super) fn pupil_sample(i: usize, n: usize) -> V {
    let r = ((i as f64 + 0.5) / n as f64).sqrt();
    let (s, c) = (i as f64 * 2.399_963_229_728_653).sin_cos();
    V::new(c * r, s * r)
}

fn aperture(settings: &Settings, ray: Vec3, half: f64) -> bool {
    let (s, c) = settings.rotation.to_radians().sin_cos();
    let x = (ray.z * c + ray.y * s) / half;
    let y = (ray.y * c - ray.z * s) / (half * settings.squeeze);
    let n = settings.blades;
    if n < 3 {
        return x * x + y * y <= 1.;
    }
    let half_sector = PI / f64::from(n);
    let a = (y.atan2(x) + half_sector).rem_euclid(TAU / f64::from(n)) - half_sector;
    let radius = half_sector.cos() / a.cos();
    x.hypot(y) <= radius + (1. - radius) * settings.roundness
}

impl<'a> Train<'a> {
    pub fn build(parts: &'a [Part], settings: &'a Settings) -> Result<Self, String> {
        let source = parts
            .first()
            .filter(|p| p.kind == Source && p.emission == Emission::Photo)
            .ok_or("Select a photo source to form a full-field image.")?;
        let plate = parts
            .iter()
            .find(|p| p.kind == Plate)
            .ok_or("Add a receiving plate.")?;
        if plate.pos.x <= source.pos.x {
            return Err("Place the receiving plate to the right of the source.".into());
        }
        let mut sorted = parts.iter().enumerate().collect::<Vec<_>>();
        sorted.sort_by(|a, b| a.1.pos.x.total_cmp(&b.1.pos.x));
        let mut surfaces = Vec::new();
        for (i, p) in sorted {
            if std::ptr::eq(source, p) {
                continue;
            }
            if !matches!(
                p.kind,
                Thin | Thick
                    | Slab
                    | Stop
                    | Filter
                    | Polarizer
                    | Depolarizer
                    | Rotator
                    | Retarder
                    | Plate
            ) || p.angle.abs() >= 89.
                || p.pos.x <= source.pos.x
                || p.pos.x > plate.pos.x
            {
                return Err(format!(
                    "Component {} · {} needs the section tracer. Full field follows one left-to-right camera path.",
                    i + 1,
                    p.name()
                ));
            }
            if let Some(lens) = p.lens {
                lens.check(p)?;
            }
            expand(&mut surfaces, p, i);
        }
        if let Some(pair) = surfaces.windows(2).find(|s| s[0].origin.x >= s[1].origin.x) {
            return Err(format!(
                "Separate the vertices of components {} and {} along X, or use cemented faces.",
                pair[0].number + 1,
                pair[1].number + 1
            ));
        }
        // Aim rays at the first power surface or an earlier stop. Every
        // later aperture is still applied, including in a vignetted field.
        let pupil = surfaces
            .iter()
            .position(|s| matches!(s.part.kind, Thin | Thick | Stop))
            .unwrap_or(0);
        Ok(Self {
            source,
            plate,
            surfaces,
            settings,
            pupil,
        })
    }
    pub fn entrance(&self) -> (f64, f64) {
        let pupil = self.surfaces[self.pupil];
        (pupil.part.half, pupil.origin.x - self.source.pos.x)
    }
    pub fn launch(&self, object: V, pupil: V, depth: f64) -> Option<Ray> {
        let p = self.source.world(depth, object.y);
        let point = Vec3::new(p.x, p.y, object.x);
        let entrance = self.surfaces[self.pupil];
        let delta = entrance.position(pupil * entrance.part.half) - point;
        if delta.x <= 1e-6 {
            return None;
        }
        let direction = delta.normalize();
        let axis = self.source.axis();
        if direction.x * axis.x + direction.y * axis.y < self.source.half_angle.to_radians().cos() {
            return None;
        }
        Some(Ray { point, direction })
    }
    pub fn trace(&self, mut ray: Ray, nm: f64, mut light: Stokes) -> Option<Hit> {
        for (i, surface) in self.surfaces.iter().enumerate() {
            let start = ray.point;
            let (point, normal) = surface.intersect(&mut ray)?;
            let p = surface.part;
            if p.kind == Plate {
                let d = surface.local(ray.direction);
                if d.x <= 1e-8 {
                    return None;
                }
                return Some(Hit {
                    point: V::new(point.z, point.y),
                    slope: V::new(d.z / d.x, d.y / d.x),
                    flux: light.i,
                });
            }
            if (p.kind == Stop || (i == self.pupil && matches!(p.kind, Thin | Thick)))
                && !aperture(self.settings, point, p.half)
            {
                return None;
            }
            match p.kind {
                Thin => {
                    let d = surface.local(ray.direction);
                    let f = if p.negative { -p.focal } else { p.focal };
                    ray.direction = surface
                        .vector(Vec3::new(
                            1.,
                            d.y / d.x - point.y / f,
                            d.z / d.x - point.z / f,
                        ))
                        .normalize();
                }
                Thick | Slab => {
                    if surface.face > 0 {
                        light.scale(p.transmission(nm).powf((ray.point - start).norm() / 10.));
                    }
                    let (before, after) = surface.media(nm);
                    refract(&mut ray, normal, before / after, &mut light)?;
                }
                _ => light.filter(p, point.y / p.half, nm),
            }
        }
        None
    }
}

fn refract(ray: &mut Ray, n: Vec3, ratio: f64, light: &mut Stokes) -> Option<()> {
    let cos = ray.direction.dot(&n);
    let transverse = (ray.direction - n * cos) * ratio;
    let d = 1. - transverse.norm_squared();
    if d <= 0. || cos <= 0. {
        return None;
    }
    let out = d.sqrt();
    light.glass(ratio, cos, Some(out));
    ray.direction = transverse + n * out;
    Some(())
}
