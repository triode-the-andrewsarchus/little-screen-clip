//! 3D model parsing and vector geometry using Scenix and ufbx asset loaders.
//!
//! Provides 3D vector operations (`Vec3`), triangle representations with optional
//! diffuse color tinting, and multi-format model loading for STL, Wavefront OBJ,
//! glTF / GLB, and static FBX assets.

mod cad;
pub(crate) use cad::sandbox as conversion_sandbox;
pub use cad::{MassProperties, STEP_WORKER_INPUT, mass_properties, nx_input, recognize_nx};
mod scene;
pub use scene::{Atlas, Scene, SceneFormat};
mod diagnostics;
mod dxf;
pub use diagnostics::{Diagnostics, diagnostics};
mod import;
mod inventory;
pub use inventory::{Inventory, SplatStats, inventory, splat_stats};
#[cfg(test)]
mod import_tests;
pub mod saved;
pub mod scad;
pub use import::{Details, Mark};
#[path = "model3d/fbx.rs"]
mod fbx;
#[path = "model3d/inputs.rs"]
mod inputs;
mod lidar;
pub mod materials;
pub use lidar::{
    Cloud, CloudColor, Station, SurveyStats, colmap_input, is_colmap, is_survey, recognize_colmap,
    survey_stats,
};
mod rig;
pub use rig::{DisplayPose, Joint, MotionHeader, Rig, motion_header};
mod obj;
mod ply;
mod printing;
mod step;
pub use dxf::{DxfInventory, dxf_inventory};
pub use step::{Building, Part21, Topology, part21};
mod vrm;

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::SystemTime;

// Cargo puts test executables in deps, one directory below the workers.
fn model_worker(name: &str) -> Option<PathBuf> {
    let mut host = std::env::current_exe().ok()?;
    if cfg!(any(test, feature = "test-support")) && host.parent()?.ends_with("deps") {
        host.pop();
    }
    crate::process::bundled_worker(&host, name)
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FileRevision {
    device: u64,
    inode: u64,
    modified: SystemTime,
    changed: (i64, i64),
    len: u64,
}

// A missing optional material is a dependency too. Recheck its absence on reuse.
type Dependencies = Vec<(PathBuf, Option<FileRevision>)>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModelCacheIdentity {
    source: FileRevision,
    dependencies: Dependencies,
}

/// Keep the parsed card-preview cache below 128 MiB of model-owned memory.
const MODEL_CACHE_MAX_BYTES: usize = 128 * 1024 * 1024;
/// Bound the number of cached paths even when their meshes are tiny.
const MODEL_CACHE_MAX_ENTRIES: usize = 16;

#[derive(Debug)]
struct ModelCacheEntry {
    identity: ModelCacheIdentity,
    model: Arc<Model3d>,
    retained_bytes: usize,
    last_access: u64,
}

#[derive(Debug, Default)]
struct ModelCache {
    entries: HashMap<PathBuf, ModelCacheEntry>,
    retained_bytes: usize,
    access_clock: u64,
}

impl ModelCache {
    fn remember(path: &Path, identity: Option<ModelCacheIdentity>, model: &Arc<Model3d>) {
        if model.cacheable()
            && !model.is_step_outline()
            && let Some(identity) = identity
        {
            let mut guard = MODEL_CACHE.lock().unwrap_or_else(|p| p.into_inner());
            let cache = guard.get_or_insert_with(ModelCache::default);
            cache.insert(
                path.to_path_buf(),
                identity,
                Arc::clone(model),
                MODEL_CACHE_MAX_BYTES,
                MODEL_CACHE_MAX_ENTRIES,
            );
        }
    }

    fn lookup(path: &Path, identity: Option<&ModelCacheIdentity>) -> Option<Arc<Model3d>> {
        let mut guard = MODEL_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        let cache = guard.as_mut()?;
        match identity {
            Some(identity) => cache.get(path, identity),
            None => {
                cache.remove(path);
                None
            }
        }
    }
    fn remove(&mut self, path: &Path) {
        if let Some(entry) = self.entries.remove(path) {
            self.retained_bytes = self.retained_bytes.saturating_sub(entry.retained_bytes);
        }
    }

    fn get(&mut self, path: &Path, identity: &ModelCacheIdentity) -> Option<Arc<Model3d>> {
        if !self
            .entries
            .get(path)
            .is_some_and(|entry| &entry.identity == identity)
        {
            self.remove(path);
            return None;
        }
        self.access_clock = self.access_clock.saturating_add(1);
        let entry = self.entries.get_mut(path)?;
        entry.last_access = self.access_clock;
        Some(Arc::clone(&entry.model))
    }

    fn insert(
        &mut self,
        path: PathBuf,
        identity: ModelCacheIdentity,
        model: Arc<Model3d>,
        max_bytes: usize,
        max_entries: usize,
    ) {
        self.remove(&path);
        let retained_bytes = model_retained_bytes(&model);
        if retained_bytes > max_bytes || max_entries == 0 {
            return;
        }
        while self.entries.len() >= max_entries
            || self.retained_bytes.saturating_add(retained_bytes) > max_bytes
        {
            let Some(lru_path) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.last_access)
                .map(|(path, _)| path.clone())
            else {
                break;
            };
            self.remove(&lru_path);
        }
        self.access_clock = self.access_clock.saturating_add(1);
        self.retained_bytes = self.retained_bytes.saturating_add(retained_bytes);
        self.entries.insert(
            path,
            ModelCacheEntry {
                identity,
                model,
                retained_bytes,
                last_access: self.access_clock,
            },
        );
    }
}

static MODEL_CACHE: Mutex<Option<ModelCache>> = Mutex::new(None);
pub(crate) fn release_models() {
    if let Ok(mut cache) = MODEL_CACHE.try_lock() {
        *cache = None;
    }
}

fn preview_triangle_limit() -> usize {
    crate::config::AppConfig::load()
        .model3d
        .preview_triangle_limit
        .max(100)
}

/// Counts the cache-owned allocation footprint; callers' allocations and Arc
/// reference counts are deliberately outside this cache budget.
fn model_retained_bytes(model: &Model3d) -> usize {
    std::mem::size_of::<Model3d>()
        .saturating_add(model.name.capacity())
        .saturating_add(model.details.retained_bytes())
        .saturating_add(
            model
                .triangles
                .capacity()
                .saturating_mul(std::mem::size_of::<Triangle>()),
        )
        .saturating_add(
            model
                .thumbnail_triangles
                .capacity()
                .saturating_mul(std::mem::size_of::<Triangle>()),
        )
}

fn pinned_revision(pinned: &File) -> Option<FileRevision> {
    let metadata = pinned.metadata().ok()?;
    if !metadata.is_file() {
        return None;
    }
    Some(FileRevision {
        device: metadata.dev(),
        inode: metadata.ino(),
        modified: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
        len: metadata.len(),
    })
}

/// Returns the metadata revisions which affect a file-backed model. Unknown or
/// non-local glTF buffer and image URIs disable caching so they cannot produce
/// stale hits.
fn model_cache_identity(
    path: &Path,
    input: &mut File,
    source: &FileRevision,
    limit: usize,
) -> Option<ModelCacheIdentity> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if is_survey(path) {
        // Point sampling depends on headroom. COLMAP groups have companion files.
        return None;
    }
    let dependencies = match extension.as_str() {
        // GLB and robot dependencies are resolved at import.
        "glb" | "urdf" | "sdf" => return None,
        "3ds" | "dae" | "x3d" | "wrl" | "usd" | "usda" => {
            scene::check_standalone(&extension, input, source.len)?;
            Vec::new()
        }
        // A matching source revision fixes the set of mtllib declarations.
        // Discover them on import. A hit only needs to check the saved paths.
        "obj" => return obj::current_identity(path, source),
        "gltf" => gltf_dependencies(path, input, limit)?,
        _ => Vec::new(),
    };
    Some(ModelCacheIdentity {
        source: source.clone(),
        dependencies,
    })
}

