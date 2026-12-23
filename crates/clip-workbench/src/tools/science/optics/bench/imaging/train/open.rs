//! Non-sequential full-field paths. Each interaction finds the next physical
//! surface in the outgoing direction, including after a fold or a split.
use super::super::super::{
    Emission,
    branch::{Budget, Mode},
    crystal,
    detector::History,
    fresnel, trace,
};
use super::*;

#[derive(Clone)]
struct Beam {
    ray: Ray,
    light: Stokes,
    glass: Option<usize>,
    transit: Option<crystal::Transit>,
    index: f64,
    prior: Option<usize>,
    route: u64,
    depth: usize,
    mode: Mode,
    slides: Vec<(V, bool)>,
}

pub(in super::super) struct Arrival {
    pub hit: Hit,
    pub legs: Vec<Leg>,
    pub route: u64,
    pub slides: Vec<(V, bool)>,
}

struct Contact {
    distance: f64,
    point: Vec3,
    normal: Vec3,
    facet: usize,
}

impl Surface<'_> {
    fn contact(&self, ray: Ray) -> Option<Contact> {
        let p = self.part;
        let start = self.local(ray.point - self.origin);
        let d = self.local(ray.direction);
        let (distance, normal, facet) = match p.kind {
            Thick | Mirror | Thin => {
                let (t, n) = self.profile.intersect(start, d, p.half, self.form)?;
                (t, self.vector(n), 0)
            }
            // These components have a user-defined vertical profile, extruded
            // along Z. Intersect its section but keep the true 3D path length.
            Prism | GlassShape | Fresnel | Retroreflector | Grin => {
                let hit = p.hit(trace::Ray {
                    p: ray.point.xy(),
                    d: ray.direction.xy(),
                })?;
                (hit.distance, hit.normal.push(0.), hit.face.unwrap_or(0))
            }
            _ => {
                if d.x.abs() < 1e-10 {
                    return None;
                }
                let t = -start.x / d.x;
                if t <= 1e-6 {
                    return None;
                }
                let h = start.y + t * d.y;
                if !matches!(p.kind, Stop | Blocker | SlitMask) && h.abs() > p.half + 1e-8 {
                    return None;
                }
                (t, self.axis, 0)
            }
        };
        Some(Contact {
            distance,
            point: start + d * distance,
            normal,
            facet,
        })
    }
}

impl Beam {
    fn visit(&mut self, number: usize, facet: usize, reflected: bool) {
        // Field interpolation must never join different branches or facets.
        let tag = ((number as u64) << 16) ^ ((facet as u64) << 1) ^ u64::from(reflected);
        self.route = self.route.wrapping_mul(0x100000001b3) ^ (tag + 1);
    }
    fn crystal_arm(&mut self, surface: Surface<'_>, facet: usize, d: crystal::Departure) {
        self.ray.direction = d.out.direction;
        self.light = d.out.light;
        self.index = d.index;
        self.glass = d.transit.map(|_| surface.number);
        self.transit = d.transit;
        // A crystal can have two different transmitted landing maps at
        // the same surface. Keep their meshes separate through exit.
        if let Some(t) = d.transit {
            self.visit(
                super::super::super::MAX_PARTS * 4 + t.mode as usize,
                0,
                false,
            );
        }
        self.visit(surface.number * 4 + surface.face, facet, d.reflected);
    }

    fn refract_crystal(
        &mut self,
        s: Surface<'_>,
        hit: &Contact,
        nm: f64,
        pending: &mut Vec<Self>,
    ) -> Option<()> {
        if self.glass.is_some_and(|other| other != s.number) {
            return None;
        }
        let c = crystal::Contact::new(s.part, nm, self.ray.direction, hit.normal, self.transit)?;
        let mut arms = c.branch(self.light, self.mode, self.ray.sample, self.depth)?;
        let first = arms.next()?;
        for arm in arms {
            let mut b = self.clone();
            b.crystal_arm(s, hit.facet, arm);
            pending.push(b);
        }
        self.crystal_arm(s, hit.facet, first);
        Some(())
    }

