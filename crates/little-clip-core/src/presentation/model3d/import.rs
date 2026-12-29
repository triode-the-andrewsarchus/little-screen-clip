//! Shared limits, drawing primitives and compact metadata for model importers.
use super::{Model3d, ModelFormat, Triangle, Vec3};

pub(super) const MAX_FACETS: usize = 1_000_000;
pub(super) const MAX_VERTICES: usize = 2_000_000;

/// Source point or unfilled edge, drawn with screen-space thickness.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Mark {
    /// First endpoint.
    pub start: Vec3,
    /// Second endpoint, absent for a point.
    pub end: Option<Vec3>,
    /// Source sRGB color, when available.
    pub color: Option<[u8; 3]>,
}

/// Supplementary geometry and source-specific properties.
#[derive(Default, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Details {
    /// Read-only label/value pairs in document order.
    pub properties: Vec<(String, String)>,
    /// Points and stroke geometry, independent of any mesh facets.
    pub marks: Vec<Mark>,
    /// Embedded slicer plate images, decoded within thumbnail limits.
    #[serde(skip)]
    pub plates: Vec<crate::ImageThumbnail>,
}

impl Details {
    pub(super) fn add(&mut self, key: &str, value: impl AsRef<str>) {
        let value = value.as_ref().trim();
        if self.properties.len() < 96 && !value.is_empty() {
            self.properties.push((
                key.chars().take(80).collect(),
                value.chars().take(512).collect(),
            ));
        }
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.marks.capacity() * std::mem::size_of::<Mark>()
            + self
                .plates
                .iter()
                .map(|p| p.premultiplied_rgba.capacity())
                .sum::<usize>()
            + self.properties.capacity() * std::mem::size_of::<(String, String)>()
            + self
                .properties
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>()
    }
}

#[derive(Default)]
pub(super) struct Geometry {
    pub triangles: Vec<Triangle>,
    pub details: Details,
}

impl Geometry {
    pub fn mesh(self, name: String, format: ModelFormat) -> Result<Model3d, String> {
        let budget = crate::config::AppConfig::load()
            .model3d
            .preview_triangle_limit
            .max(100);
        Model3d::from_geometry(name, format, self, budget)
    }
    pub fn face(&mut self, [a, b, c]: [Vec3; 3], color: Option<[f32; 4]>) -> Result<(), String> {
        if self.triangles.len() >= MAX_FACETS {
            return Err("Too many facets after expanding the scene".into());
        }
        for v in [a, b, c] {
            coordinate(v.x)?;
            coordinate(v.y)?;
            coordinate(v.z)?;
        }
        let normal = (b - a).cross(c - a).normalize();
        let mut t = Triangle::new(normal, a, b, c);
        t.color = color;
        self.triangles.push(t);
        Ok(())
    }
}

pub(super) fn coordinate(x: f32) -> Result<f32, String> {
    if x.abs() <= 1e9 {
        Ok(x)
    } else {
        Err("Invalid model coordinate".into())
    }
}

pub(super) fn number(x: &str) -> Result<f32, String> {
    coordinate(
        x.trim()
            .parse()
            .map_err(|_| "Expected a model coordinate")?,
    )
}

/// Three basis vectors followed by the translation, as stored by 3MF.
#[derive(Clone, Copy)]
pub(super) struct Transform(pub [Vec3; 4]);

impl Transform {
    pub const IDENTITY: Self = Self([
        Vec3::new(1., 0., 0.),
        Vec3::new(0., 1., 0.),
        Vec3::new(0., 0., 1.),
        Vec3::ZERO,
    ]);

    fn direction(self, p: Vec3) -> Vec3 {
        self.0[0].scale(p.x) + self.0[1].scale(p.y) + self.0[2].scale(p.z)
    }
    pub fn point(self, p: Vec3) -> Vec3 {
        self.direction(p) + self.0[3]
    }
    pub fn compose(self, child: Self) -> Self {
        let [x, y, z, t] = child.0;
        Self([
            self.direction(x),
            self.direction(y),
            self.direction(z),
            self.point(t),
        ])
    }
}