fn gltf_dependencies(path: &Path, input: &mut File, limit: usize) -> Option<Dependencies> {
    let mut dependencies = Vec::new();
    let source_bytes = inputs::bounded(input, limit.min(inputs::MAX_SOURCE)).ok()?;
    let document: serde_json::Value = serde_json::from_slice(&source_bytes).ok()?;
    let directory = crate::kernel_interface::DocumentResources::new(path).ok()?;
    for dependency_group in ["buffers", "images"] {
        let Some(entries) = document
            .get(dependency_group)
            .and_then(serde_json::Value::as_array)
        else {
            continue;
        };
        for entry in entries {
            let Some(uri) = entry.get("uri").and_then(serde_json::Value::as_str) else {
                // Embedded buffers and bufferView-backed images have no
                // separate external revision; their data belongs to a
                // captured buffer or to the source GLB.
                continue;
            };
            if uri.starts_with("data:") {
                continue;
            }
            // The glTF importer percent-decodes relative URIs before
            // joining them to the source directory. URL joining would
            // instead treat '?' and '#' as query/fragment delimiters, and
            // file: handling has separate semantics. Skip these unusual
            // forms rather than fingerprinting a possibly different file.
            if uri
                .chars()
                .any(|character| matches!(character, ':' | '?' | '#' | '%'))
            {
                return None;
            }
            if dependencies.len() >= inputs::MAX_RESOURCES {
                return None;
            }
            let dependency_path = inputs::resource_path(uri).ok()?;
            let revision = pinned_revision(&directory.pin(&dependency_path).ok()?)?;
            dependencies.push((dependency_path, Some(revision)));
        }
    }
    Some(dependencies)
}

/// 3-dimensional single-precision floating point vector for 3D coordinates.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Vec3 {
    /// X component.
    pub x: f32,
    /// Y component.
    pub y: f32,
    /// Z component.
    pub z: f32,
}

impl std::ops::Add for Vec3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self {
        Vec3::add(self, rhs)
    }
}

impl std::ops::Sub for Vec3 {
    type Output = Self;

    fn sub(self, rhs: Self) -> Self {
        Vec3::sub(self, rhs)
    }
}

impl Vec3 {
    /// Zero vector constant.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    /// Constructs a new 3D vector.
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    /// Subtracts vector `other` from `self`.
    #[expect(
        clippy::should_implement_trait,
        reason = "retain the named vector API alongside the Sub operator implementation"
    )]
    pub fn sub(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    /// Adds vector `other` to `self`.
    #[expect(
        clippy::should_implement_trait,
        reason = "retain the named vector API alongside the Add operator implementation"
    )]
    pub fn add(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    /// Multiplies all components by scalar `s`.
    pub fn scale(self, s: f32) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }

    /// Computes dot product with `other`.
    pub fn dot(self, other: Vec3) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    /// Computes 3D cross product with `other`.
    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    /// Computes Euclidean norm (length) of the vector.
    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    /// Orient a view-space surface normal for two-sided lighting.
    pub fn facing_viewer(self) -> Vec3 {
        if self.z < 0.0 { self.scale(-1.) } else { self }
    }

    /// Returns unit length vector in same direction, or Z-up fallback if zero length.
    pub fn normalize(self) -> Vec3 {
        let l = self.length();
        if l > 1e-6 {
            Vec3::new(self.x / l, self.y / l, self.z / l)
        } else {
            Vec3::new(0.0, 0.0, 1.0)
        }
    }
}

/// A 3D triangle defined by facet normal, three vertices, and an optional diffuse color tint.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Triangle {
    /// Surface normal vector.
    pub normal: Vec3,
    /// First vertex coordinate.
    pub v1: Vec3,
    /// Second vertex coordinate.
    pub v2: Vec3,
    /// Third vertex coordinate.
    pub v3: Vec3,
    /// Optional diffuse RGBA color in 0.0..1.0 range.
    pub color: Option<[f32; 4]>,
}

impl Triangle {
    /// Constructs a triangle without color tint.
    pub fn new(normal: Vec3, v1: Vec3, v2: Vec3, v3: Vec3) -> Self {
        Self {
            normal,
            v1,
            v2,
            v3,
            color: None,
        }
    }

    // Degenerate facets borrow the first vertex normal. Otherwise vertex
    // normals disambiguate the winding for two-sided lighting.
    fn oriented(
        [v1, v2, v3]: [Vec3; 3],
        normals: Option<[Vec3; 3]>,
        color: Option<[f32; 4]>,
    ) -> Self {
        let cross = (v2 - v1).cross(v3 - v1);
        let mut normal = if cross.length() > 1e-6 {
            cross.normalize()
        } else if let Some([n, _, _]) = normals {
            n.normalize()
        } else {
            Vec3::new(0., 0., 1.)
        };
        if let Some([a, b, c]) = normals {
            let avg_n = a + b + c;
            if avg_n.length() > 1e-4 && normal.dot(avg_n) < 0.0 {
                normal = normal.scale(-1.0);
            }
        }
        Triangle {
            normal,
            v1,
            v2,
            v3,
            color,
        }
    }

    /// Attaches an RGBA diffuse tint.
    pub fn with_color(mut self, color: [f32; 4]) -> Self {
        self.color = Some(color);
        self
    }
}

/// Supported 3D model formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ModelFormat {
    /// StereoLithography (.stl)
    Stl,
    /// Wavefront (.obj)
    Obj,
    /// glTF 2.0 / GLB (.gltf, .glb)
    Gltf,
    /// Autodesk FBX (.fbx), imported as a static scene.
    Fbx,
    /// Passive scene import (legacy meshes, IFC and USD).
    Scene(SceneFormat),
    /// Manufacturing package with a default build.
    ThreeMf,
    /// Additive manufacturing geometry.
    Amf,
    /// Static humanoid avatar.
    Vrm,
    /// Polygon mesh or point cloud, excluding Gaussian splats.
    Ply,
    /// AutoCAD text or binary Drawing Exchange Format.
    Dxf,
    /// STEP physical file with tessellated solid faces.
    Step,
    /// OpenSCAD script in the isolated geometry reader.
    Scad,
    /// IGES model with tessellated faces.
    Iges,
    /// LiDAR survey.
    Las,
    /// LASzip-compressed LiDAR survey.
    Laz,
    /// Motion capture hierarchy.
    Bvh,
    /// Robot description.
    Urdf,
    /// Simulation Description Format.
    Sdf,
    /// ASTM E57 scans.
    E57,
    /// COLMAP sparse reconstruction.
    Colmap,
    /// Open CASCADE saved shape.
    Brep,
    /// A single Part 21 STEP model inside a ZIP package.
    StepZip,
    /// AutoCAD native drawing, shown through its exported DXF entities.
    Dwg,
    /// Parasolid XT, or an embedded XT model from a Siemens NX part.
    Parasolid,
}

impl ModelFormat {
    /// STEP physical files and their single-model ZIP containers.
    pub fn is_step(self) -> bool {
        matches!(self, Self::Step | Self::StepZip)
    }