    fn glass_edge(
        &mut self,
        s: Surface<'_>,
        hit: &Contact,
        nm: f64,
        pending: &mut Vec<Self>,
        leg: Option<&mut Leg>,
    ) -> Option<bool> {
        let p = s.part;
        let d = self.ray.direction;
        let media = if matches!(p.kind, Thick | Slab) {
            let (a, b) = s.media(nm);
            if d.dot(&hit.normal) < 0. {
                [b, a]
            } else {
                [a, b]
            }
        } else {
            p.interface_media(self.ray.point.xy(), self.glass.is_some(), nm)?
        };
        if self.glass.is_some() {
            self.light
                .scale(p.bulk_factor(nm, s.face, d.dot(&hit.normal) < 0., hit.distance));
        }
        let incidence = p.incidence(
            d,
            self.light,
            hit.normal,
            self.ray.sample,
            self.depth,
            false,
        );
        let event = incidence.glass(media, p.film_at(nm), nm);
        if let Some(leg) = leg {
            leg.inspect(
                incidence,
                event,
                matches!(p.kind, Thick | Slab).then_some(s.face),
            );
        }
        let (out, reflected, side) = event.choose(self.mode, self.ray.sample, self.depth);
        if let Some(arm) = side {
            let mut b = self.clone();
            b.ray.direction = arm.direction;
            b.light = arm.light;
            b.visit(s.number * 4 + s.face, hit.facet, true);
            pending.push(b);
        }
        self.ray.direction = out.direction;
        self.light = out.light;
        if !reflected {
            self.glass = (media[1] != 1.).then_some(s.number);
            self.index = media[1];
        }
        Some(reflected)
    }
    fn cross(
        &mut self,
        s: Surface<'_>,
        hit: Contact,
        nm: f64,
        pending: &mut Vec<Self>,
        leg: Option<&mut Leg>,
    ) -> Option<()> {
        let p = s.part;
        let facet = hit.facet;
        let backward = self.ray.direction.dot(&hit.normal) < 0.;
        let mut returned = false;
        match p.kind {
            Mirror | Flat | Retroreflector => {
                let incidence = p.incidence(
                    self.ray.direction,
                    self.light,
                    hit.normal,
                    self.ray.sample,
                    self.depth,
                    false,
                );
                let event = incidence.mirror(p, nm);
                if let Some(leg) = leg {
                    leg.inspect(incidence, event, None);
                }
                self.ray.direction = event.reflected.direction;
                self.light = event.reflected.light;
                returned = true;
            }
            Splitter | PolarSplit | Dichroic | CopyBeam => {
                let mut reflected = self.clone();
                let side = p.split_ports(self.ray.direction, hit.normal, &mut self.light, nm);
                reflected.ray.direction = side.direction;
                reflected.light = side.light;
                reflected.visit(s.number * 4 + s.face, facet, true);
                if reflected.light.i > 1e-10 {
                    pending.push(reflected);
                }
            }
            Slide => self
                .slides
                .push((V::new(hit.point.z, hit.point.y) / p.half, p.negative)),
            Grating | Diffuser => s.scatter(&mut self.ray, &mut self.light, nm)?,
            Thick | Slab | Prism | GlassShape if p.crystal.is_some() => {
                return self.refract_crystal(s, &hit, nm, pending);
            }
            Thick | Slab | Prism | GlassShape | Fresnel | Grin => {
                returned = self.glass_edge(s, &hit, nm, pending, leg)?;
            }
            _ => {
                s.interact(
                    &mut self.ray,
                    &mut self.light,
                    nm,
                    (backward, false),
                    (hit.point, hit.normal, hit.distance),
                    |_, _| {},
                )?;
            }
        }
        self.visit(s.number * 4 + s.face, facet, returned);
        Some(())
    }
}

