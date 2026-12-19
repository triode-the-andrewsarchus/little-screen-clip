//! Sequential camera path in 3D. X runs along the bench, Y down the drawing,
//! Z across the photo. Positions and pupil coordinates are in millimetres.
use super::super::{
    Kind::*,
    Part, V,
    detector::Leg,
    fresnel::{Incidence, Scatter},
    lens::{Face, Form, Prescription, Vec3},
    light::Stokes,
};
use super::Settings;
mod open;
pub(super) mod wavefront;
pub(super) use open::Arrival;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
pub(super) struct Ray {
    pub point: Vec3,
    pub direction: Vec3,
    // Constant over a pupil sample's field grid so its landing map remains coherent.
    pub sample: f64,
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
    fn scatter(&self, ray: &mut Ray, light: &mut Stokes, nm: f64) -> Option<()> {
        let p = self.part;
        let mut d = self.local(ray.direction);
        let incoming = ray.direction;
        if p.kind == Diffuser {
            d = p.scatter_3d(d, ray.sample, self.number);
            ray.direction = self.vector(d);
            *light = p.diffuse_light(*light, incoming, ray.direction, false);
        } else {
            // For grooves parallel to Z, conserve that direction cosine.
            let sample = (ray.sample + self.number as f64 * 0.61803398875).fract();
            d.y = super::super::trace::sample_order(p, nm, d.y, d.z, sample)?;
            d.x = d.x.signum()
                * (if p.grating_reflective { -1. } else { 1. })
                * (1. - d.y * d.y - d.z * d.z).max(0.).sqrt();
            ray.direction = self.vector(d);
            *light = p.grating_light(*light, incoming, ray.direction);
        }
        (d.x.abs() > 1e-10).then_some(())
    }
    fn intersect(&self, ray: &mut Ray) -> Option<(Vec3, Vec3)> {
        let start = self.local(ray.point - self.origin);
        let d = self.local(ray.direction);
        let half = if matches!(self.part.kind, Plate | Blocker | SlitMask) {
            f64::INFINITY
        } else {
            self.part.half
        };
        let (t, normal) = self.profile.intersect(start, d, half, self.form)?;
        ray.point += ray.direction * t;
        Some((start + d * t, self.vector(normal)))
    }
}