    /// Returns a short human-readable format badge.
    pub fn badge_label(&self) -> &'static str {
        match self {
            Self::Stl => "STL",
            Self::Obj => "OBJ",
            Self::Gltf => "GLTF",
            Self::Fbx => "FBX",
            Self::Scene(format) => format.badge(),
            Self::ThreeMf => "3MF",
            Self::Amf => "AMF",
            Self::Vrm => "VRM",
            Self::Ply => "PLY",
            Self::Dxf => "DXF",
            Self::Dwg => "DWG",
            Self::Parasolid => "Parasolid",
            Self::Brep => "BREP",
            Self::StepZip => "STPZ",
            Self::Step => "STEP",
            Self::Scad => "OpenSCAD",
            Self::Iges => "IGES",
            Self::Las => "LAS",
            Self::Laz => "LAZ",
            Self::E57 => "E57",
            Self::Colmap => "COLMAP",
            Self::Bvh => "BVH",
            Self::Urdf => "URDF",
            Self::Sdf => "SDF",
        }
    }

    /// Whether the conventional build plane is XY.
    pub fn z_up(self) -> bool {
        matches!(
            self,
            Self::Stl
                | Self::ThreeMf
                | Self::Amf
                | Self::Dxf
                | Self::Dwg
                | Self::Parasolid
                | Self::Brep
                | Self::StepZip
                | Self::Scene(SceneFormat::Rhino | SceneFormat::Dgn | SceneFormat::Blend)
                | Self::Step
                | Self::Scad
                | Self::Iges
                | Self::Urdf
                | Self::Sdf
                | Self::Las
                | Self::Laz
                | Self::E57
                | Self::Colmap
        )
    }
    /// Coordinate units after import.
    pub fn units(self) -> &'static str {
        match self {
            Self::Scene(f)
                if f.is_usd()
                    || matches!(f, SceneFormat::Ifc | SceneFormat::IfcZip | SceneFormat::Jt) =>
            {
                "m"
            }
            Self::Scene(SceneFormat::SolidPart | SceneFormat::SolidAssembly) => "mm",
            Self::Fbx | Self::Vrm | Self::Urdf | Self::Sdf | Self::E57 => "m",
            Self::ThreeMf
            | Self::Amf
            | Self::Step
            | Self::StepZip
            | Self::Iges
            | Self::Parasolid => "mm",
            _ => "model units",
        }
    }
    pub fn is_spatial(self) -> bool {
        self.scene_limit().is_some()
            || matches!(self, Self::Las | Self::Laz | Self::E57 | Self::Colmap)
    }

    fn buffer_limit(self) -> usize {
        match self {
            Self::Dxf => dxf::MAX_INPUT,
            Self::ThreeMf | Self::Amf => printing::MAX_XML,
            Self::Ply | Self::Vrm => 256 << 20,
            _ => inputs::MAX_SOURCE,
        }
    }

    /// Buffered scenes use the same input limits and companion policy in every host.
    /// Surveys instead stream a sample from the original seekable source.
    fn scene_limit(self) -> Option<usize> {
        match self {
            Self::Scad => Some(scad::LIMIT),
            Self::Urdf | Self::Sdf | Self::Bvh => Some(rig::MAX_BYTES),
            Self::Scene(_) => Some(scene::INPUT),
            _ => None,
        }
    }
    fn decode_scene(
        self,
        name: String,
        bytes: std::borrow::Cow<'_, [u8]>,
        mut companion: impl FnMut(&str) -> Option<File>,
        token: &AtomicBool,
    ) -> Result<Model3d, String> {
        match self {
            Self::Scad => return scad::load(name, &bytes, companion, token),
            Self::Urdf | Self::Sdf => rig::robot(&bytes, self, &mut companion, token),
            Self::Bvh => rig::motion(&bytes, token),
            Self::Scene(format) => {
                return scene::load(name, bytes.into_owned(), format, companion, token);
            }
            _ => Err("Expected a buffered scene".into()),
        }?
        .mesh(name, self)
    }

    /// Resolves model names after admission. General text/binary routing must also
    /// check [`colmap_input`] and [`nx_input`] before claiming ambiguous names.
    pub fn from_path(path: &Path) -> Option<Self> {
        if is_colmap(path) {
            return Some(Self::Colmap);
        }
        if cad::nx_name(path) {
            return Some(Self::Parasolid);
        }
        Self::from_extension(path.extension()?.to_str()?)
    }

    /// Identifies model format from file extension.
    pub fn from_extension(ext: &str) -> Option<Self> {
        let ext = ext.trim().to_ascii_lowercase();
        match ext.as_str() {
            "stl" => Some(Self::Stl),
            "obj" => Some(Self::Obj),
            "gltf" | "glb" => Some(Self::Gltf),
            "fbx" => Some(Self::Fbx),
            "ifc" => Some(Self::Scene(SceneFormat::Ifc)),
            "ifczip" => Some(Self::Scene(SceneFormat::IfcZip)),
            "jt" => Some(Self::Scene(SceneFormat::Jt)),
            "dgn" => Some(Self::Scene(SceneFormat::Dgn)),
            "3dm" => Some(Self::Scene(SceneFormat::Rhino)),
            "sldprt" => Some(Self::Scene(SceneFormat::SolidPart)),
            "sldasm" => Some(Self::Scene(SceneFormat::SolidAssembly)),
            "blend" => Some(Self::Scene(SceneFormat::Blend)),
            "3ds" => Some(Self::Scene(SceneFormat::ThreeDs)),
            "dae" => Some(Self::Scene(SceneFormat::Collada)),
            "x3d" => Some(Self::Scene(SceneFormat::X3d)),
            "wrl" => Some(Self::Scene(SceneFormat::Vrml)),
            "usd" => Some(Self::Scene(SceneFormat::Usd)),
            "usda" => Some(Self::Scene(SceneFormat::Usda)),
            "usdc" => Some(Self::Scene(SceneFormat::Usdc)),
            "usdz" => Some(Self::Scene(SceneFormat::Usdz)),
            "3mf" => Some(Self::ThreeMf),
            "amf" => Some(Self::Amf),
            "vrm" => Some(Self::Vrm),
            "ply" => Some(Self::Ply),
            "dxf" => Some(Self::Dxf),
            "scad" => Some(Self::Scad),
            "step" | "stp" | "p21" => Some(Self::Step),
            "stpz" => Some(Self::StepZip),
            "brep" | "brp" => Some(Self::Brep),
            "dwg" => Some(Self::Dwg),
            "x_t" | "x_b" | "x_p" => Some(Self::Parasolid),
            "iges" | "igs" => Some(Self::Iges),
            "las" => Some(Self::Las),
            "laz" => Some(Self::Laz),
            "e57" => Some(Self::E57),
            "bvh" => Some(Self::Bvh),
            "urdf" => Some(Self::Urdf),
            "sdf" => Some(Self::Sdf),
            _ => None,
        }
    }
}

/// Uses the pinned spatial reader for surveys, motion capture and robots.
pub fn is_spatial(path: &Path) -> bool {
    path.extension()
        .and_then(|s| s.to_str())
        .and_then(ModelFormat::from_extension)
        .is_some_and(ModelFormat::is_spatial)
}

/// Returns `true` for a supported mesh or point-cloud extension.
pub fn is_3d_model_file<P: AsRef<Path>>(path: P) -> bool {
    let p = path.as_ref();
    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
        ModelFormat::from_extension(ext).is_some()
    } else {
        false
    }
}

/// Returns `true` if the path has an `.stl` extension.
pub fn is_stl_file<P: AsRef<Path>>(path: P) -> bool {
    let p = path.as_ref();
    if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
        ext.eq_ignore_ascii_case("stl")
    } else {
        false
    }
}

/// Parsed 3D model with triangle facets, bounding box, and centering geometry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Model3d {
    /// Model name.
    pub name: String,
    /// Underlying file format.
    pub format: ModelFormat,
    /// Imported properties and non-surface primitives.
    #[serde(default)]
    pub details: Details,
    /// Triangle facets making up the 3D surface.
    pub triangles: Vec<Triangle>,
    /// Pre-downsampled triangles (~2,000 facets) for microsecond card preview rasterization.
    pub thumbnail_triangles: Vec<Triangle>,
    /// Minimum axis-aligned bounding box coordinates.
    pub min_bounds: Vec3,
    /// Maximum axis-aligned bounding box coordinates.
    pub max_bounds: Vec3,
    /// Geometric center point of the model.
    pub center: Vec3,
    /// Dimensional span along X, Y, and Z axes.
    pub size: Vec3,
    /// Maximum dimension among width, height, and depth.
    pub max_dimension: f32,
}

