//! Orthographic, single-view source design. Direction vectors point toward
//! the camera along +Z. The first two coordinates are S (right) and P (up).
//! This is a forward model, not a reconstruction of the unknown illumination.
use super::super::{lens::Vec3, light::Stokes, material::Finish};
use clip_optics::mask::paint::{Shape, Stroke};
use serde::{Deserialize, Serialize};

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Mode {
    #[default]
    Painted,
    Estimated,
    Rendered,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Relief {
    Plane,
    #[default]
    Luminance,
    Depth,
    Neural,
    Normals,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Groups {
    #[default]
    Uniform,
    Color,
    Brightness,
    Mask,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Direction {
    pub tilt: f64,
    pub azimuth: f64,
}

impl Direction {
    pub fn vector(self) -> Vec3 {
        let (t, z) = self.tilt.to_radians().sin_cos();
        let (s, c) = self.azimuth.to_radians().sin_cos();
        Vec3::new(c * t, s * t, z)
    }

    fn valid(self) -> bool {
        self.azimuth.abs() <= 180. && (0.0..=89.9).contains(&self.tilt)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Polarization {
    pub axis: f64,
    pub ellipticity: f64,
    pub degree: f64,
}

impl Polarization {
    pub fn stokes(self) -> Stokes {
        let (s, c) = (2. * self.axis).to_radians().sin_cos();
        let (v, l) = (2. * self.ellipticity).to_radians().sin_cos();
        Stokes {
            i: 1.,
            q: self.degree * c * l,
            u: self.degree * s * l,
            v: self.degree * v,
        }
    }
    pub fn components(self) -> [f32; 3] {
        let s = self.stokes();
        [s.q, s.u, s.v].map(|v| v as f32)
    }
    fn valid(self) -> bool {
        self.axis.abs() <= 180.
            && self.ellipticity.abs() <= 45.
            && (0.0..=1.).contains(&self.degree)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Surface {
    pub n: f64,
    pub finish: Finish,
    pub transmission: f64,
    pub albedo: [u8; 3],
    pub diffuse: f64,
}

impl Default for Surface {
    fn default() -> Self {
        Self {
            n: 1.52,
            finish: Finish {
                roughness: 0.18,
                ..Default::default()
            },
            transmission: 0.15,
            albedo: [102, 183, 210],
            diffuse: 0.48,
        }
    }
}

impl Surface {
    pub fn metal() -> Self {
        Self {
            finish: Finish {
                metal: true,
                roughness: 0.26,
                ..Default::default()
            },
            transmission: 0.,
            diffuse: 0.,
            ..Default::default()
        }
    }
    fn valid(self) -> bool {
        self.finish.valid()
            && (1.0..=4.).contains(&self.n)
            && [self.transmission, self.diffuse]
                .into_iter()
                .all(|x| (0.0..=1.).contains(&x))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Paint {
    State(Polarization),
    Normal(Direction),
    Material(bool),
    Restore,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub paint: Paint,
    pub shape: Stroke,
    pub amount: f32,
}

impl Mark {
    fn valid(&self) -> bool {
        self.shape.valid()
            && (0.0..=1.).contains(&self.amount)
            && matches!(
                self.shape.shape,
                Shape::Brush | Shape::Line | Shape::Disk | Shape::Rectangle
            )
            && !self.shape.points.is_empty()
            && match self.paint {
                Paint::State(s) => s.valid(),
                Paint::Normal(d) => d.valid(),
                Paint::Material(_) | Paint::Restore => true,
            }
    }
}

pub const MAX_MARKS: usize = 192;
pub const MAX_POINTS: usize = 8192;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    pub mode: Mode,
    pub background: Polarization,
    pub surfaces: [Surface; 2],
    pub illumination: Direction,
    pub ambient: f64,
    pub lamp: f64,
    pub relief: Relief,
    pub slope: f64,
    pub smoothing: f64,
    pub normal: Direction,
    pub groups: Groups,
    pub seed: [u8; 3],
    pub threshold: f64,
    pub invert: bool,
    pub highlights: f64,
    pub width: u32,
    pub height_mm: f64,
    pub marks: Vec<Mark>,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            mode: Mode::Painted,
            background: Polarization {
                axis: 0.,
                degree: 0.,
                ellipticity: 0.,
            },
            surfaces: [Surface::default(), Surface::metal()],
            illumination: Direction {
                tilt: 58.,
                azimuth: 135.,
            },
            ambient: 0.6,
            lamp: 1.2,
            relief: Relief::Luminance,
            slope: 0.075,
            smoothing: 0.008,
            normal: Direction {
                tilt: 48.,
                azimuth: 60.,
            },
            groups: Groups::Uniform,
            seed: [178, 187, 235],
            threshold: 0.38,
            invert: false,
            highlights: 0.55,
            width: 1024,
            height_mm: 60.,
            marks: Vec::new(),
        }
    }
}

impl Design {
    pub fn valid(&self) -> bool {
        self.background.valid()
            && self.surfaces.iter().all(|m| m.valid())
            && self.illumination.valid()
            && self.normal.valid()
            && [self.ambient, self.lamp]
                .into_iter()
                .all(|x| (0.0..=32.).contains(&x))
            && [self.threshold, self.highlights]
                .into_iter()
                .all(|x| (0.0..=1.).contains(&x))
            && self.slope.abs() <= 1.
            && (0.0..=0.1).contains(&self.smoothing)
            && (64..=4096).contains(&self.width)
            && (0.001..=1000.).contains(&self.height_mm)
            && self.marks.len() <= MAX_MARKS
            && self.marks.iter().all(Mark::valid)
            && self.point_count() <= MAX_POINTS
    }

    pub fn point_count(&self) -> usize {
        self.marks.iter().map(|m| m.shape.points.len()).sum()
    }
}
