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
    /// Immutable script and admitted resources for local parameter changes.
    #[serde(skip)]
    pub scad: Option<std::sync::Arc<super::scad::Script>>,
    /// Built-in library sources actually loaded by this render. Missing
    /// project paths remain on the script so a new local override is found.
    #[serde(skip)]
    pub scad_libraries: Box<[String]>,
    /// An unavailable renderer or invalid script still has inspectable source.
    #[serde(skip)]
    pub scad_error: Option<String>,
    /// Display layers and texture atlas of an imported static scene.
    #[serde(skip)]
    pub scene: Option<Box<super::Scene>>,
    /// Embedded slicer plate images, decoded within thumbnail limits.
    #[serde(skip)]
    pub plates: Vec<crate::ImageThumbnail>,
    /// Additional sampled LiDAR attributes for the orbital viewer.
    #[serde(skip)]
    pub cloud: Option<Box<super::Cloud>>,
    /// Source skeleton and local geometry used to generate a posed view.
    #[serde(skip)]
    pub rig: Option<Box<super::Rig>>,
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
                .scad_libraries
                .iter()
                .map(|s| size_of::<String>() + s.capacity())
                .sum::<usize>()
            + self.scene.as_ref().map_or(0, |s| s.retained_bytes())
            + self
                .scad
                .as_ref()
                .map_or(0, |script| script.retained_bytes())
            + self.cloud.as_ref().map_or(0, |c| c.retained_bytes())
            + self.rig.as_ref().map_or(0, |r| r.retained_bytes())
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
        Model3d::from_geometry(name, format, self, super::preview_triangle_limit())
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
#[derive(Clone, Copy, Debug)]
pub(super) struct Transform(pub [Vec3; 4]);

impl Transform {
    pub const IDENTITY: Self = Self([
        Vec3::new(1., 0., 0.),
        Vec3::new(0., 1., 0.),
        Vec3::new(0., 0., 1.),
        Vec3::ZERO,
    ]);

    pub fn direction(self, p: Vec3) -> Vec3 {
        self.0[0].scale(p.x) + self.0[1].scale(p.y) + self.0[2].scale(p.z)
    }
    /// Transpose the orthonormal part and transform the negative translation.
    pub fn rigid_inverse(self) -> Self {
        let [x, y, z, t] = self.0;
        let mut result = Self([
            Vec3::new(x.x, y.x, z.x),
            Vec3::new(x.y, y.y, z.y),
            Vec3::new(x.z, y.z, z.z),
            Vec3::ZERO,
        ]);
        result.0[3] = result.direction(t.scale(-1.));
        result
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