impl Model3d {
    /// Alias for backwards compatibility with STL loaders.
    pub fn parse_file<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        Self::load_file(path)
    }

    /// Alias for backwards compatibility with STL memory loaders.
    pub fn parse_bytes(buffer: &[u8], default_name: String) -> Result<Self, String> {
        Self::load_bytes(buffer, "stl", default_name)
    }

    /// Loads a 3D model file from disk, auto-detecting format from extension.
    pub fn load_file<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        Self::load_file_cancellable(path.as_ref(), &AtomicBool::new(false))
    }

    /// Loads a file and cancels any external tessellation when the viewer closes.
    ///
    /// # Errors
    /// Reports inaccessible, cancelled, unsupported or malformed sources.
    pub fn load_file_cancellable(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        Self::load_input(path, &mut inputs::open(path)?, usize::MAX, token)
    }

    /// Load a bounded spatial preview from an already admitted file. Companion
    /// names are relative to the source directory and must be checked by the host.
    pub fn load_spatial_input(
        path: &Path,
        input: &mut File,
        preview: bool,
        token: &AtomicBool,
        companion: impl FnMut(&str) -> Option<File>,
    ) -> Result<Self, String> {
        let revision = pinned_revision(input).ok_or("Missing spatial source")?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Scene")
            .to_owned();
        let format = ModelFormat::from_path(path).ok_or("Unknown spatial format")?;
        let model = if let Some(limit) = format.scene_limit() {
            format.decode_scene(
                name,
                inputs::bounded(input, limit)?.into(),
                companion,
                token,
            )?
        } else {
            match format {
                ModelFormat::Las | ModelFormat::Laz => lidar::read(&mut *input, preview, token),
                ModelFormat::E57 => lidar::scans(&mut *input, preview, token),
                ModelFormat::Colmap => {
                    lidar::reconstruction(path, input, preview, token, companion)
                }
                _ => Err("Unsupported spatial data".into()),
            }?
            .mesh(name, format)?
        };
        if token.load(Ordering::Relaxed) || pinned_revision(input).as_ref() != Some(&revision) {
            return Err("Spatial source changed or cancelled".into());
        }
        Ok(model)
    }

    fn load_input(
        path: &Path,
        input: &mut File,
        limit: usize,
        token: &AtomicBool,
    ) -> Result<Self, String> {
        if token.load(Ordering::Relaxed) {
            return Err("Model loading cancelled".into());
        }
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .ok_or_else(|| "File has no extension".to_string())?;
        let format = ModelFormat::from_path(path)
            .ok_or_else(|| format!("Unsupported 3D file format: .{}", ext))?;
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("3D Model")
            .to_string();

        match format {
            ModelFormat::Las
            | ModelFormat::Laz
            | ModelFormat::E57
            | ModelFormat::Colmap
            | ModelFormat::Scene(_)
            | ModelFormat::Scad
            | ModelFormat::Bvh
            | ModelFormat::Urdf
            | ModelFormat::Sdf => {
                let directory = crate::kernel_interface::DocumentResources::new(path).ok();
                Self::load_spatial_input(path, input, limit != usize::MAX, token, |name| {
                    directory.as_ref()?.open_reference(name).ok()
                })
            }
            ModelFormat::Step
            | ModelFormat::Iges
            | ModelFormat::Brep
            | ModelFormat::StepZip
            | ModelFormat::Parasolid
            | ModelFormat::Dwg => {
                let bytes = cad::source(path, input, limit)?;
                cad::load(bytes, name, format, token)
            }
            ModelFormat::Dxf
            | ModelFormat::ThreeMf
            | ModelFormat::Amf
            | ModelFormat::Ply
            | ModelFormat::Vrm
            | ModelFormat::Stl => {
                let bytes = inputs::bounded(input, limit.min(format.buffer_limit()))?;
                Self::load_bytes(&bytes, ext, name)
            }
            ModelFormat::Obj => {
                let bytes = inputs::obj_source(input, limit, token)?;
                obj::parse(&bytes, Some(path), name, token).map(|(model, _)| model)
            }
            ModelFormat::Gltf => Self::load_gltf_file(path, input, limit, name),
            ModelFormat::Fbx => {
                input.rewind().map_err(|error| error.to_string())?;
                let input = input.try_clone().map_err(|error| error.to_string())?;
                let stream = if limit == usize::MAX {
                    ufbx::Stream::File(input)
                } else {
                    ufbx::Stream::Read(Box::new(input.take(limit as u64)))
                };
                Self::build_mesh(name, ModelFormat::Fbx, fbx::load(stream)?)
            }
        }
    }

    /// Loads a 3D model from disk, caching the parsed mesh in memory.
    ///
    /// Reuses an `Arc<Model3d>` while the source and its known resource revisions
    /// match, avoiding repeat mesh parsing during animation and turntable rendering.
    pub fn load_cached<P: AsRef<Path>>(path: P) -> Result<Arc<Self>, String> {
        let path = path.as_ref();
        Self::load_cached_input(path, inputs::open(path)?, usize::MAX)
    }

    /// Loads a cached mesh using an already guarded regular-file handle.
    ///
    /// Uses `path` to select the format, locate relative resources, and name
    /// the cache entry. The source size, revision, and payload come from `input`.
    ///
    /// # Errors
    /// Returns an error if the input exceeds the byte limit, changes during
    /// import, or cannot be decoded.
    pub fn load_cached_input(path: &Path, input: File, limit: usize) -> Result<Arc<Self>, String> {
        Self::load_cached_input_cancellable(path, input, limit, &AtomicBool::new(false))
    }

    /// Load a pinned model with cancellation for external conversion workers.
    ///
    /// # Errors
    /// Reports import failures, cancellations and changes to the pinned input.
    pub fn load_cached_input_cancellable(
        path: &Path,
        mut input: File,
        limit: usize,
        token: &AtomicBool,
    ) -> Result<Arc<Self>, String> {
        let source = pinned_revision(&input).ok_or("Invalid mesh file")?;
        if source.len > limit as u64 {
            return Err("Mesh exceeds the source import limit.".into());
        }
        if token.load(Ordering::Relaxed) {
            return Err("Model loading cancelled".into());
        }
        let mut identity = model_cache_identity(path, &mut input, &source, limit);
        let cached = ModelCache::lookup(path, identity.as_ref());
        let newly_loaded = cached.is_none();
        let model = match cached {
            Some(model) => model,
            None if ModelFormat::from_path(path) == Some(ModelFormat::Obj) => {
                let bytes = inputs::obj_source(&mut input, limit, token)?;
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("3D Model");
                let (mesh, dependencies) = obj::parse(&bytes, Some(path), name.into(), token)?;
                identity = Some(ModelCacheIdentity {
                    source: source.clone(),
                    dependencies,
                });
                Arc::new(mesh)
            }
            None => Arc::new(Self::load_input(path, &mut input, limit, token)?),
        };
        if pinned_revision(&input).as_ref() != Some(&source) {
            return Err("Mesh changed during import.".into());
        }
        if token.load(Ordering::Relaxed) {
            return Err("Model loading cancelled".into());
        }
        if newly_loaded {
            ModelCache::remember(path, identity, &model);
        }
        Ok(model)
    }

    // An immutable viewer can reuse captured companions, but a fresh open
    // must resolve OpenSCAD references that have no tracked file revisions.
    fn cacheable(&self) -> bool {
        self.details.scad_error.is_none()
            && self
                .details
                .scad
                .as_ref()
                .is_none_or(|s| s.missing.is_empty() && s.references().next().is_none())
    }

    /// Loads raw bytes for the given format extension.
    pub fn load_bytes(buffer: &[u8], ext: &str, default_name: String) -> Result<Self, String> {
        let format = ModelFormat::from_extension(ext)
            .ok_or_else(|| format!("Unsupported 3D file format: .{}", ext))?;
        match format {
            ModelFormat::Step
            | ModelFormat::Iges
            | ModelFormat::Brep
            | ModelFormat::StepZip
            | ModelFormat::Parasolid
            | ModelFormat::Dwg => {
                if buffer.len() > cad::INPUT {
                    return Err("CAD source exceeds the 64 MiB limit".into());
                }
                cad::load(
                    buffer.to_vec(),
                    default_name,
                    format,
                    &AtomicBool::new(false),
                )
            }
            ModelFormat::E57 => {
                lidar::scans(std::io::Cursor::new(buffer), false, &AtomicBool::new(false))?
                    .mesh(default_name, format)
            }
            ModelFormat::Colmap => Err("A COLMAP reconstruction needs a named source file".into()),
            ModelFormat::Las | ModelFormat::Laz => {
                lidar::read(std::io::Cursor::new(buffer), false, &AtomicBool::new(false))?
                    .mesh(default_name, format)
            }
            ModelFormat::Urdf
            | ModelFormat::Sdf
            | ModelFormat::Bvh
            | ModelFormat::Scad
            | ModelFormat::Scene(_) => {
                if buffer.len() > format.scene_limit().unwrap_or_default() {
                    return Err("Scene exceeds the preview limit".into());
                }
                format.decode_scene(
                    default_name,
                    buffer.into(),
                    |_| None,
                    &AtomicBool::new(false),
                )
            }
            ModelFormat::Dxf => dxf::parse(buffer)?.mesh(default_name, format),
            ModelFormat::ThreeMf => printing::three_mf(buffer)?.mesh(default_name, format),
            ModelFormat::Amf => printing::amf(buffer)?.mesh(default_name, format),
            ModelFormat::Ply => ply::parse(buffer)?.mesh(default_name, format),
            ModelFormat::Vrm => vrm::parse(buffer)?.mesh(default_name, format),
            ModelFormat::Stl => {
                let geom = scenix_loader::stl::load_bytes(buffer)
                    .map_err(|e| format!("Failed to parse STL bytes: {:?}", e))?;
                let triangles = geometry_to_triangles(&geom, None);
                Self::build_mesh(default_name, ModelFormat::Stl, triangles)
            }
            ModelFormat::Obj => obj::parse(buffer, None, default_name, &AtomicBool::new(false))
                .map(|(model, _)| model),
            ModelFormat::Gltf | ModelFormat::Fbx => Self::import_temporary(buffer, ext),
        }
    }

    fn import_temporary(buffer: &[u8], ext: &str) -> Result<Self, String> {
        let mut temp = tempfile::Builder::new()
            .suffix(&format!(".{}", ext))
            .tempfile()
            .map_err(|e| format!("Failed to create temporary 3D file: {}", e))?;
        temp.write_all(buffer)
            .map_err(|e| format!("Failed to write temporary 3D data: {}", e))?;
        Self::load_file(temp.path())
    }

    fn load_gltf_file(
        path: &Path,
        file: &mut File,
        limit: usize,
        name: String,
    ) -> Result<Self, String> {
        let input = inputs::Prepared::gltf(path, file, limit)?;
        let loader = scenix_loader::GltfLoader::new();
        let gltf_asset = loader
            .load(input.path())
            .map_err(|e| format!("Failed to parse glTF file: {:?}", e))?;
        let mut all_triangles = Vec::new();
        for geom in gltf_asset.meshes.values() {
            let tris = geometry_to_triangles(geom, None);
            all_triangles.extend(tris);
        }
        Self::build_mesh(name, ModelFormat::Gltf, all_triangles)
    }

    /// Computes bounding box and geometric center for a set of triangles,
    /// subsampling thumbnail triangles according to the configured preview triangle budget.
    pub fn build_mesh(
        name: String,
        format: ModelFormat,
        triangles: Vec<Triangle>,
    ) -> Result<Self, String> {
        Self::build_mesh_with_budget(name, format, triangles, preview_triangle_limit())
    }

    /// Computes bounding box and geometric center for a set of triangles with an explicit preview triangle budget.
    pub fn build_mesh_with_budget(
        name: String,
        format: ModelFormat,
        triangles: Vec<Triangle>,
        preview_budget: usize,
    ) -> Result<Self, String> {
        Self::from_geometry(
            name,
            format,
            import::Geometry {
                triangles,
                ..Default::default()
            },
            preview_budget,
        )
    }

    /// Counts primitives by type for model badges and thumbnails.
    pub fn summary(&self) -> String {
        if self.is_step_outline() {
            return "STEP edges · refining surfaces".into();
        }
        if self.details.scad_error.is_some() {
            return "Source only".into();
        }
        if !self.triangles.is_empty() {
            return format!("{} triangles", self.triangles.len());
        }
        if let Some(cloud) = &self.details.cloud {
            return cloud.summary();
        }
        if let Some(rig) = &self.details.rig {
            let kind = if matches!(self.format, ModelFormat::Urdf | ModelFormat::Sdf) {
                "link"
            } else {
                "joint"
            };
            let count = rig.joints.len();
            return format!("{count} {kind}{}", if count == 1 { "" } else { "s" });
        }
        let primitive = if self.format == ModelFormat::Ply {
            "points"
        } else {
            "strokes"
        };
        format!("{} {primitive}", self.details.marks.len())
    }

    /// The isolated converter sees only a fixed input name and these bytes.
    /// Never share a caller's source name, directory or unresolved dependencies.
    fn convert_standalone(
        name: String,
        bytes: Vec<u8>,
        format: ModelFormat,
        token: &AtomicBool,
        convert: impl FnOnce(Vec<u8>) -> Result<import::Geometry, String>,
    ) -> Result<Self, String> {
        static MODELS: crate::preview_cache::Cache<(ModelFormat, usize), Model3d> =
            crate::preview_cache::Cache::new(16 << 20);
        let limit = preview_triangle_limit();
        let model = MODELS.render_input(bytes, (format, limit), token, |bytes| {
            let mesh = Self::from_geometry(String::new(), format, convert(bytes)?, limit)?;
            let cost = model_retained_bytes(&mesh);
            Ok((mesh, cost))
        })?;
        let mut mesh = Arc::unwrap_or_clone(model);
        mesh.name = name;
        Ok(mesh)
    }

    fn from_geometry(
        name: String,
        format: ModelFormat,
        data: import::Geometry,
        preview_budget: usize,
    ) -> Result<Self, String> {
        let import::Geometry { triangles, details } = data;
        if triangles.is_empty() && details.marks.is_empty() {
            if details.scad_error.is_some() {
                return Ok(Self {
                    name,
                    format,
                    details,
                    triangles,
                    thumbnail_triangles: Vec::new(),
                    min_bounds: Vec3::ZERO,
                    max_bounds: Vec3::ZERO,
                    size: Vec3::ZERO,
                    center: Vec3::ZERO,
                    max_dimension: 1.,
                });
            }
            return Err("3D model contains no geometry".to_string());
        }

        let [min_bounds, max_bounds] = mesh_bounds(&triangles, &details.marks)?;
        let center = (min_bounds + max_bounds).scale(0.5);
        let size = max_bounds - min_bounds;
        let max_dimension = size.x.max(size.y).max(size.z).max(0.001);

        let step = triangles.len().div_ceil(preview_budget.max(100)).max(1);
        let thumbnail_triangles = if step > 1 {
            triangles.iter().step_by(step).copied().collect()
        } else {
            triangles.clone()
        };

        Ok(Self {
            name,
            format,
            details,
            triangles,
            thumbnail_triangles,
            min_bounds,
            max_bounds,
            center,
            size,
            max_dimension,
        })
    }
}

