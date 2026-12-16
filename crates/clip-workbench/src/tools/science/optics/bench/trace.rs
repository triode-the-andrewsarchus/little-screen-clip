//! Geometric optics in a meridional section. Dimensions are millimeters.
//! Angles increase clockwise in the local, y-down canvas coordinates.
use super::light::{Settings, Stokes};
use nalgebra::Vector2;
use serde::{Deserialize, Serialize};
pub(super) type V = Vector2<f64>;
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Source,
    Thin,
    Thick,
    Mirror,
    Prism,
    Stop,
    Plate,
    Flat,
    Slab,
    Filter,
    Slide,
    Polarizer,
    Retarder,
    Rotator,
    Depolarizer,
    Splitter,
    CopyBeam,
    PolarSplit,
    Dichroic,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Emission {
    #[default]
    Collimated,
    Point,
    Photo,
}
use Kind::*;
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq)]
pub(super) struct Part {
    pub kind: Kind,
    #[serde(with = "position")]
    pub pos: V,
    pub light: Settings,
    pub half: f64,
    pub focal: f64,
    pub radius: f64,
    pub thick: f64,
    pub angle: f64,
    pub glass: usize,
    pub emission: Emission,
    pub negative: bool,
    pub apex: f64,
    pub half_angle: f64,
}
mod position {
    use super::*;
    pub fn serialize<S: serde::Serializer>(v: &V, s: S) -> Result<S::Ok, S::Error> {
        [v.x, v.y].serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<V, D::Error> {
        Ok(V::from(<[f64; 2]>::deserialize(d)?))
    }
}
impl Part {
    pub fn new(kind: Kind, x: f64) -> Self {
        let mut light = Settings::default();
        match kind {
            Filter | Dichroic => light.tint = [255, 150, 40],
            Retarder => light.axis = 45.,
            Rotator => light.axis = 30.,
            _ => {}
        }
        Self {
            light,
            kind,
            pos: V::new(x, 0.),
            half: if matches!(kind, Source | Plate) {
                21.
            } else if kind == Stop {
                12.
            } else {
                29.
            },
            focal: 95.,
            radius: 90.,
            thick: 14.,
            angle: if matches!(kind, Flat | Splitter | PolarSplit | CopyBeam | Dichroic) {
                45.
            } else {
                0.
            },
            glass: 0,
            emission: Emission::Collimated,
            negative: false,
            apex: 48.,
            half_angle: 0.4_f64.atan().to_degrees(),
        }
    }
    pub fn name(&self) -> &'static str {
        match self.kind {
            Source => "Source",
            Thin => "Thin lens",
            Thick => "Thick lens",
            Mirror => "Curved mirror",
            Flat => "Plane mirror",
            Slab => "Glass block",
            Filter => "Color filter",
            Slide => "Photo slide",
            Polarizer => "Polarizer",
            Retarder => "Wave plate",
            Rotator => "Optical rotator",
            Depolarizer => "Depolarizer",
            Splitter => "Beam splitter",
            PolarSplit => "Polarizing splitter",
            Dichroic => "Dichroic splitter",
            CopyBeam => "Beam copier",
            Prism => "Prism",
            Stop => "Aperture",
            Plate => "Plate",
        }
    }
    pub fn axis(&self) -> V {
        if self.angle == 0. {
            return V::new(1., 0.);
        }
        let (s, c) = self.angle.to_radians().sin_cos();
        V::new(c, s)
    }
    pub fn tangent(&self) -> V {
        let d = self.axis();
        V::new(-d.y, d.x)
    }
    pub fn world(&self, x: f64, y: f64) -> V {
        self.pos + self.axis() * x + self.tangent() * y
    }
    pub fn curv(&self) -> f64 {
        let radius = self.radius.max(self.half + 0.01);
        if self.negative {
            return -radius;
        }
        if self.kind == Thick {
            let h = (self.thick - 0.2) / 2.;
            if h < self.half {
                return radius.max((self.half * self.half + h * h) / (2. * h));
            }
        }
        radius
    }
    pub fn sag(&self, y: f64) -> f64 {
        let r = self.curv();
        y * y / (r + (r * r - y * y).max(0.).sqrt().copysign(r))
    }
    pub fn triangle(&self) -> [V; 3] {
        let b = 2. * self.half * (self.apex.to_radians() / 2.).tan();
        [
            self.world(0., -self.half),
            self.world(b, self.half),
            self.world(-b, self.half),
        ]
    }
    pub fn launch(&self, t: f64) -> Ray {
        if self.emission == Emission::Photo {
            return self.photo_ray(0., t * self.photo_slope());
        }
        if self.emission == Emission::Point {
            let theta = (t * self.half_angle).to_radians();
            Ray {
                p: self.pos,
                d: self.axis() * theta.cos() + self.tangent() * theta.sin(),
            }
        } else {
            Ray {
                p: self.world(0., t * self.half),
                d: self.axis(),
            }
        }
    }
    pub fn photo_slope(&self) -> f64 {
        self.half_angle.to_radians().tan()
    }
    pub fn photo_ray(&self, row: f64, slope: f64) -> Ray {
        Ray {
            p: self.world(0., row * self.half),
            d: (self.axis() + self.tangent() * slope).normalize(),
        }
    }
    fn cap(&self, ray: Ray, vertex: V, r: f64) -> Option<Hit> {
        let center = vertex + self.axis() * r;
        let q = ray.p - center;
        let proj = q.dot(&ray.d);
        let disc = proj * proj - q.norm_squared() + r * r;
        if disc < 0. {
            return None;
        }
        for distance in [-proj - disc.sqrt(), -proj + disc.sqrt()] {
            if distance <= 1e-6 {
                continue;
            }
            let v = q + ray.d * distance;
            if v.dot(&self.axis()) * r < 0. && v.dot(&self.tangent()).abs() <= self.half {
                return Some(Hit {
                    distance,
                    normal: v.normalize(),
                    rim: false,
                });
            }
        }
        None
    }
    fn hit(&self, ray: Ray) -> Option<Hit> {
        match self.kind {
            Source => None,
            Mirror => self.cap(ray, self.pos, -self.curv()),
            Slab => {
                let x = self.thick / 2.;
                let y = self.half;
                let corners = [
                    self.world(-x, -y),
                    self.world(x, -y),
                    self.world(x, y),
                    self.world(-x, y),
                ];
                (0..4)
                    .filter_map(|i| segment(ray, corners[i], corners[(i + 1) % 4], false))
                    .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
            Thin | Stop | Plate | Flat | Filter | Slide | Polarizer | Retarder | Rotator
            | Depolarizer | Splitter | PolarSplit | Dichroic | CopyBeam => {
                let denom = ray.d.dot(&self.axis());
                if denom.abs() < 1e-10 {
                    return None;
                }
                let distance = (self.pos - ray.p).dot(&self.axis()) / denom;
                let h = (ray.p + ray.d * distance - self.pos)
                    .dot(&self.tangent())
                    .abs();
                let hits = if self.kind == Stop {
                    h >= self.half
                } else {
                    h <= self.half
                };
                (distance > 1e-6 && hits).then_some(Hit {
                    distance,
                    normal: self.axis(),
                    rim: false,
                })
            }
            Thick => {
                let t = self.thick / 2.;
                let rim = t - self.sag(self.half);
                let edge = |h| segment(ray, self.world(-rim, h), self.world(rim, h), true);
                let r = self.curv();
                [
                    self.cap(ray, self.world(-t, 0.), r),
                    self.cap(ray, self.world(t, 0.), -r),
                    edge(self.half),
                    edge(-self.half),
                ]
                .into_iter()
                .flatten()
                .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
            Prism => {
                let tri = self.triangle();
                (0..3)
                    .filter_map(|i| segment(ray, tri[i], tri[(i + 1) % 3], false))
                    .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
        }
    }
}
fn segment(ray: Ray, a: V, b: V, rim: bool) -> Option<Hit> {
    let v = b - a;
    let den = ray.d.perp(&v);
    if den.abs() < 1e-10 {
        return None;
    }
    let distance = (a - ray.p).perp(&v) / den;
    let t = (a - ray.p).perp(&ray.d) / den;
    (distance > 1e-6 && (0.0..=1.).contains(&t)).then(|| Hit {
        distance,
        normal: V::new(-v.y, v.x).normalize(),
        rim,
    })
}
struct Hit {
    distance: f64,
    normal: V,
    rim: bool,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Ray {
    pub p: V,
    pub d: V,
}
pub(super) fn index(glass: usize, nm: f64) -> f64 {
    let l2 = (nm / 1000.).powi(2);
    let data = match glass {
        0 => [
            (1.03961212, 0.00600069867),
            (0.231792344, 0.0200179144),
            (1.01046945, 103.560653),
        ],
        1 => [
            (1.73759695, 0.013188707),
            (0.313747346, 0.0623068142),
            (1.89878101, 155.23629),
        ],
        _ => [
            (0.6961663, 0.0684043_f64.powi(2)),
            (0.4079426, 0.1162414_f64.powi(2)),
            (0.8974794, 9.896161_f64.powi(2)),
        ],
    };
    (1. + data.iter().map(|(b, c)| b * l2 / (l2 - c)).sum::<f64>()).sqrt()
}
fn transmit(ray: &mut Ray, normal: V, ratio: f64) -> bool {
    let v = (ray.d - normal * normal.dot(&ray.d)) * ratio;
    let k = 1. - v.norm_squared();
    if k < 0. {
        ray.d -= 2. * ray.d.dot(&normal) * normal;
        false
    } else {
        ray.d = v + normal * k.sqrt().copysign(ray.d.dot(&normal));
        true
    }
}
#[derive(Clone)]
pub(super) struct Path {
    pub ray: Ray,
    pub light: Stokes,
    pub slides: Vec<(f64, bool)>,
    glass: Option<usize>,
}
impl Path {
    pub fn launch(source: &Part, ray: Ray, row: f64, nm: f64) -> Self {
        Self {
            ray,
            light: Stokes::emit(source, row, nm),
            slides: Vec::new(),
            glass: None,
        }
    }
    fn reflect(&mut self, normal: V) {
        self.ray.d -= 2. * self.ray.d.dot(&normal) * normal;
    }
    fn lens(&mut self, p: &Part, h: f64) {
        let axis = p.axis();
        let tangent = p.tangent();
        let facing = axis.dot(&self.ray.d);
        let slope = tangent.dot(&self.ray.d) / facing.abs()
            - h / if p.negative { -p.focal } else { p.focal };
        self.ray.d = (axis * facing.signum() + tangent * slope).normalize();
    }
    fn refract(&mut self, p: &Part, i: usize, normal: V, nm: f64) {
        let n = p.ior(nm);
        let ratio = if self.glass.is_some() { n } else { 1. / n };
        let cos = self.ray.d.dot(&normal).abs();
        let transmitted = transmit(&mut self.ray, normal, ratio);
        self.light.glass(
            ratio,
            cos,
            transmitted.then(|| self.ray.d.dot(&normal).abs()),
        );
        if transmitted {
            self.glass = self.glass.is_none().then_some(i);
        }
    }
    fn interact(
        &mut self,
        p: &Part,
        i: usize,
        hit: Hit,
        nm: f64,
        branches: &mut Vec<Self>,
    ) -> Option<End> {
        let h = (self.ray.p - p.pos).dot(&p.tangent());
        match p.kind {
            Stop | Source => return Some(End::Blocked),
            Plate => return Some(End::Plate(h / p.half)),
            Thin => self.lens(p, h),
            Mirror | Flat => {
                self.reflect(hit.normal);
                self.light.mirror();
            }
            Thick | Prism | Slab => self.refract(p, i, hit.normal, nm),
            Splitter | CopyBeam | PolarSplit | Dichroic => {
                let mut side = self.clone();
                side.light = self.light.split(p, nm);
                side.reflect(hit.normal);
                if side.light.i > 1e-10 {
                    branches.push(side);
                }
            }
            Slide => self.slides.push((h / p.half, p.negative)),
            _ => self.light.filter(p, h / p.half, nm),
        }
        None
    }
}
pub(super) enum End {
    Escaped,
    Plate(f64),
    Blocked,
}

pub(super) fn trace(scene: &[Part], ray: Ray, nm: f64) -> Option<Ray> {
    let mut escaped = None;
    propagate(
        scene,
        Path::launch(&scene[0], ray, 0., nm),
        nm,
        |_, _, _| {},
        |end, path| {
            if matches!(end, End::Escaped) && escaped.is_none() {
                escaped = Some(path.ray);
            }
        },
    );
    escaped
}
fn nearest(scene: &[Part], ray: Ray) -> Option<(usize, Hit)> {
    scene
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.hit(ray).map(|hit| (i, hit)))
        .min_by(|a, b| a.1.distance.total_cmp(&b.1.distance))
}
// One shared interaction budget bounds cyclic mirror and active splitter networks.
// Finish the straight-through branch before visiting reflected branches.
pub(super) fn propagate(
    scene: &[Part],
    initial: Path,
    nm: f64,
    mut draw: impl FnMut(V, V, f64),
    mut end: impl FnMut(End, &Path),
) {
    let mut pending = Vec::new();
    let mut next = Some(initial);
    let mut budget = 192;
    while let Some(mut path) = next.take() {
        while path.light.i > 1e-10 {
            if budget == 0 {
                return;
            }
            budget -= 1;
            let start = path.ray.p;
            let Some((i, hit)) = nearest(scene, path.ray) else {
                if path.glass.is_none() {
                    draw(start, start + path.ray.d * 50000., path.light.i);
                    end(End::Escaped, &path);
                }
                break;
            };
            let p = &scene[i];
            path.ray.p += path.ray.d * hit.distance;
            draw(start, path.ray.p, path.light.i);
            if hit.rim || path.glass.is_some_and(|other| other != i) {
                break;
            }
            if path.glass.is_some() {
                let t = p.transmission(nm);
                if t < 1. {
                    path.light.scale(t.powf(hit.distance / 10.));
                }
            }
            if let Some(result) = path.interact(p, i, hit, nm, &mut pending) {
                end(result, &path);
                break;
            }
        }
        next = pending.pop();
    }
}
pub(super) fn crossing(a: Ray, b: Ray) -> Option<(V, bool)> {
    let den = a.d.perp(&b.d);
    if den.abs() < 1e-8 {
        return None;
    }
    let t = (b.p - a.p).perp(&b.d) / den;
    Some((a.p + t * a.d, t < 0.))
}
#[cfg(test)]
mod tests {
    use super::*;
    fn image(scene: &[Part], nm: f64) -> (V, bool) {
        let ray = |t| trace(scene, scene[0].launch(t), nm).unwrap();
        crossing(ray(-0.2), ray(0.2)).unwrap()
    }
    #[test]
    fn mirror_thin_and_virtual_images() {
        let mut scene = [Part::new(Source, 0.), Part::new(Thin, 100.)];
        assert!((image(&scene, 550.).0.x - 195.).abs() < 1e-6);
        scene[1].negative = true;
        assert!(image(&scene, 550.).1);
        scene[1] = Part::new(Mirror, 100.);
        assert!((image(&scene, 550.).0.x - 55.).abs() < 0.1);
        scene[1] = Part::new(Thin, 65.);
        scene[0].emission = Emission::Point;
        assert!(image(&scene, 550.).1);
    }
    #[test]
    fn glass_dispersion_and_thick_lens() {
        for (i, n) in [1.5168, 1.78472, 1.45846].into_iter().enumerate() {
            assert!((index(i, 587.56) - n).abs() < 0.00005);
        }
        let scene = [Part::new(Source, 0.), Part::new(Thick, 120.)];
        assert!(image(&scene, 486.).0.x < image(&scene, 656.).0.x);
    }
    #[test]
    fn prism_angle_dispersion_and_aperture_stop() {
        let source = Part::new(Source, 10.);
        let prism = Part::new(Prism, 120.);
        let [a, b, c] = prism.triangle();
        assert!(((b - a).angle(&(c - a)).to_degrees() - prism.apex).abs() < 1e-8);
        let bend = |nm| trace(&[source, prism], source.launch(0.), nm).unwrap().d.y;
        assert!(bend(486.) > bend(656.) && bend(656.) > 0.);
        let stop = Part::new(Stop, 40.);
        for (t, passes) in [(0., true), (1., false)] {
            assert_eq!(
                trace(&[source, stop], source.launch(t), 550.).is_some(),
                passes
            );
        }
    }
}