// Locate a projector's pupil in its own coordinate frame. Unfold the
// chief ray through plane mirrors to aim at a virtual copy of the pupil.
// The actual rays still interact with every surface in physical space.
fn entrance<'a>(source: &Part, surfaces: &[Surface<'a>]) -> Option<(usize, Surface<'a>)> {
    let mut ray = Ray {
        point: source.pos.push(0.),
        direction: source.axis().push(0.),
        sample: 0.,
    };
    let mut folds: Vec<(Vec3, Vec3)> = Vec::new();
    for _ in 0..=surfaces.len() {
        let (i, s, hit) = surfaces
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s.part.kind, Thin | Thick | Stop | Mirror | Flat))
            .filter_map(|(i, s)| Some((i, *s, s.contact(ray)?)))
            .min_by(|a, b| a.2.distance.total_cmp(&b.2.distance))?;
        if s.part.kind != Flat {
            let mut target = s;
            for (origin, n) in folds.into_iter().rev() {
                target.origin -= n * (2. * (target.origin - origin).dot(&n));
                target.tangent -= n * (2. * target.tangent.dot(&n));
            }
            return Some((i, target));
        }
        folds.push((s.origin, s.axis));
        ray.point += hit.distance * ray.direction;
        ray.direction -= s.axis * (2. * s.axis.dot(&ray.direction));
    }
    None
}