fn mesh_bounds(triangles: &[Triangle], marks: &[Mark]) -> Result<[Vec3; 2], String> {
    use rayon::prelude::*;

    let corners = |t: &Triangle| [t.v1, t.v2, t.v3];
    let marks = marks
        .iter()
        .flat_map(|mark| std::iter::once(mark.start).chain(mark.end));
    if triangles.len() < 32_768 {
        return point_bounds(triangles.iter().flat_map(corners).chain(marks));
    }
    // Read contiguous ranges of the mesh on the shared pool. Keep each
    // partial result small and validate every vertex before combining it.
    let chunks: Result<Vec<_>, _> = triangles
        .par_chunks(8192)
        .map(|chunk| point_bounds(chunk.iter().flat_map(corners)))
        .collect();
    point_bounds(chunks?.into_iter().flatten().chain(marks))
}

fn point_bounds(points: impl Iterator<Item = Vec3>) -> Result<[Vec3; 2], String> {
    let mut lo = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
    let mut hi = lo.scale(-1.);
    for v in points {
        if !v.x.is_finite() || !v.y.is_finite() || !v.z.is_finite() {
            return Err("Non-finite model vertex".into());
        }
        lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
        hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
    }
    Ok([lo, hi])
}

fn geometry_to_triangles(geom: &scenix_mesh::Geometry, color: Option<[f32; 4]>) -> Vec<Triangle> {
    use rayon::prelude::*;
    if !geom.indices.is_empty() {
        let faces = geom.indices.as_chunks::<3>().0;
        let valid = |chunk: &[u32; 3]| chunk.iter().all(|&i| (i as usize) < geom.positions.len());
        let project = |chunk: &[u32; 3]| {
            let get = |values: &[scenix_math::Vec3]| {
                chunk.map(|i| {
                    let v = values[i as usize];
                    Vec3::new(v.x, v.y, v.z)
                })
            };
            let normals = chunk
                .iter()
                .all(|&i| (i as usize) < geom.normals.len())
                .then(|| get(&geom.normals));
            Triangle::oriented(get(&geom.positions), normals, color)
        };
        // Keep the parallel iterator indexed so Rayon can fill the output
        // directly. Preserve the per-face fallback for partial geometry.
        if faces.len() >= 32_768 && faces.iter().all(valid) {
            return faces.par_iter().with_min_len(4_096).map(project).collect();
        }
        return faces
            .iter()
            .filter(|face| valid(face))
            .map(project)
            .collect();
    }
    let mut triangles = Vec::with_capacity(geom.positions.len() / 3);
    for chunk in geom.positions.as_chunks::<3>().0 {
        let v1 = Vec3::new(chunk[0].x, chunk[0].y, chunk[0].z);
        let v2 = Vec3::new(chunk[1].x, chunk[1].y, chunk[1].z);
        let v3 = Vec3::new(chunk[2].x, chunk[2].y, chunk[2].z);
        let normal = v2.sub(v1).cross(v3.sub(v1)).normalize();
        triangles.push(Triangle {
            normal,
            v1,
            v2,
            v3,
            color,
        });
    }
    triangles
}