fn forward_surface(p: &Part) -> bool {
    match p.kind {
        Grating => !p.grating_reflective,
        Thin | Thick | Diffuser | Slab | Stop | Blocker | SlitMask | Filter | Polarizer
        | Depolarizer | Rotator | Retarder | Plate => true,
        _ => false,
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
    } else if p.kind == Mirror {
        let profile = Face {
            conic: p.mirror_conic,
            ..Face::spherical(-p.curv())
        };
        out.push(Surface::new(p, id, 0, 0., profile, Form::Round));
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
    aim: Option<Surface<'a>>,
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub point: V,
    pub slope: V,
    pub light: Stokes,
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
    // Rays aimed at a sampled aperture rim can land a few ulps beyond
    // it after intersection. Include the boundary consistently over field.
    let tolerance = 128. * f64::EPSILON;
    let n = settings.blades;
    if n < 3 {
        return x * x + y * y <= 1. + tolerance;
    }
    let half_sector = PI / f64::from(n);
    let a = (y.atan2(x) + half_sector).rem_euclid(TAU / f64::from(n)) - half_sector;
    let radius = half_sector.cos() / a.cos();
    x.hypot(y) <= radius + (1. - radius) * settings.roundness + tolerance
}

impl<'a> Train<'a> {
    fn camera_source(parts: &'a [Part]) -> Result<&'a Part, (Option<usize>, String)> {
        let mut photos = parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_photo_source());
        let (_, source) = photos.next().ok_or_else(|| {
            (
                parts
                    .iter()
                    .position(|p| p.kind == Source)
                    .or_else(|| (!parts.is_empty()).then_some(0)),
                "Select a photo source for sequential analysis.".into(),
            )
        })?;
        if let Some((i, _)) = photos.next() {
            return Err((
                Some(i),
                "Sequential analysis requires one photo source.".into(),
            ));
        }
        Ok(source)
    }

    pub fn build(
        parts: &'a [Part],
        settings: &'a Settings,
    ) -> Result<Self, (Option<usize>, String)> {
        let source = Self::camera_source(parts)?;
        let (plate_idx, plate) = parts
            .iter()
            .enumerate()
            .find(|(_, p)| p.kind == Plate)
            .ok_or_else(|| (None, String::from("Add a receiving plate.")))?;
        if plate.muted {
            return Err((
                Some(plate_idx),
                "Enable the receiving plate to form a full-field image.".into(),
            ));
        }
        if plate.pos.x <= source.pos.x {
            return Err((
                Some(plate_idx),
                "Place the receiving plate to the right of the source.".into(),
            ));
        }
        let mut sorted = parts.iter().enumerate().collect::<Vec<_>>();
        sorted.sort_by(|a, b| a.1.pos.x.total_cmp(&b.1.pos.x));
        let mut surfaces = Vec::new();
        for (i, p) in sorted {
            if matches!(p.kind, Source | Probe) || p.muted {
                continue;
            }
            if p.crystal.is_some() {
                return Err((Some(i), "A crystal has multiple image paths. Use full-field photo rendering or the wave train for this plate.".into()));
            }
            if !forward_surface(p)
                || p.angle.abs() >= 89.
                || p.pos.x <= source.pos.x
                || p.pos.x > plate.pos.x
            {
                return Err((
                    Some(i),
                    format!(
                        "Component {} · {} is outside a single left-to-right camera path.",
                        i + 1,
                        p.name()
                    ),
                ));
            }
            if let Some(lens) = p.lens {
                lens.check(p).map_err(|message| (Some(i), message))?;
            }
            expand(&mut surfaces, p, i);
        }
        if let Some(pair) = surfaces.windows(2).find(|s| s[0].origin.x >= s[1].origin.x) {
            return Err((
                Some(pair[1].number),
                format!(
                    "Separate the vertices of components {} and {} along X, or use cemented faces.",
                    pair[0].number + 1,
                    pair[1].number + 1
                ),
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
            aim: None,
        })
    }
    pub fn entrance(&self) -> (f64, f64) {
        let pupil = self.surfaces[self.pupil];
        (pupil.part.half, pupil.origin.x - self.source.pos.x)
    }
    /// Describe the same ray family as launch/emit, expressed in the
    /// emitter frame. In an open layout a free source can emit parallel
    /// bundles without targeting a particular surface.
    pub fn aim_at(&self, sample: V, open: bool) -> clip_optics::lightfield::Aim {
        use clip_optics::lightfield::Aim;
        let target = if open {
            self.aim
        } else {
            Some(self.surfaces[self.pupil])
        };
        let p = self.source;
        let Some(stop) = target else {
            return Aim::Parallel((sample * p.photo_slope()).into());
        };
        let delta = stop.position(sample * stop.part.half) - p.pos.push(0.);
        Aim::Point {
            offset_mm: [delta.z, delta.dot(&p.tangent().push(0.))],
            distance_mm: delta.dot(&p.axis().push(0.)),
        }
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
        Some(Ray {
            point,
            direction,
            sample: pupil.norm_squared().fract(),
        })
    }
    pub fn trace(&self, ray: Ray, nm: f64, light: Stokes) -> Option<Hit> {
        self.follow(ray, nm, light, None, |_| {})
    }
    fn admits(&self, i: usize, point: Vec3) -> bool {
        let p = self.surfaces[i].part;
        match p.kind {
            Stop => aperture(self.settings, point, p.half),
            Thin | Thick if i == self.pupil => aperture(self.settings, point, p.half),
            Blocker => !aperture(self.settings, point, p.half),
            SlitMask => !p.slit_mask_blocks(point.y),
            _ => true,
        }
    }
    pub fn follow(
        &self,
        ray: Ray,
        nm: f64,
        light: Stokes,
        path: Option<[usize; 2]>,
        mut visit: impl FnMut(Vec3),
    ) -> Option<Hit> {
        visit(ray.point);
        self.travel::<false>(ray, nm, light, path, |leg| visit(leg.end))
    }

    // A regular trace needs only the vertices. The detector replay also
    // records local interface states, including the unchosen port.
    pub fn travel<const KEEP_PORTS: bool>(
        &self,
        mut ray: Ray,
        nm: f64,
        mut light: Stokes,
        path: Option<[usize; 2]>,
        mut visit: impl FnMut(Leg),
    ) -> Option<Hit> {
        let end = self.surfaces.len();
        let (first, last) = match path {
            Some([a, b]) if a < b && b < end => (a, b),
            Some(_) => return None,
            None => (end, end),
        };
        let outward = (0..(last + 1).min(end)).map(|i| (i, false, i == last));
        let returning = (first..last).rev().map(|i| (i, true, i == first));
        let transmitted = (first + 1..end).map(|i| (i, false, false));
        for (i, backward, reflect) in outward.chain(returning).chain(transmitted) {
            let surface = &self.surfaces[i];
            let start = ray.point;
            if matches!(surface.part.kind, Diffuser | Grating) {
                // A finite side-arm element can miss the imaging beam entirely.
                if surface.intersect(&mut ray).is_some() {
                    visit(Leg {
                        start,
                        end: ray.point,
                        direction: ray.direction,
                        part: Some(surface.number),
                        light,
                        opl_mm: (ray.point - start).norm(),
                        interface: None,
                    });
                    surface.scatter(&mut ray, &mut light, nm)?;
                }
                continue;
            }
            let (point, normal) = surface.intersect(&mut ray)?;
            let p = surface.part;
            let distance = (ray.point - start).norm();
            let index = if matches!(p.kind, Thick | Slab) {
                let (a, b) = surface.media(nm);
                if backward { b } else { a }
            } else {
                1.
            };
            let mut leg = Leg {
                start,
                end: ray.point,
                direction: ray.direction,
                part: Some(surface.number),
                light,
                opl_mm: index * distance,
                interface: None,
            };
            if p.kind == Plate {
                visit(leg);
                return surface.landing(ray.direction, point, light);
            }
            if !self.admits(i, point) {
                visit(leg);
                return None;
            }
            let propagated = surface.interact(
                &mut ray,
                &mut light,
                nm,
                (backward, reflect),
                (point, normal, distance),
                |incidence, event| {
                    if KEEP_PORTS {
                        leg.inspect(incidence, event, Some(surface.face));
                    }
                },
            );
            visit(leg);
            propagated?;
        }
        None
    }
}

impl Surface<'_> {
    fn landing(&self, direction: Vec3, point: Vec3, light: Stokes) -> Option<Hit> {
        let d = self.local(direction);
        if d.x <= 1e-8 {
            return None;
        }
        Some(Hit {
            point: V::new(point.z, point.y),
            slope: V::new(d.z / d.x, d.y / d.x),
            light,
        })
    }
    fn interact(
        &self,
        ray: &mut Ray,
        light: &mut Stokes,
        nm: f64,
        (backward, reflect): (bool, bool),
        (point, normal, distance): (Vec3, Vec3, f64),
        inspect: impl FnOnce(Incidence, Scatter),
    ) -> Option<()> {
        let p = self.part;
        match p.kind {
            Thin => {
                let d = self.local(ray.direction);
                let f = p.signed_focal();
                let incoming = ray.direction;
                ray.direction = self
                    .vector(Vec3::new(
                        d.x.signum(),
                        d.y / d.x.abs() - point.y / f,
                        d.z / d.x.abs() - point.z / f,
                    ))
                    .normalize();
                *light = light.redirect(incoming, ray.direction);
            }
            Thick | Slab => {
                let (a, b) = self.media(nm);
                let (a, b, n) = if backward {
                    (b, a, -normal)
                } else {
                    (a, b, normal)
                };
                if a > 1. {
                    light.scale(p.bulk_factor(nm, self.face, backward, distance));
                }
                if ray.direction.dot(&n) <= 1e-9 {
                    return None;
                }
                let incidence = p.incidence(
                    ray.direction,
                    *light,
                    n,
                    ray.sample,
                    self.number * 4 + self.face,
                    false,
                );
                let event = incidence.glass([a, b], p.film_at(nm), nm);
                inspect(incidence, event);
                let out = if reflect {
                    event.reflected
                } else {
                    event.transmitted?
                };
                ray.direction = out.direction;
                *light = out.light;
            }
            Stop | Blocker | SlitMask => {}
            _ => {
                light.filter_at(p, [point.z / p.half, point.y / p.half], nm, ray.direction);
            }
        }
        Some(())
    }
}