impl<'a> Train<'a> {
    pub(in super::super) fn open(
        scene: &'a [Part],
        source: &'a Part,
        plate: &'a Part,
        settings: &'a Settings,
    ) -> Self {
        let mut surfaces = Vec::new();
        for (i, p) in scene.iter().enumerate() {
            if !p.muted && !matches!(p.kind, Source | Probe) {
                expand(&mut surfaces, p, i);
            }
        }
        let (pupil, aim) =
            entrance(source, &surfaces).map_or((surfaces.len(), None), |(i, s)| (i, Some(s)));
        Self {
            source,
            plate,
            surfaces,
            settings,
            pupil,
            aim,
        }
    }
    pub(in super::super) fn open_gain(&self) -> f64 {
        if !self.source.is_photo_source() {
            return self.source.half / self.plate.half;
        }
        let slope = self.aim.map_or(self.source.photo_slope(), |s| {
            let d = (s.origin.xy() - self.source.pos).dot(&self.source.axis());
            (s.part.half / d).min(self.source.photo_slope())
        });
        (slope * 140. / 29.).powi(2)
    }
    pub(in super::super) fn emit(&self, obj: V, sample: V, depth: f64) -> Option<Ray> {
        let p = self.source;
        let axis = p.axis().push(0.);
        let mut point = p.world(depth, obj.y).push(obj.x);
        let direction = match p.emission {
            Emission::Photo => {
                if let Some(s) = self.aim {
                    (s.position(sample * s.part.half) - point).try_normalize(1e-9)?
                } else {
                    (axis
                        + p.tangent().push(0.) * (sample.y * p.photo_slope())
                        + Vec3::z() * (sample.x * p.photo_slope()))
                    .normalize()
                }
            }
            Emission::Point => {
                point = p.pos.push(0.);
                (axis
                    + (p.tangent().push(0.) * obj.y + Vec3::z() * obj.x)
                        * (p.photo_slope() / p.half))
                    .normalize()
            }
            Emission::SingleRay => {
                point = p.pos.push(0.);
                axis
            }
            Emission::Collimated => axis,
        };
        if direction.dot(&axis) < p.half_angle.to_radians().cos() {
            return None;
        }
        Some(Ray {
            point,
            direction,
            sample: sample.norm_squared().fract(),
        })
    }
    fn nearest(&self, ray: Ray) -> Option<(usize, Contact)> {
        self.surfaces
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.contact(ray).map(|hit| (i, hit)))
            .min_by(|a, b| a.1.distance.total_cmp(&b.1.distance))
    }
    // Between two gradient boundaries there is no straight ray to query.
    // Integrate to the next face, then use the shared coating/Fresnel event.
    fn advance(
        &self,
        b: &mut Beam,
        nm: f64,
        budget: &mut Budget,
        history: &mut Option<History>,
    ) -> Option<(usize, Contact)> {
        if let Some(owner) = b.glass
            && let Some((i, s)) = self
                .surfaces
                .iter()
                .enumerate()
                .find(|(_, s)| s.number == owner && s.part.kind == Grin)
        {
            let mut length = 0.;
            let mut append = |step: clip_optics::gradient::Segment, part| {
                if let Some(history) = history.as_mut() {
                    let mut light = b.light;
                    light.rotate(fresnel::angle(step.direction, step.axis));
                    light.scale(s.part.glass_transmission(nm, 0).powf(length / 10.));
                    length += step.length_mm;
                    b.prior = Some(history.record(
                        b.prior,
                        Leg {
                            start: s.origin + s.vector(step.start),
                            end: s.origin + s.vector(step.end),
                            direction: s.vector(step.direction),
                            part,
                            light,
                            opl_mm: step.opl_mm,
                            interface: None,
                        },
                    ));
                }
            };
            let exit = s.part.gradient(nm).ok()?.traverse(
                s.local(b.ray.point - s.origin),
                s.local(b.ray.direction),
                s.part.grin_steps,
                &mut budget.gradient_steps,
                |step| append(step, None),
            )?;
            append(exit.last, Some(s.number));
            b.light.rotate(exit.rotation_deg);
            b.ray.point = s.origin + s.vector(exit.last.end);
            b.ray.direction = s.vector(exit.direction);
            let hit = Contact {
                distance: exit.length_mm,
                point: exit.last.end,
                normal: s.vector(exit.normal),
                facet: 0,
            };
            return Some((i, hit));
        }
        let (i, hit) = self.nearest(b.ray)?;
        let start = b.ray.point;
        b.ray.point += b.ray.direction * hit.distance;
        if let Some(history) = history {
            b.prior = Some(history.record(
                b.prior,
                Leg {
                    start,
                    end: b.ray.point,
                    direction: b.ray.direction,
                    part: Some(self.surfaces[i].number),
                    light: b.light,
                    opl_mm: hit.distance * b.index,
                    interface: None,
                },
            ));
        }
        Some((i, hit))
    }
    pub(in super::super) fn arrivals(
        &self,
        ray: Ray,
        nm: f64,
        light: Stokes,
        receive: impl FnMut(Arrival),
    ) {
        self.branch(ray, nm, light, None, receive);
    }

    pub(in super::super) fn replay(
        &self,
        ray: Ray,
        nm: f64,
        light: Stokes,
        route: u64,
    ) -> Option<Arrival> {
        let mut found = None;
        self.branch(ray, nm, light, Some(route), |a| found = Some(a));
        found
    }
    fn branch(
        &self,
        ray: Ray,
        nm: f64,
        light: Stokes,
        route: Option<u64>,
        mut receive: impl FnMut(Arrival),
    ) {
        let mut history = route.map(|_| History::default());
        let mut stack = vec![Beam {
            ray,
            light,
            glass: None,
            transit: None,
            index: 1.,
            prior: None,
            route: 0,
            depth: 0,
            mode: self.source.limits.image,
            slides: vec![],
        }];
        let mut budget = Budget::new(self.source.limits, light.i);
        while let Some(mut b) = stack.pop() {
            while b.light.i > budget.cutoff {
                if !budget.step() {
                    return;
                }
                b.depth += 1;
                let Some((i, hit)) = self.advance(&mut b, nm, &mut budget, &mut history) else {
                    break;
                };
                let s = self.surfaces[i];
                if b.glass.is_some_and(|owner| owner != s.number) || !self.admits(i, hit.point) {
                    break;
                }
                if s.part.kind == Plate {
                    if route.is_some_and(|r| r != b.route) {
                        break;
                    }
                    let d = s.local(b.ray.direction);
                    let hit = Hit {
                        point: V::new(hit.point.z, hit.point.y),
                        slope: V::new(d.z, d.y) / d.x,
                        light: b.light,
                    };
                    receive(Arrival {
                        hit,
                        legs: history
                            .as_ref()
                            .map(|h| h.chain(b.prior))
                            .unwrap_or_default(),
                        slides: b.slides,
                        route: b.route,
                    });
                    if route.is_some() {
                        return;
                    }
                    break;
                }
                let start = stack.len();
                let leg = history.as_mut().zip(b.prior).map(|(h, i)| h.leg(i));
                if b.cross(s, hit, nm, &mut stack, leg).is_none() {
                    break;
                }
                budget.admit(&mut stack, start, |p| p.light.i);
            }
        }
    }
}