#[cfg(test)]
mod tests {
    #[test]
    fn direct_mesh_and_material_readers_reject_kernel_aliases() {
        let directory = tempfile::tempdir().unwrap();
        for extension in ["stl", "fbx"] {
            let path = directory.path().join(format!("interface.{extension}"));
            std::os::unix::fs::symlink("/dev/null", &path).unwrap();
            assert!(
                super::Model3d::load_file(&path)
                    .err()
                    .unwrap()
                    .contains("inspection-only")
            );
        }
        let path = directory.path().join("interface.mtl");
        std::os::unix::fs::symlink("/proc/uptime", &path).unwrap();
        assert!(
            super::materials::load(&path)
                .err()
                .unwrap()
                .contains("inspection-only")
        );
        assert!(
            obj_libraries_for_path(&path)
                .err()
                .unwrap()
                .contains("inspection-only")
        );
    }

    use super::*;

    fn obj_libraries_for_path(path: &Path) -> Result<Vec<PathBuf>, String> {
        obj::libraries(&inputs::bounded(
            &mut inputs::open(path)?,
            inputs::MAX_SOURCE,
        )?)
    }

    fn cache_identity_for_path(path: &Path) -> Option<ModelCacheIdentity> {
        let mut input = inputs::open(path).ok()?;
        let source = pinned_revision(&input)?;
        model_cache_identity(path, &mut input, &source, inputs::MAX_SOURCE)
    }

