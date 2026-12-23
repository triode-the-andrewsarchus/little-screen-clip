//! Geometric optics in a meridional section. Dimensions are millimeters.
//! Angles increase clockwise in the local, y-down canvas coordinates.
mod gradient;
use super::branch::{Budget, Limits, Mode};
#[cfg(test)]
use super::catalog::index;
use super::crystal::{self, Contact, Departure, Transit};
use super::fresnel::{Incidence, Outcome, Scatter};
use super::lens::{Prescription, Vec3};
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
    Retroreflector,
    Prism,
    GlassShape,
    Grin,
    Fresnel,
    Stop,
    Blocker,
    SlitMask,
    Grating,
    Diffuser,
    Probe,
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
    SingleRay,
}
use Kind::*;
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub(super) struct Part {
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<Prescription>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_glass: Option<super::custom_glass::CustomGlass>,
    #[serde(default)]
    pub group: u8,
    #[serde(with = "position")]
    pub pos: V,
    pub light: Settings,
    #[serde(default = "Limits::legacy")]
    pub limits: Limits,
    #[serde(default)]
    pub finish: super::material::Finish,
    #[serde(default, skip_serializing_if = "super::material::Spectra::empty")]
    pub spectra: super::material::Spectra,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crystal: Option<crystal::Plate>,
    pub half: f64,
    pub focal: f64,
    pub radius: f64,
    pub thick: f64,
    pub angle: f64,
    pub glass: usize,
    #[serde(default)]
    pub index_offset: f64,
    /// Fractional correction shared by every glass in a traced assembly.
    #[serde(skip)]
    pub air_shift: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default)]
    pub film: super::imaging::Stack,
    pub emission: Emission,
    pub negative: bool,
    pub apex: f64,
    pub half_angle: f64,
    #[serde(default = "default_grating_lines")]
    pub grating_lines: f64,
    #[serde(default = "default_grating_orders")]
    pub grating_orders: u8,
    #[serde(default)]
    pub grating_reflective: bool,
    #[serde(default = "default_diffuser_spread")]
    pub diffuser_spread: f64,
    #[serde(default = "default_diffuser_rays")]
    pub diffuser_rays: u8,
    #[serde(default = "default_diffuser_transmission")]
    pub diffuser_transmission: f64,
    #[serde(default)]
    pub mirror_conic: f64,
    #[serde(default)]
    pub filter_grad: bool,
    #[serde(default = "default_white_tint")]
    pub filter_tint_b: [u8; 3],
    #[serde(default = "default_one")]
    pub filter_density_a: f64,
    #[serde(default = "default_grad_end")]
    pub filter_density_b: f64,
    #[serde(default = "default_slit_count")]
    pub slit_count: u8,
    #[serde(default = "default_slit_duty")]
    pub slit_duty: f64,
    #[serde(default)]
    pub slit_invert: bool,
    #[serde(default)]
    pub grin_profile: super::grin::GrinProfile,
    #[serde(default = "default_grin_delta")]
    pub grin_delta: f64,
    #[serde(default = "super::grin::resolution")]
    pub grin_steps: usize,
    #[serde(default = "default_fresnel_zones")]
    pub fresnel_zones: u8,
}
pub(super) fn default_grin_delta() -> f64 {
    0.15
}
fn default_fresnel_zones() -> u8 {
    8
}
fn default_slit_count() -> u8 {
    5
}
fn default_slit_duty() -> f64 {
    0.45
}
fn default_white_tint() -> [u8; 3] {
    [255; 3]
}
fn default_one() -> f64 {
    1.0
}
fn default_grad_end() -> f64 {
    0.15
}
fn default_grating_lines() -> f64 {
    500.
}
fn default_grating_orders() -> u8 {
    1
}
fn default_diffuser_spread() -> f64 {
    22.
}
fn default_diffuser_rays() -> u8 {
    5
}
fn default_diffuser_transmission() -> f64 {
    0.85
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
            limits: Limits::default(),
            finish: Default::default(),
            spectra: Default::default(),
            crystal: None,
            lens: None,
            custom_glass: (kind == GlassShape).then(Default::default),
            group: 0,
            kind,
            pos: V::new(x, 0.),
            half: if matches!(kind, Source | Plate) {
                21.
            } else if matches!(kind, Stop | Blocker) {
                12.
            } else {
                29.
            },
            focal: 95.,
            radius: 90.,
            thick: if kind == Grin { 38. } else { 14. },
            angle: if matches!(kind, Flat | Splitter | PolarSplit | CopyBeam | Dichroic) {
                45.
            } else {
                0.
            },
            glass: 0,
            index_offset: 0.,
            air_shift: 0.,
            muted: false,
            film: Default::default(),
            emission: Emission::Collimated,
            negative: false,
            apex: 48.,
            half_angle: 0.4_f64.atan().to_degrees(),
            grating_lines: default_grating_lines(),
            grating_orders: default_grating_orders(),
            grating_reflective: false,
            diffuser_spread: default_diffuser_spread(),
            diffuser_rays: default_diffuser_rays(),
            diffuser_transmission: default_diffuser_transmission(),
            mirror_conic: 0.,
            filter_grad: false,
            filter_tint_b: default_white_tint(),
            filter_density_a: default_one(),
            filter_density_b: default_grad_end(),
            slit_count: default_slit_count(),
            slit_duty: default_slit_duty(),
            slit_invert: false,
            grin_profile: Default::default(),
            grin_delta: default_grin_delta(),
            grin_steps: super::grin::resolution(),
            fresnel_zones: default_fresnel_zones(),
        }
    }
    pub fn name(&self) -> &'static str {
        match self.kind {
            Source => "Source",
            Thin => "Thin lens",
            Thick if self.crystal.is_some() => "Crystal lens",
            Thick => "Thick lens",
            Mirror => "Curved mirror",
            Retroreflector => "Retroreflector",
            Flat => "Plane mirror",
            Slab if self.crystal.is_some() => {
                if self.crystal.is_some_and(|c| c.material.is_biaxial()) {
                    "Biaxial crystal"
                } else {
                    "Uniaxial crystal"
                }
            }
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
            Prism if self.crystal.is_some() => "Crystal prism",
            Prism => "Prism",
            GlassShape if self.crystal.is_some() => "Crystal shape",
            GlassShape => "Custom glass",
            Grin => "GRIN glass",
            Fresnel => "Fresnel lens",
            Stop => "Aperture",
            Blocker => "Blocker",
            SlitMask => "Slit mask / gobo",
            Grating => "Diffraction grating",
            Diffuser => "Diffuser",
            Probe => "Beam probe",
            Plate => "Plate",
        }
    }
    pub fn is_photo_source(&self) -> bool {
        self.kind == Source && self.emission == Emission::Photo && !self.muted
    }
    pub fn active_photo(parts: &[Self]) -> Option<&Self> {
        parts.iter().find(|p| p.is_photo_source())
    }
    /// Thin lenses store a positive distance and a separate diverging flag.
    pub fn signed_focal(&self) -> f64 {
        if self.negative {
            -self.focal
        } else {
            self.focal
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
        let min = if self.kind == Mirror && self.mirror_conic > 0. {
            self.half * (1. + self.mirror_conic).sqrt()
        } else {
            self.half
        };
        let radius = self.radius.max(min + 0.01);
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
    pub fn fresnel_outline(&self) -> Vec<V> {
        let base = (self.thick * 0.4).clamp(1.2, 16.);
        let x_back = -0.5 * base;
        let x_front = 0.5 * base;
        let zones = self.fresnel_zones.clamp(2, 32) as usize;
        let m = 2 * zones;
        let dy = 2. * self.half / m as f64;
        let f = if self.negative {
            -self.focal
        } else {
            self.focal
        };
        let n = self.ior(587.56).max(1.05);
        let mut pts = Vec::with_capacity(m * 2 + 2);
        pts.push(V::new(x_back, -self.half));
        for j in 0..m {
            let y0 = -self.half + j as f64 * dy;
            let y1 = y0 + dy;
            let ym = 0.5 * (y0 + y1);
            let hyp = ym.hypot(f).max(1e-6);
            let sin_t = (ym / hyp) * f.signum();
            let cos_t = f.abs() / hyp;
            let tan_a = (sin_t / (n - cos_t).max(0.05)).clamp(-2.0, 2.0);
            let dx_dy = -tan_a;
            let depth = (dx_dy.abs() * dy).min(self.thick * 1.5);
            if dx_dy <= 0. {
                pts.push(V::new(x_front + depth, y0));
                pts.push(V::new(x_front, y1));
            } else {
                pts.push(V::new(x_front, y0));
                pts.push(V::new(x_front + depth, y1));
            }
        }
        pts.push(V::new(x_back, self.half));
        pts
    }
    pub fn supports_crystal(&self) -> bool {
        matches!(self.kind, Slab | Thick | Prism | GlassShape) && self.lens.is_none()
    }
    pub fn sag(&self, y: f64) -> f64 {
        let r = self.curv();
        if self.kind == Mirror && self.mirror_conic != 0. {
            let c = 1. / r;
            let k = self.mirror_conic;
            let disc = (1. - (1. + k) * c * c * y * y).max(0.).sqrt();
            return c * y * y / (1. + disc);
        }
        y * y / (r + (r * r - y * y).max(0.).sqrt().copysign(r))
    }
    pub fn slit_mask_blocks(&self, y_local: f64) -> bool {
        if y_local.abs() > self.half {
            return true;
        }
        let u = ((y_local + self.half) / (2. * self.half.max(1e-6))).clamp(0., 1.);
        let phase = (u * f64::from(self.slit_count.clamp(1, 24))).fract();
        let open = (phase - 0.5).abs() <= 0.5 * self.slit_duty.clamp(0.05, 0.95);
        if self.slit_invert { open } else { !open }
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
        if self.emission == Emission::SingleRay {
            return Ray {
                p: self.pos,
                d: self.axis(),
            };
        }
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
        self.half_angle.min(85.).to_radians().tan()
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
                    face: None,
                });
            }
        }
        None
    }
    fn conic_mirror_hit(&self, ray: Ray) -> Option<Hit> {
        let r = self.curv();
        if self.mirror_conic == 0. {
            return self.cap(ray, self.pos, -r);
        }
        let axis = self.axis();
        let tangent = self.tangent();
        let delta = ray.p - self.pos;
        let px = delta.dot(&axis);
        let py = delta.dot(&tangent);
        let dx = ray.d.dot(&axis);
        let dy = ray.d.dot(&tangent);
        let c = 1. / r;
        let k = self.mirror_conic;
        let a = (1. + k) * c * dx * dx + c * dy * dy;
        let b = 2. * ((1. + k) * c * px * dx + dx + c * py * dy);
        let cc = (1. + k) * c * px * px + 2. * px + c * py * py;
        let mut ts = [None, None];
        if a.abs() < 1e-12 {
            if b.abs() >= 1e-12 {
                ts[0] = Some(-cc / b);
            }
        } else {
            let disc = b * b - 4. * a * cc;
            if disc >= 0. {
                let s = disc.sqrt();
                ts[0] = Some((-b - s) / (2. * a));
                ts[1] = Some((-b + s) / (2. * a));
            }
        }
        let mut best: Option<Hit> = None;
        for t in ts.into_iter().flatten() {
            if t <= 1e-6 {
                continue;
            }
            let x = px + t * dx;
            let y = py + t * dy;
            if y.abs() > self.half + 1e-9 || 1. - (1. + k) * c * c * y * y <= 1e-12 {
                continue;
            }
            if (x + self.sag(y)).abs() > 1e-3 {
                continue;
            }
            let n_local = V::new(1. + (1. + k) * c * x, c * y).normalize();
            let normal = (axis * n_local.x + tangent * n_local.y).normalize();
            if best.as_ref().is_none_or(|hit| t < hit.distance) {
                best = Some(Hit {
                    distance: t,
                    normal,
                    rim: false,
                    face: None,
                });
            }
        }
        best
    }
    fn prescription_hit(&self, ray: Ray, lens: &Prescription) -> Option<Hit> {
        let axis = self.axis();
        let tangent = self.tangent();
        let local = |v: V| Vec3::new(v.dot(&axis), v.dot(&tangent), 0.);
        let origin = local(ray.p - self.pos);
        let dir = local(ray.d);
        let faces = (0..=lens.layers).filter_map(|i| {
            let vertex = Vec3::x() * lens.vertex(i, self.thick);
            let (distance, n) =
                lens.faces[i].intersect(origin - vertex, dir, self.half, lens.form)?;
            Some(Hit {
                distance,
                normal: axis * n.x + tangent * n.y,
                rim: false,
                face: Some(i),
            })
        });
        let edges = [self.half, -self.half].into_iter().filter_map(|y| {
            let a = lens.section(self, 0, y)?;
            let b = lens.section(self, lens.layers, y)?;
            segment(ray, self.world(a, y), self.world(b, y), true)
        });
        faces
            .chain(edges)
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }
    /// Forward crossing of the component plane before aperture clipping.
    /// Wave envelopes may intersect a part even when their center is dark.
    pub(super) fn plane_crossing(&self, ray: Ray) -> Option<(f64, f64)> {
        let normal = self.axis();
        let denom = ray.d.dot(&normal);
        if denom.abs() < 1e-10 {
            return None;
        }
        let distance = (self.pos - ray.p).dot(&normal) / denom;
        if distance <= 1e-6 {
            return None;
        }
        let height = (ray.p + ray.d * distance - self.pos).dot(&self.tangent());
        Some((distance, height))
    }
    pub(super) fn hit(&self, ray: Ray) -> Option<Hit> {
        if self.muted {
            return None;
        }
        match self.kind {
            Source | Probe => None,
            Mirror => self.conic_mirror_hit(ray),
            Retroreflector => {
                let a = self.world(0., -self.half);
                let b = self.world(self.half, 0.);
                let c = self.world(0., self.half);
                segment(ray, a, b, false)
                    .map(|mut h| {
                        h.face = Some(0);
                        h
                    })
                    .into_iter()
                    .chain(segment(ray, b, c, false).map(|mut h| {
                        h.face = Some(1);
                        h
                    }))
                    .min_by(|u, v| u.distance.total_cmp(&v.distance))
            }
            Slab | Grin => {
                let x = self.thick / 2.;
                let y = self.half;
                let corners = [
                    self.world(-x, -y),
                    self.world(x, -y),
                    self.world(x, y),
                    self.world(-x, y),
                ];
                (0..4)
                    .filter_map(|i| {
                        segment(ray, corners[i], corners[(i + 1) % 4], false).map(|mut h| {
                            h.face = Some(i);
                            h
                        })
                    })
                    .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
            Thin | Stop | Blocker | SlitMask | Grating | Diffuser | Plate | Flat | Filter
            | Slide | Polarizer | Retarder | Rotator | Depolarizer | Splitter | PolarSplit
            | Dichroic | CopyBeam => {
                let (distance, h_signed) = self.plane_crossing(ray)?;
                let hits = match self.kind {
                    Stop => h_signed.abs() >= self.half,
                    SlitMask => self.slit_mask_blocks(h_signed),
                    _ => h_signed.abs() <= self.half,
                };
                hits.then_some(Hit {
                    distance,
                    normal: self.axis(),
                    rim: false,
                    face: None,
                })
            }
            Thick => {
                if let Some(lens) = &self.lens {
                    return self.prescription_hit(ray, lens);
                }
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
                    .filter_map(|i| {
                        segment(ray, tri[i], tri[(i + 1) % 3], false).map(|mut h| {
                            h.face = Some(i);
                            h
                        })
                    })
                    .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
            Fresnel => {
                let pts = self.fresnel_outline();
                let n = pts.len();
                (0..n)
                    .filter_map(|i| {
                        segment(
                            ray,
                            self.world(pts[i].x, pts[i].y),
                            self.world(pts[(i + 1) % n].x, pts[(i + 1) % n].y),
                            false,
                        )
                        .map(|mut h| {
                            h.face = Some(i);
                            h
                        })
                    })
                    .min_by(|a, b| a.distance.total_cmp(&b.distance))
            }
            GlassShape => {
                let shape = self.custom_glass.as_ref()?;
                let axis = self.axis();
                let tangent = self.tangent();
                let delta = ray.p - self.pos;
                let local_origin = V::new(delta.dot(&axis), delta.dot(&tangent));
                let local_dir = V::new(ray.d.dot(&axis), ray.d.dot(&tangent));
                let (distance, n_local, facet) = shape.intersect_facet(local_origin, local_dir)?;
                Some(Hit {
                    distance,
                    normal: (axis * n_local.x + tangent * n_local.y).normalize(),
                    rim: false,
                    face: Some(facet),
                })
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
        face: None,
    })
}
pub(super) struct Hit {
    pub distance: f64,
    pub normal: V,
    rim: bool,
    pub face: Option<usize>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ray {
    pub p: V,
    pub d: V,
}
// Inverse CDF of a Gaussian truncated to the diffuser's angular spread.
// Tabulate once for both the section plate and the full-field camera.
pub(super) fn scatter_angle(sample: f64) -> f64 {
    static CDF: std::sync::OnceLock<Vec<f64>> = std::sync::OnceLock::new();
    let cdf = CDF.get_or_init(|| {
        let mut v = vec![0.];
        for i in 0..512 {
            let offset = ((i as f64 + 0.5) / 256. - 1.) / 0.55;
            v.push(v[i] + (-0.5 * offset * offset).exp());
        }
        v
    });
    let target = sample * cdf[512];
    let i = cdf.partition_point(|v| *v < target).clamp(1, 512);
    let t = (target - cdf[i - 1]) / (cdf[i] - cdf[i - 1]);
    (i as f64 - 1. + t) / 256. - 1.
}

fn orders(p: &Part, nm: f64, y: f64, z: f64) -> impl Iterator<Item = (f64, f64)> {
    let max = i32::from(p.grating_orders.min(3));
    let step = nm * p.grating_lines.max(1.) / 1_000_000.;
    (-max..=max).filter_map(move |m| {
        let sin = y + f64::from(m) * step;
        let power = if m == 0 {
            0.45
        } else {
            0.55 / f64::from(m * m)
        };
        (sin * sin + z * z < 0.999_f64.powi(2)).then_some((power, sin))
    })
}

pub(super) fn sample_order(p: &Part, nm: f64, y: f64, z: f64, sample: f64) -> Option<f64> {
    let mut pick = sample * orders(p, nm, y, z).map(|(w, _)| w).sum::<f64>();
    orders(p, nm, y, z).find_map(|(w, sin)| {
        pick -= w;
        (pick <= 0.).then_some(sin)
    })
}

#[derive(Clone)]
pub(super) struct Path {
    pub ray: Ray,
    pub light: Stokes,
    pub slides: Vec<(f64, bool)>,
    // Diagram rays use the ends of the fan. Photometric integration sweeps
    // the interior of each angular stratum across successive source samples.
    pub scatter_phase: Option<f64>,
    glass: Option<usize>,
    transit: Option<Transit>,
    medium: f64,
    limits: Limits,
    pub mode: Mode,
    pub sample: f64,
    depth: usize,
    opl: f64,
    pub parent: Option<usize>,
}
impl Path {
    pub fn launch(source: &Part, ray: Ray, row: f64, nm: f64) -> Self {
        let mut light = Stokes::emit(source, row, nm);
        light.scale(source.angular_radiance(source.axis().dot(&ray.d)));
        Self {
            ray,
            light,
            slides: Vec::new(),
            scatter_phase: None,
            glass: None,
            transit: None,
            medium: 1.,
            limits: source.limits,
            mode: if source.limits.diagram {
                Mode::Enumerate
            } else {
                Mode::Direct
            },
            sample: ((row + 1.) * 0.5).clamp(0., 1.),
            depth: 0,
            opl: 0.,
            parent: None,
        }
    }
    fn diffuse(&mut self, p: &Part, branches: &mut Vec<Self>) -> bool {
        let scattered = p.fan(self.ray.d, self.scatter_phase);
        self.distribute(&scattered, branches, |light, from, to| {
            p.diffuse_light(light, from, to, true)
        })
    }

    fn distribute(
        &mut self,
        scattered: &[(f64, V)],
        branches: &mut Vec<Self>,
        transfer: impl Fn(Stokes, Vec3, Vec3) -> Stokes,
    ) -> bool {
        let total: f64 = scattered.iter().map(|(w, _)| *w).sum();
        if total <= 0. || scattered.is_empty() {
            return false;
        }
        let from = self.ray.d.push(0.);
        let set = |path: &mut Self, (weight, d): (f64, V)| {
            path.light = transfer(path.light, from, d.push(0.));
            path.light.scale(weight / total);
            path.ray.d = d;
        };
        for &ray in &scattered[1..] {
            let mut branch = self.clone();
            set(&mut branch, ray);
            if branch.light.i > 1e-10 {
                branches.push(branch);
            }
        }
        set(self, scattered[0]);
        true
    }
    fn lens(&mut self, p: &Part, h: f64) {
        let axis = p.axis();
        let tangent = p.tangent();
        let facing = axis.dot(&self.ray.d);
        let slope = tangent.dot(&self.ray.d) / facing.abs() - h / p.signed_focal();
        self.ray.d = (axis * facing.signum() + tangent * slope).normalize();
    }
    fn diffract(&mut self, p: &Part, nm: f64, branches: &mut Vec<Self>) -> bool {
        let axis = p.axis();
        let tangent = p.tangent();
        let facing = axis.dot(&self.ray.d);
        if facing.abs() < 1e-8 {
            return false;
        }
        let in_sign = facing.signum();
        let out_sign = if p.grating_reflective {
            -in_sign
        } else {
            in_sign
        };
        let sin_i = tangent.dot(&self.ray.d);
        let orders: Vec<_> = orders(p, nm, sin_i, 0.)
            .map(|(power, sin_m)| {
                let cos_m = (1. - sin_m * sin_m).sqrt();
                (
                    power,
                    (axis * (out_sign * cos_m) + tangent * sin_m).normalize(),
                )
            })
            .collect();
        self.distribute(&orders, branches, |light, from, to| {
            p.grating_light(light, from, to)
        })
    }
    fn set(&mut self, out: Outcome) {
        self.light = out.light;
        self.ray.d = out.direction.xy();
    }

    fn surface_contact(&self, p: &Part, i: usize, hit: &Hit, nm: f64) -> Option<SurfaceContact> {
        let incidence = p.incidence(
            self.ray.d.push(0.),
            self.light,
            hit.normal.push(0.),
            self.sample,
            self.depth,
            true,
        );
        let media = if p.reflector() {
            None
        } else if let (Some(face), Some(lens)) = (hit.face, &p.lens) {
            let (a, b) = lens.media(p, face, nm);
            Some(if self.ray.d.dot(&hit.normal) > 0. {
                [a, b]
            } else {
                [b, a]
            })
        } else {
            Some(p.interface_media(self.ray.p, self.glass == Some(i), nm)?)
        };
        Some(SurfaceContact {
            incidence,
            media,
            face: hit.face,
        })
    }

    fn refract(&mut self, i: usize, glass: Scatter, branches: &mut Vec<Self>) {
        let (primary, reflected, side) = glass.choose(self.mode, self.sample, self.depth);
        if let Some(out) = side {
            let mut branch = self.clone();
            branch.set(out);
            branches.push(branch);
        }
        self.set(primary);
        if !reflected {
            self.medium = glass.boundary.media[1];
            self.glass = (self.medium != 1.).then_some(i);
        }
    }

    fn depart(&mut self, id: usize, d: Departure) {
        self.set(d.out);
        self.transit = d.transit;
        self.medium = d.index;
        self.glass = d.transit.map(|_| id);
    }

    fn crystal(&mut self, id: usize, contact: Contact, pending: &mut Vec<Self>) -> Option<End> {
        let Some(mut rays) = contact.branch(self.light, self.mode, self.sample, self.depth) else {
            return Some(End::Blocked);
        };
        let Some(first) = rays.next() else {
            return Some(End::Blocked);
        };
        for d in rays {
            let mut other = self.clone();
            other.depart(id, d);
            pending.push(other);
        }
        self.depart(id, first);
        None
    }

    fn interact(&mut self, p: &Part, hit: Hit, nm: f64, branches: &mut Vec<Self>) -> Option<End> {
        let h = (self.ray.p - p.pos).dot(&p.tangent());
        match p.kind {
            Stop | Source | Blocker | SlitMask => return Some(End::Blocked),
            Plate => return Some(End::Plate(h / p.half)),
            Thin => self.lens(p, h),
            Grating => {
                if !self.diffract(p, nm, branches) {
                    return Some(End::Blocked);
                }
            }
            Diffuser => {
                if !self.diffuse(p, branches) {
                    return Some(End::Blocked);
                }
            }
            Splitter | CopyBeam | PolarSplit | Dichroic => {
                let mut side = self.clone();
                side.set(p.split_ports(
                    self.ray.d.push(0.),
                    hit.normal.push(0.),
                    &mut self.light,
                    nm,
                ));
                if side.light.i > 1e-10 {
                    branches.push(side);
                }
            }
            Slide => self.slides.push((h / p.half, p.negative)),
            _ => {
                self.light
                    .filter_at(p, [0., h / p.half], nm, self.ray.d.push(0.));
            }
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
    let mut path = Path::launch(&scene[0], ray, 0., nm);
    path.mode = Mode::Direct;
    propagate(
        scene,
        path,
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
/// Store the actual incident state, including the integrated direction at
/// the end of a curved ray. Reconstruct the ports only for selected hits.
#[derive(Clone, Copy)]
pub(super) struct SurfaceContact {
    pub incidence: Incidence,
    pub face: Option<usize>,
    // None denotes a mirror. Resolve materials from the common scene
    // instead of copying a complete film stack into every segment.
    media: Option<[f64; 2]>,
}
impl SurfaceContact {
    pub fn scatter(self, p: &Part, nm: f64) -> Scatter {
        match self.media {
            Some(pair) => self.incidence.glass(pair, p.film_at(nm), nm),
            None => self.incidence.mirror(p, nm),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Interface {
    Surface(SurfaceContact),
    Crystal(Contact),
}

/// A section ray ending at a surface or at the edge of the drawing.
/// Parent indexes address earlier segments from the same launch.
#[derive(Clone, Copy)]
pub(super) struct Segment {
    pub tangents: [V; 2],
    pub a: V,
    pub b: V,
    pub light: Stokes,
    pub medium: f64,
    pub opl: f64,
    pub parent: Option<usize>,
    pub hit: Option<usize>,
    pub interface: Option<Interface>,
    pub attenuation: f64,
}

impl Segment {
    pub fn surface(&self, scene: &[Part], nm: f64) -> Option<Scatter> {
        let Interface::Surface(contact) = self.interface? else {
            return None;
        };
        Some(contact.scatter(scene.get(self.hit?)?, nm))
    }

    pub fn at(&self, fraction: f64) -> (Stokes, f64) {
        let mut light = self.light;
        if fraction == 1.
            && let Some(Interface::Surface(contact)) = self.interface
        {
            light = contact.incidence.light;
        } else {
            light.scale(self.attenuation.powf(fraction));
        }
        (
            light,
            self.opl + self.medium * (self.b - self.a).norm() * fraction,
        )
    }
}

pub(super) fn propagate(
    scene: &[Part],
    initial: Path,
    nm: f64,
    mut draw: impl FnMut(V, V, f64),
    end: impl FnMut(End, &Path),
) {
    walk(scene, initial, nm, |s| draw(s.a, s.b, s.light.i), end);
}

impl Path {
    fn advance(&mut self, scene: &[Part], nm: f64) -> (Segment, Option<Hit>) {
        let mut segment = Segment {
            tangents: [self.ray.d; 2],
            a: self.ray.p,
            b: self.ray.p + self.ray.d * 50000.,
            light: self.light,
            medium: self.medium,
            opl: self.opl,
            parent: self.parent,
            hit: None,
            interface: None,
            attenuation: 1.,
        };
        let Some((i, hit)) = nearest(scene, self.ray) else {
            return (segment, None);
        };
        let p = &scene[i];
        self.ray.p += self.ray.d * hit.distance;
        segment.b = self.ray.p;
        self.opl += self.medium * hit.distance;
        segment.hit = Some(i);
        if hit.rim || self.glass.is_some_and(|other| other != i) {
            return (segment, None);
        }
        if p.crystal.is_some() {
            let Some(contact) = Contact::new(
                p,
                nm,
                self.ray.d.push(0.),
                hit.normal.push(0.),
                self.transit,
            ) else {
                return (segment, None);
            };
            segment.interface = Some(Interface::Crystal(contact));
            return (segment, Some(hit));
        }
        if self.glass.is_some() {
            let reverse = self.ray.d.dot(&hit.normal) < 0.;
            segment.attenuation = p.bulk_factor(nm, hit.face.unwrap_or(0), reverse, hit.distance);
            self.light.scale(segment.attenuation);
        }
        if p.refractive() || p.reflector() {
            let Some(contact) = self.surface_contact(p, i, &hit, nm) else {
                return (segment, None);
            };
            segment.interface = Some(Interface::Surface(contact));
        }
        (segment, Some(hit))
    }
}

pub(super) fn walk(
    scene: &[Part],
    initial: Path,
    nm: f64,
    draw: impl FnMut(Segment),
    end: impl FnMut(End, &Path),
) -> usize {
    let mut pending = Vec::new();
    walk_with_scratch(scene, initial, nm, &mut pending, draw, end)
}

pub(super) fn walk_with_scratch(
    scene: &[Part],
    initial: Path,
    nm: f64,
    pending: &mut Vec<Path>,
    mut draw: impl FnMut(Segment),
    mut end: impl FnMut(End, &Path),
) -> usize {
    pending.clear();
    let mut budget = Budget::new(initial.limits, initial.light.i);
    let mut next = Some(initial);
    let mut index = 0;
    let mut record = |s| {
        draw(s);
        index += 1;
        index - 1
    };
    while let Some(mut path) = next.take() {
        while path.light.i > budget.cutoff {
            if !budget.step() {
                return budget.pruned + pending.len();
            }
            path.depth += 1;
            let (segment, hit) = if let Some(i) = path.glass.filter(|&i| scene[i].kind == Grin) {
                let Some(event) = path.through_gradient(
                    &scene[i],
                    i,
                    nm,
                    &mut budget.gradient_steps,
                    &mut record,
                ) else {
                    budget.pruned += 1;
                    end(End::Blocked, &path);
                    break;
                };
                event
            } else {
                path.advance(scene, nm)
            };
            if segment.hit.is_none() && path.glass.is_some() {
                break;
            }
            path.parent = Some(record(segment));
            let Some(i) = segment.hit else {
                end(End::Escaped, &path);
                break;
            };
            let Some(hit) = hit else {
                end(End::Blocked, &path);
                break;
            };
            let start = pending.len();
            let result = match segment.interface {
                Some(Interface::Surface(contact)) => {
                    path.refract(i, contact.scatter(&scene[i], nm), pending);
                    None
                }
                Some(Interface::Crystal(contact)) => path.crystal(i, contact, pending),
                None => path.interact(&scene[i], hit, nm, pending),
            };
            if let Some(result) = result {
                end(result, &path);
                break;
            }
            budget.admit(pending, start, |p| p.light.i);
        }
        next = pending.pop();
    }
    budget.pruned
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
    fn cemented_flat_layers_use_three_fresnel_interfaces() {
        let mut p = Part::new(Thick, 50.);
        let mut lens = Prescription::from_part(&p);
        lens.set_layers(2);
        lens.faces = [Default::default(); 4];
        p.lens = Some(lens);
        let mut source = Part::new(Source, 0.);
        source.limits.diagram = false; // isolate the direct beam
        for back in [false, true] {
            let mut ray = source.launch(0.);
            if back {
                ray.p.x = 100.;
                ray.d.x = -1.;
            }
            let mut energy = 0.;
            propagate(
                std::slice::from_ref(&p),
                Path::launch(&source, ray, 0., 550.),
                550.,
                |_, _, _| {},
                |_, path| energy = path.light.i,
            );
            let expected = (0..3)
                .map(|i| {
                    let (a, b) = lens.media(&p, i, 550.);
                    4. * a * b / (a + b).powi(2)
                })
                .product::<f64>();
            assert!((energy - expected).abs() < 1e-8, "{energy} vs {expected}");
        }
    }
    #[test]
    fn prism_angle_dispersion_and_aperture_stop() {
        let source = Part::new(Source, 10.);
        let prism = Part::new(Prism, 120.);
        let [a, b, c] = prism.triangle();
        assert!(((b - a).angle(&(c - a)).to_degrees() - prism.apex).abs() < 1e-8);
        let bend = |nm| {
            trace(&[source.clone(), prism.clone()], source.launch(0.), nm)
                .unwrap()
                .d
                .y
        };
        assert!(bend(486.) > bend(656.) && bend(656.) > 0.);
        let stop = Part::new(Stop, 40.);
        for (t, passes) in [(0., true), (1., false)] {
            assert_eq!(
                trace(&[source.clone(), stop.clone()], source.launch(t), 550.).is_some(),
                passes
            );
        }
        let mut muted_stop = stop.clone();
        muted_stop.muted = true;
        assert!(
            trace(
                &[source, muted_stop],
                Part::new(Source, 10.).launch(1.),
                550.
            )
            .is_some()
        );
        let json = serde_json::to_string(&stop).unwrap();
        assert!(!json.contains("muted"));
    }
    #[test]
    fn blocker_and_grating_behave_physically() {
        let mut source = Part::new(Source, 0.);
        source.half = 20.;
        let mut blocker = Part::new(Blocker, 40.);
        blocker.half = 10.;
        assert!(trace(&[source.clone(), blocker.clone()], source.launch(0.), 550.).is_none());
        assert!(trace(&[source.clone(), blocker], source.launch(0.8), 550.).is_some());

        let mut grating = Part::new(Grating, 50.);
        assert!(grating.dispersive());
        grating.grating_lines = 500.;
        grating.grating_orders = 1;
        let collect = |g: &Part, nm: f64| -> Vec<(Ray, f64)> {
            let mut outs = Vec::new();
            propagate(
                std::slice::from_ref(g),
                Path::launch(&source, source.launch(0.), 0., nm),
                nm,
                |_, _, _| {},
                |end, path| {
                    if matches!(end, End::Escaped) {
                        outs.push((path.ray, path.light.i));
                    }
                },
            );
            outs
        };
        let outs_550 = collect(&grating, 550.);
        assert_eq!(outs_550.len(), 3);
        let total_power: f64 = outs_550.iter().map(|(_, p)| *p).sum();
        assert!((total_power - 1.0).abs() < 1e-9);
        let sin_1_blue: f64 = collect(&grating, 486.)
            .into_iter()
            .map(|(r, _)| r.d.y)
            .fold(0., f64::max);
        let sin_1_red: f64 = collect(&grating, 656.)
            .into_iter()
            .map(|(r, _)| r.d.y)
            .fold(0., f64::max);
        assert!(sin_1_red > sin_1_blue && sin_1_blue > 0.2);

        grating.grating_reflective = true;
        let refl = collect(&grating, 550.);
        assert_eq!(refl.len(), 3);
        assert!(refl.iter().all(|(r, _)| r.d.x < 0.));
    }
    #[test]
    fn custom_glass_focuses_and_refracts_according_to_shape() {
        let mut source = Part::new(Source, 0.);
        source.half = 18.;
        let mut custom = Part::new(GlassShape, 80.);
        custom.custom_glass = Some(super::super::custom_glass::CustomGlass::d_lens());
        let ray_top = trace(&[custom.clone()], source.launch(0.8), 550.).unwrap();
        let ray_bot = trace(&[custom], source.launch(-0.8), 550.).unwrap();
        assert!(ray_top.d.y < -0.05 && ray_bot.d.y > 0.05);
    }
    #[test]
    fn diffuser_scatters_conserves_energy_and_partially_depolarizes() {
        let mut source = Part::new(Source, 0.);
        source.light.degree = 1.0;
        let mut diffuser = Part::new(Diffuser, 40.);
        diffuser.diffuser_spread = 30.;
        diffuser.diffuser_rays = 5;
        diffuser.diffuser_transmission = 0.8;
        let mut outs = Vec::new();
        propagate(
            std::slice::from_ref(&diffuser),
            Path::launch(&source, source.launch(0.), 0., 550.),
            550.,
            |_, _, _| {},
            |end, path| {
                if matches!(end, End::Escaped) {
                    outs.push(path.clone());
                }
            },
        );
        assert_eq!(outs.len(), 5);
        let power: f64 = outs.iter().map(|p| p.light.i).sum();
        assert!((power - 0.8).abs() < 1e-9);
        assert!(outs.iter().any(|p| p.ray.d.y > 0.4) && outs.iter().any(|p| p.ray.d.y < -0.4));
        let pol_ratio = outs[0].light.polarized_fraction();
        assert!((pol_ratio - 0.25).abs() < 1e-9);
    }
    #[test]
    fn oblate_mirror_intersects_its_drawn_rim() {
        let mut p = Part::new(Mirror, 120.);
        p.half = 40.;
        p.radius = 45.;
        p.mirror_conic = 10.;
        for negative in [false, true] {
            p.negative = negative;
            let hit = p
                .conic_mirror_hit(Ray {
                    p: V::new(0., 40.),
                    d: V::x(),
                })
                .unwrap();
            assert!((hit.distance - 120. + p.sag(40.)).abs() < 1e-6);
        }
    }
    #[test]
    fn parabolic_mirror_eliminates_spherical_aberration() {
        let mut source = Part::new(Source, 0.);
        source.half = 25.;
        let mut parabola = Part::new(Mirror, 120.);
        parabola.radius = 100.;
        parabola.half = 29.;
        parabola.mirror_conic = -1.0;

        let expected_focus_x = parabola.pos.x - parabola.radius * 0.5;
        let hit_paraxial =
            trace(std::slice::from_ref(&parabola), source.launch(0.05), 550.).unwrap();
        let hit_marginal =
            trace(std::slice::from_ref(&parabola), source.launch(0.95), 550.).unwrap();
        let (focus, back) = crossing(hit_paraxial, hit_marginal).unwrap();
        assert!(!back);
        assert!(
            (focus.x - expected_focus_x).abs() < 1e-5 && focus.y.abs() < 1e-5,
            "parabolic focus ({:.5}, {:.5}) vs expected {expected_focus_x}",
            focus.x,
            focus.y
        );

        let mut sphere = parabola;
        sphere.mirror_conic = 0.;
        let s_par = trace(std::slice::from_ref(&sphere), source.launch(0.05), 550.).unwrap();
        let s_mar = trace(std::slice::from_ref(&sphere), source.launch(0.95), 550.).unwrap();
        let (s_focus, _) = crossing(s_par, s_mar).unwrap();
        assert!((s_focus.x - expected_focus_x).abs() > 1.0);
    }
    #[test]
    fn slit_mask_transmits_slits_blocks_bars_and_inverts() {
        let mut mask = Part::new(SlitMask, 40.);
        mask.half = 25.;
        mask.slit_count = 5;
        mask.slit_duty = 0.4;
        // Cell 2 center is at y = 0 (open slit); cell 2 boundary is at y = 5 (bar).
        assert!(!mask.slit_mask_blocks(0.));
        assert!(mask.slit_mask_blocks(5.));

        let mut source = Part::new(Source, 0.);
        source.emission = Emission::SingleRay;
        assert!(trace(std::slice::from_ref(&mask), source.launch(0.), 550.).is_some());
        source.pos.y = 5.;
        assert!(trace(std::slice::from_ref(&mask), source.launch(0.), 550.).is_none());

        mask.slit_invert = true;
        assert!(mask.slit_mask_blocks(0.));
        assert!(!mask.slit_mask_blocks(5.));
    }
    #[test]
    fn fresnel_lens_converges_and_exhibits_dispersion() {
        let mut source = Part::new(Source, 0.);
        source.half = 24.;
        let mut fresnel = Part::new(Fresnel, 80.);
        fresnel.focal = 100.;
        fresnel.fresnel_zones = 8;
        fresnel.half = 28.;
        let focus = |nm: f64| {
            let top = trace(std::slice::from_ref(&fresnel), source.launch(0.5), nm).unwrap();
            let bot = trace(std::slice::from_ref(&fresnel), source.launch(-0.5), nm).unwrap();
            crossing(top, bot).unwrap()
        };
        let (f_green, virt) = focus(546.1);
        assert!(!virt);
        assert!(
            (f_green.x - (fresnel.pos.x + fresnel.focal)).abs() < 12.0,
            "Fresnel focus x={} vs expected {}",
            f_green.x,
            fresnel.pos.x + fresnel.focal
        );
        let (f_blue, _) = focus(486.1);
        let (f_red, _) = focus(656.3);
        assert!(f_blue.x < f_red.x);
    }
    #[test]
    fn retroreflector_returns_rays_antiparallel_across_tilts() {
        let mut source = Part::new(Source, 0.);
        source.emission = Emission::SingleRay;
        source.pos.y = 8.;
        let mut retro = Part::new(Retroreflector, 100.);
        retro.half = 30.;
        let in_dir = source.launch(0.).d;
        for deg in [0., 12., -18.] {
            retro.angle = deg;
            let out = trace(std::slice::from_ref(&retro), source.launch(0.), 550.).unwrap();
            assert!(
                (out.d + in_dir).norm() < 1e-8,
                "angle {deg}: out {:?} vs -in {:?}",
                out.d,
                -in_dir
            );
        }
    }
    #[test]
    fn custom_porro_prism_and_axicon_refract_as_expected() {
        use super::super::custom_glass::CustomGlass;
        for preset in [
            CustomGlass::right_angle_prism(),
            CustomGlass::dove_prism(),
            CustomGlass::porro_prism(),
            CustomGlass::axicon(),
        ] {
            assert!(preset.valid());
        }

        let mut source = Part::new(Source, 0.);
        source.emission = Emission::SingleRay;
        source.pos.y = 8.;
        let mut porro = Part::new(GlassShape, 80.);
        porro.custom_glass = Some(CustomGlass::porro_prism());
        let out = trace(std::slice::from_ref(&porro), source.launch(0.), 550.).unwrap();
        assert!(out.d.x < -0.999, "Porro TIR reversal: {:?}", out.d);

        let mut beam = Part::new(Source, 0.);
        beam.half = 20.;
        let mut axicon = Part::new(GlassShape, 80.);
        axicon.custom_glass = Some(CustomGlass::axicon());
        let top = trace(std::slice::from_ref(&axicon), beam.launch(0.5), 550.).unwrap();
        let bot = trace(std::slice::from_ref(&axicon), beam.launch(-0.5), 550.).unwrap();
        assert!(top.d.y < -0.05 && bot.d.y > 0.05);
        assert!((top.d.y + bot.d.y).abs() < 1e-6);
    }
}