    #[test]
    fn limited_model_load_checks_and_parses_the_pinned_input_after_path_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mesh.obj");
        let obj = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        std::fs::write(&path, obj).unwrap();
        let input = inputs::open(&path).unwrap();
        let rejected = inputs::open(&path).unwrap();
        std::fs::rename(&path, temp.path().join("original.obj")).unwrap();
        std::os::unix::fs::symlink("/dev/null", &path).unwrap();
        let model = Model3d::load_cached_input(&path, input, obj.len()).unwrap();
        assert_eq!(model.triangles.len(), 1);
        assert_eq!(
            Model3d::load_cached_input(&path, rejected, obj.len() - 1).unwrap_err(),
            "Mesh exceeds the source import limit."
        );
        assert!(Model3d::load_cached(&path).is_err());
    }

    #[test]
    fn model_import_and_cache_reject_resources_outside_the_source_directory() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("local");
        std::fs::create_dir(&base).unwrap();
        let outside = temp.path().join("outside.dat");
        std::fs::write(&outside, b"newmtl color\n").unwrap();
        let absolute = outside.to_str().unwrap();
        let file_uri = format!("file://{absolute}");
        std::os::unix::fs::symlink("../outside.dat", base.join("alias.dat")).unwrap();
        let obj = base.join("mesh.obj");
        let gltf = base.join("mesh.gltf");
        for name in [
            absolute,
            &file_uri,
            "../outside.dat",
            "alias.dat",
            "..\\outside.dat",
        ] {
            std::fs::write(&obj, format!("mtllib {name}\nv 0 0 0\n")).unwrap();
            assert!(Model3d::load_cached(&obj).is_err(), "{name}");
            assert!(cache_identity_for_path(&obj).is_none(), "{name}");
        }
        for name in [
            absolute,
            &file_uri,
            "%2e%2e%2foutside.dat",
            "alias.dat",
            "%5coutside.dat",
        ] {
            let json = serde_json::json!({"asset":{"version":"2.0"},"buffers":[{"uri":name,"byteLength":13}]});
            std::fs::write(&gltf, serde_json::to_vec(&json).unwrap()).unwrap();
            assert!(
                inputs::Prepared::gltf(
                    &gltf,
                    &mut inputs::open(&gltf).unwrap(),
                    inputs::MAX_SOURCE
                )
                .is_err(),
                "{name}"
            );
            assert!(cache_identity_for_path(&gltf).is_none(), "{name}");
        }
    }

    #[test]
    fn material_discovery_caps_source_lines_and_library_references() {
        let temp = tempfile::tempdir().unwrap();
        let obj = temp.path().join("mesh.obj");
        std::fs::write(&obj, "mtllib local.mtl\n".repeat(inputs::MAX_RESOURCES)).unwrap();
        assert_eq!(
            obj_libraries_for_path(&obj).unwrap().len(),
            inputs::MAX_RESOURCES
        );
        std::fs::write(&obj, "mtllib local.mtl\n".repeat(inputs::MAX_RESOURCES + 1)).unwrap();
        assert!(obj_libraries_for_path(&obj).is_err());
        std::fs::write(&obj, " ".repeat(2 * 1024 * 1024)).unwrap();
        assert!(obj_libraries_for_path(&obj).is_err());
        std::fs::File::create(&obj)
            .unwrap()
            .set_len(inputs::MAX_SOURCE as u64 + 1)
            .unwrap();
        assert!(obj_libraries_for_path(&obj).is_err());
    }

    #[test]
    fn wavefront_texture_preview_checks_stay_in_the_original_directory() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("local");
        std::fs::create_dir(&base).unwrap();
        let library = base.join("colors.mtl");
        std::fs::write(
            &library,
            "newmtl red\nmap_Kd color.png\nmap_Ka ../secret.png\nmap_Ks alias.png\n",
        )
        .unwrap();
        std::fs::write(base.join("color.png"), b"local").unwrap();
        std::fs::write(temp.path().join("secret.png"), b"external").unwrap();
        std::os::unix::fs::symlink("../secret.png", base.join("alias.png")).unwrap();
        let materials = materials::load(&library).unwrap();
        let textures = &materials[0].textures;
        assert_eq!(
            textures
                .iter()
                .map(materials::TextureReference::available)
                .collect::<Vec<_>>(),
            [true, false, false]
        );
        std::fs::remove_file(base.join("color.png")).unwrap();
        assert!(!textures[0].available());
    }

    #[test]
    fn replaced_model_inode_does_not_reuse_cache_with_same_size_and_timestamp() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("triangle.obj");
        std::fs::write(&path, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        let first = Model3d::load_cached(&path).unwrap();
        std::fs::rename(&path, temp.path().join("old.obj")).unwrap();
        std::fs::write(&path, "v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n").unwrap();
        std::fs::File::open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let replacement = Model3d::load_cached(&path).unwrap();
        assert!(!Arc::ptr_eq(&first, &replacement));
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/proc/uptime", &path).unwrap();
        assert!(Model3d::load_cached(&path).is_err());
    }
    fn cache_identity(revision: u64) -> ModelCacheIdentity {
        ModelCacheIdentity {
            source: FileRevision {
                device: 0,
                inode: 0,
                modified: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(revision),
                changed: (0, 0),
                len: revision,
            },
            dependencies: Vec::new(),
        }
    }

    fn cache_model(triangle_count: usize) -> Arc<Model3d> {
        let triangle = Triangle::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
        Arc::new(Model3d {
            name: "cache test model".to_owned(),
            format: ModelFormat::Stl,
            details: Default::default(),
            triangles: vec![triangle; triangle_count],
            thumbnail_triangles: Vec::new(),
            min_bounds: Vec3::ZERO,
            max_bounds: Vec3::ZERO,
            center: Vec3::ZERO,
            size: Vec3::ZERO,
            max_dimension: 0.0,
        })
    }

    fn cache_has_path(cache: &ModelCache, path: &Path) -> bool {
        cache.entries.contains_key(path)
    }

    #[test]
    fn model_cache_byte_budget_evicts_entries_and_keeps_returned_arc_valid() {
        let mut cache = ModelCache::default();
        let first = cache_model(1);
        let second = cache_model(1);
        let entry_bytes = model_retained_bytes(&first);
        cache.insert(
            PathBuf::from("first.stl"),
            cache_identity(1),
            Arc::clone(&first),
            entry_bytes * 2 - 1,
            16,
        );
        cache.insert(
            PathBuf::from("second.stl"),
            cache_identity(2),
            Arc::clone(&second),
            entry_bytes * 2 - 1,
            16,
        );

        assert!(!cache_has_path(&cache, Path::new("first.stl")));
        assert!(cache_has_path(&cache, Path::new("second.stl")));
        assert_eq!(cache.retained_bytes, model_retained_bytes(&second));
        assert_eq!(first.triangles.len(), 1);
    }

    #[test]
    fn model_cache_evicts_least_recently_used_entry() {
        let mut cache = ModelCache::default();
        let a = PathBuf::from("a.stl");
        let b = PathBuf::from("b.stl");
        let c = PathBuf::from("c.stl");
        cache.insert(a.clone(), cache_identity(1), cache_model(1), usize::MAX, 2);
        cache.insert(b.clone(), cache_identity(2), cache_model(1), usize::MAX, 2);
        assert!(cache.get(&a, &cache_identity(1)).is_some());
        cache.insert(c.clone(), cache_identity(3), cache_model(1), usize::MAX, 2);

        assert!(cache_has_path(&cache, &a));
        assert!(!cache_has_path(&cache, &b));
        assert!(cache_has_path(&cache, &c));
    }

    #[test]
    fn model_cache_replaces_stale_revision_for_same_path() {
        let mut cache = ModelCache::default();
        let path = PathBuf::from("revisioned.stl");
        let old = cache_model(1);
        let new = cache_model(2);
        cache.insert(
            path.clone(),
            cache_identity(1),
            Arc::clone(&old),
            usize::MAX,
            16,
        );
        assert!(cache.get(&path, &cache_identity(2)).is_none());
        assert!(!cache_has_path(&cache, &path));

        cache.insert(
            path.clone(),
            cache_identity(2),
            Arc::clone(&new),
            usize::MAX,
            16,
        );
        let cached = cache.get(&path, &cache_identity(2)).unwrap();
        assert!(Arc::ptr_eq(&cached, &new));
        assert!(!Arc::ptr_eq(&cached, &old));
        assert_eq!(cache.entries.len(), 1);
    }

    #[test]
    fn model_cache_bypasses_entries_larger_than_budget() {
        let mut cache = ModelCache::default();
        let oversized = cache_model(10);
        let bytes = model_retained_bytes(&oversized);
        cache.insert(
            PathBuf::from("large.stl"),
            cache_identity(1),
            Arc::clone(&oversized),
            bytes - 1,
            16,
        );

        assert!(cache.entries.is_empty());
        assert_eq!(cache.retained_bytes, 0);
        assert_eq!(oversized.triangles.len(), 10);
    }

    #[test]
    fn test_ascii_stl_parsing() {
        let ascii_stl = r#"solid simple_triangle
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 10 0 0
      vertex 0 10 0
    endloop
  endfacet
endsolid simple_triangle
"#;
        let mesh = Model3d::parse_bytes(ascii_stl.as_bytes(), "simple".to_string()).unwrap();
        assert_eq!(mesh.triangles.len(), 1);
        assert_eq!(mesh.triangles[0].v2, Vec3::new(10.0, 0.0, 0.0));
        assert!((mesh.max_dimension - 10.0).abs() < 1e-4);
    }

    #[test]
    fn test_binary_stl_roundtrip() {
        let mut bytes = vec![0u8; 84 + 50];
        // 1 triangle
        bytes[80] = 1;
        // Normal 0, 0, 1
        let normal_z_bytes = 1.0f32.to_le_bytes();
        bytes[84 + 8..84 + 12].copy_from_slice(&normal_z_bytes);
        // v1 = 0, 0, 0
        // v2 = 20, 0, 0
        let v2_x = 20.0f32.to_le_bytes();
        bytes[84 + 24..84 + 28].copy_from_slice(&v2_x);
        // v3 = 0, 20, 0
        let v3_y = 20.0f32.to_le_bytes();
        bytes[84 + 40..84 + 44].copy_from_slice(&v3_y);

        let mesh = Model3d::parse_bytes(&bytes, "bin_model".to_string()).unwrap();
        assert_eq!(mesh.triangles.len(), 1);
        assert!((mesh.max_dimension - 20.0).abs() < 1e-4);
    }

    #[test]
    fn test_obj_parsing_from_bytes() {
        let obj_data = r#"
o Cube
v 0.0 0.0 0.0
v 1.0 0.0 0.0
v 0.0 1.0 0.0
vn 0.0 0.0 1.0
f 1//1 2//1 3//1
"#;
        let model =
            Model3d::load_bytes(obj_data.as_bytes(), "obj", "TestCube".to_string()).unwrap();
        assert_eq!(model.format, ModelFormat::Obj);
        assert_eq!(model.triangles.len(), 1);
        assert!((model.max_dimension - 1.0).abs() < 1e-4);
    }

    #[test]
    fn test_gltf_parsing_from_bytes() {
        let gltf_json = r#"{
  "asset": { "version": "2.0" },
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "mesh": 0 }],
  "meshes": [{
    "primitives": [{
      "attributes": { "POSITION": 0 }
    }]
  }],
  "buffers": [{
    "uri": "data:application/octet-stream;base64,AAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAAAA",
    "byteLength": 36
  }],
  "bufferViews": [{
    "buffer": 0,
    "byteOffset": 0,
    "byteLength": 36
  }],
  "accessors": [{
    "bufferView": 0,
    "byteOffset": 0,
    "componentType": 5126,
    "count": 3,
    "type": "VEC3",
    "max": [1.0, 1.0, 0.0],
    "min": [0.0, 0.0, 0.0]
  }]
}"#;
        let model =
            Model3d::load_bytes(gltf_json.as_bytes(), "gltf", "TestGltf".to_string()).unwrap();
        assert_eq!(model.format, ModelFormat::Gltf);
        assert_eq!(model.triangles.len(), 1);
        assert!((model.max_dimension - 1.0).abs() < 1e-4);
    }

    #[test]
    fn test_model3d_projection_and_geometry() {
        let v0 = Vec3::new(0.0, 0.0, 0.0);
        let v1 = Vec3::new(10.0, 0.0, 0.0);
        let v2 = Vec3::new(5.0, 10.0, 0.0);
        let v3 = Vec3::new(5.0, 5.0, 10.0);

        let triangles = vec![
            Triangle::new(Vec3::new(0.0, 0.0, -1.0), v0, v1, v2),
            Triangle::new(Vec3::new(0.0, -0.894, 0.447), v0, v1, v3),
            Triangle::new(Vec3::new(0.894, 0.447, 0.447), v1, v2, v3),
            Triangle::new(Vec3::new(-0.894, 0.447, 0.447), v2, v0, v3),
        ];

        let mesh =
            Model3d::build_mesh("Tetrahedron".to_string(), ModelFormat::Stl, triangles).unwrap();
        assert_eq!(mesh.triangles.len(), 4);
        assert_eq!(mesh.min_bounds, Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(mesh.max_bounds, Vec3::new(10.0, 10.0, 10.0));
        assert_eq!(mesh.center, Vec3::new(5.0, 5.0, 5.0));
        assert_eq!(mesh.max_dimension, 10.0);
    }

    #[test]
    fn test_is_3d_model_file() {
        assert!(is_3d_model_file("part.stl"));
        assert!(is_3d_model_file("PART.STL"));
        assert!(is_3d_model_file("mesh.obj"));
        assert!(is_3d_model_file("model.gltf"));
        assert!(is_3d_model_file("asset.glb"));
        assert!(!is_3d_model_file("photo.png"));
        assert!(!is_3d_model_file("code.rs"));
    }

    #[test]
    fn test_load_cached_roundtrip() {
        let ascii_stl = r#"solid test_cache
  facet normal 0 0 1
    outer loop
      vertex 0 0 0
      vertex 1 0 0
      vertex 0 1 0
    endloop
  endfacet
endsolid test_cache
"#;
        let tmp = std::env::temp_dir().join("cached_test.stl");
        std::fs::write(&tmp, ascii_stl.as_bytes()).unwrap();

        let m1 = Model3d::load_cached(&tmp).unwrap();
        let m2 = Model3d::load_cached(&tmp).unwrap();
        assert_eq!(m1.name, "cached_test");
        assert!(std::sync::Arc::ptr_eq(&m1, &m2));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn cached_gltf_reloads_when_external_buffer_revision_changes() {
        let temp_dir = tempfile::tempdir().unwrap();
        let gltf_path = temp_dir.path().join("mesh.gltf");
        let buffer_path = temp_dir.path().join("mesh.bin");
        let gltf_json = r#"{
  "asset": { "version": "2.0" },
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "mesh": 0 }],
  "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
  "buffers": [{ "uri": "mesh.bin", "byteLength": 36 }],
  "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }],
  "accessors": [{
    "bufferView": 0,
    "componentType": 5126,
    "count": 3,
    "type": "VEC3",
    "max": [1.0, 1.0, 0.0],
    "min": [0.0, 0.0, 0.0]
  }]
}"#;
        std::fs::write(&gltf_path, gltf_json).unwrap();

        let write_triangle_buffer = |second_vertex_x: f32| {
            let mut bytes = Vec::with_capacity(36);
            for coordinate in [0.0_f32, 0.0, 0.0, second_vertex_x, 0.0, 0.0, 0.0, 1.0, 0.0] {
                bytes.extend_from_slice(&coordinate.to_le_bytes());
            }
            std::fs::write(&buffer_path, bytes).unwrap();
        };
        write_triangle_buffer(1.0);

        let first = Model3d::load_cached(&gltf_path).unwrap();
        assert_eq!(first.triangles.len(), 1);
        assert_eq!(first.triangles[0].v2.x, 1.0);
        let cached = Model3d::load_cached(&gltf_path).unwrap();
        assert!(Arc::ptr_eq(&first, &cached));

        // Ensure the metadata revision changes even on filesystems with coarse
        // modification-time granularity; the buffer size stays constant.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        write_triangle_buffer(2.0);

        let updated = Model3d::load_cached(&gltf_path).unwrap();
        assert!(!Arc::ptr_eq(&first, &updated));
        assert_eq!(updated.triangles[0].v2.x, 2.0);
    }

    #[test]
    fn cached_gltf_tracks_external_image_revision_and_bypasses_missing_images() {
        let temp_dir = tempfile::tempdir().unwrap();
        let gltf_path = temp_dir.path().join("mesh.gltf");
        let image_path = temp_dir.path().join("texture.png");
        let gltf_json = r#"{
  "asset": { "version": "2.0" },
  "scenes": [{ "nodes": [0] }],
  "nodes": [{ "mesh": 0 }],
  "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
  "buffers": [{ "uri": "mesh.bin", "byteLength": 36 }],
  "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }],
  "accessors": [{
    "bufferView": 0,
    "componentType": 5126,
    "count": 3,
    "type": "VEC3",
    "max": [1.0, 1.0, 0.0],
    "min": [0.0, 0.0, 0.0]
  }],
  "images": [{ "uri": "texture.png" }]
}"#;
        std::fs::write(&gltf_path, gltf_json).unwrap();
        let mut buffer = Vec::with_capacity(36);
        for coordinate in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            buffer.extend_from_slice(&coordinate.to_le_bytes());
        }
        std::fs::write(temp_dir.path().join("mesh.bin"), buffer).unwrap();

        let write_pixel = |rgba: [u8; 4]| {
            let image = image::DynamicImage::ImageRgba8(
                image::RgbaImage::from_raw(1, 1, rgba.to_vec()).unwrap(),
            );
            let mut encoded = std::io::Cursor::new(Vec::new());
            image
                .write_to(&mut encoded, image::ImageFormat::Png)
                .unwrap();
            std::fs::write(&image_path, encoded.into_inner()).unwrap();
        };
        write_pixel([255, 0, 0, 255]);
        let initial_image_len = std::fs::metadata(&image_path).unwrap().len();

        let first = Model3d::load_cached(&gltf_path).unwrap();
        let cached = Model3d::load_cached(&gltf_path).unwrap();
        assert!(Arc::ptr_eq(&first, &cached));

        // Keep the image byte length constant while ensuring its metadata
        // revision changes on filesystems with coarse timestamp granularity.
        std::thread::sleep(std::time::Duration::from_millis(1100));
        write_pixel([0, 255, 0, 255]);
        assert_eq!(
            std::fs::metadata(&image_path).unwrap().len(),
            initial_image_len
        );

        let updated = Model3d::load_cached(&gltf_path).unwrap();
        assert!(!Arc::ptr_eq(&first, &updated));
        assert_eq!(updated.triangles, first.triangles);

        std::fs::remove_file(&image_path).unwrap();
        assert!(Model3d::load_cached(&gltf_path).is_err());
    }

    #[test]
    fn gltf_cache_bypasses_uri_forms_with_importer_specific_resolution() {
        let temp_dir = tempfile::tempdir().unwrap();
        let gltf_path = temp_dir.path().join("mesh.gltf");
        std::fs::write(
            &gltf_path,
            r#"{
  "asset": { "version": "2.0" },
  "buffers": [],
  "images": [{ "uri": "texture?.png" }]
}"#,
        )
        .unwrap();

        assert!(cache_identity_for_path(&gltf_path).is_none());
    }

    #[test]
    fn scene_cache_distinguishes_standalone_and_potential_companion_files() {
        let dir = tempfile::tempdir().unwrap();
        for (ext, reference) in [
            ("usda", b"#usda 1.0\n@base.usda@".as_slice()),
            ("wrl", b"url [\"swatch.png\"]"),
            ("dae", b"<init_from>albedo.png</init_from>"),
            ("x3d", b"<ImageTexture url='image.jpg'/>"),
            ("3ds", b"\0\xa3....texture.bmp\0"),
        ] {
            let path = dir.path().join(format!("scene.{ext}"));
            std::fs::write(&path, b"standalone").unwrap();
            assert!(cache_identity_for_path(&path).is_some(), "{ext}");
            std::fs::write(&path, reference).unwrap();
            assert!(cache_identity_for_path(&path).is_none(), "{ext}");
        }
    }

    #[test]
    fn glb_cache_identity_is_disabled_until_container_dependencies_are_scanned() {
        let temp_dir = tempfile::tempdir().unwrap();
        let glb_path = temp_dir.path().join("mesh.glb");
        std::fs::write(&glb_path, b"glTF").unwrap();

        assert!(cache_identity_for_path(&glb_path).is_none());
    }

    #[test]
    fn parallel_bounds_validate_interior_chunks_and_include_mark_endpoints() {
        let mut faces = vec![Triangle::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO); 50_000];
        faces[8240].v3 = Vec3::new(2., -1., 50.);
        let marks = [Mark {
            start: Vec3::new(-12., -5., 0.),
            end: Some(Vec3::new(6., 7., 0.)),
            color: None,
        }];
        assert_eq!(
            mesh_bounds(&faces, &marks).unwrap(),
            [Vec3::new(-12., -5., 0.), Vec3::new(6., 7., 50.)]
        );
        faces[31000].v2.z = f32::NAN;
        assert!(mesh_bounds(&faces, &marks).is_err());
    }

    #[test]
    fn test_build_mesh_with_budget() {
        let dummy_tri = Triangle::new(
            Vec3::new(0.0, 0.0, 1.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        );
        let triangles = vec![dummy_tri; 10_000];

        // Custom budget of 2,000 should downsample to ~2,000
        let mesh_low = Model3d::build_mesh_with_budget(
            "low".into(),
            ModelFormat::Stl,
            triangles.clone(),
            2_000,
        )
        .unwrap();
        assert_eq!(mesh_low.triangles.len(), 10_000);
        assert_eq!(mesh_low.thumbnail_triangles.len(), 2_000);

        // Custom budget of 20,000 should keep all 10,000
        let mesh_high =
            Model3d::build_mesh_with_budget("high".into(), ModelFormat::Stl, triangles, 20_000)
                .unwrap();
        assert_eq!(mesh_high.triangles.len(), 10_000);
        assert_eq!(mesh_high.thumbnail_triangles.len(), 10_000);
    }
}
