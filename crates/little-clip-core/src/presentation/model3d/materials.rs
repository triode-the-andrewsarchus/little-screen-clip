//! Bounded Wavefront material libraries shared by mesh and file previews.
use crate::kernel_interface::DocumentResources;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub shininess: f32,
    pub opacity: f32,
    pub optical_density: f32,
    pub textures: Vec<TextureReference>,
}

#[derive(Clone, Debug)]
pub struct TextureReference {
    pub kind: &'static str,
    pub name: String,
    target: Option<(Arc<DocumentResources>, PathBuf)>,
}
impl TextureReference {
    /// The validated relative reference, including any subdirectories.
    /// Document hosts must resolve it through their own pinned resource root.
    pub fn relative_path(&self) -> Option<&Path> {
        self.target.as_ref().map(|(_, path)| path.as_path())
    }

    /// Checks the current texture target within the original material directory.
    pub fn available(&self) -> bool {
        self.target
            .as_ref()
            .is_some_and(|(directory, relative)| directory.pin(relative).is_ok())
    }
}
impl Material {
    /// Returns the diffuse color and opacity used by compact mesh renderers.
    pub fn rgba(&self) -> [f32; 4] {
        [
            self.diffuse[0],
            self.diffuse[1],
            self.diffuse[2],
            self.opacity,
        ]
    }
}

pub fn is_material_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mtl"))
}

pub fn load(path: &Path) -> Result<Vec<Material>, String> {
    let file =
        crate::kernel_interface::open_content(path, true).map_err(|error| error.to_string())?;
    read(&file, Some(path))
}

/// Read an already guarded MTL. Pass the source path only for a local
/// document that may reference textures. Without it, retain just the
/// material parameters and never pin the parent directory.
pub fn read(file: &std::fs::File, local_path: Option<&Path>) -> Result<Vec<Material>, String> {
    let directory = local_path
        .map(DocumentResources::new)
        .transpose()
        .map_err(|e| e.to_string())?
        .map(Arc::new);
    let materials = parse(file)?;
    Ok(materials
        .into_iter()
        .map(|material| convert(material, directory.as_ref()))
        .collect())
}

pub(super) fn parse(file: &std::fs::File) -> Result<Vec<tobj::Material>, String> {
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("Material library exceeds the 2 MiB preview limit".into());
    }
    let (materials, _) = tobj::load_mtl_buf(&mut std::io::Cursor::new(bytes))
        .map_err(|error| format!("Cannot parse material library: {error}"))?;
    if materials.len() > 2048 {
        return Err("Material library exceeds the 2,048-material preview limit".into());
    }
    Ok(materials)
}

fn finite(value: Option<f32>, fallback: f32, maximum: f32) -> f32 {
    value
        .filter(|value| value.is_finite())
        .unwrap_or(fallback)
        .clamp(0.0, maximum)
}
fn color(value: Option<[f32; 3]>, fallback: [f32; 3]) -> [f32; 3] {
    value
        .unwrap_or(fallback)
        .map(|value| finite(Some(value), 0.5, 1.0))
}

/// Material counts and the first entry's declared parameters, without renderer defaults.
pub struct Inventory {
    pub materials: usize,
    pub textures: usize,
    pub roughness: Option<f32>,
    pub shininess: Option<f32>,
    pub name: String,
}

/// Count texture references without resolving names, loading pixels or pinning siblings.
///
/// # Errors
/// Returns an error for unsupported, empty or excessive material libraries.
pub fn inventory(file: &std::fs::File) -> Result<Inventory, String> {
    let mut materials = parse(file)?;
    let textures = materials
        .iter_mut()
        .map(|source| {
            texture_slots(source)
                .into_iter()
                .filter(|(_, v)| v.as_deref().is_some_and(|s| !s.trim().is_empty()))
                .count()
                + source
                    .unknown_param
                    .iter()
                    .filter(|(k, v)| {
                        !v.trim().is_empty()
                            && (k.starts_with("map_")
                                || matches!(
                                    k.as_str(),
                                    "norm" | "refl" | "disp" | "decal" | "bump"
                                ))
                    })
                    .count()
        })
        .sum();
    let first = materials.first().ok_or("Empty Wavefront material list")?;
    Ok(Inventory {
        materials: materials.len(),
        textures,
        roughness: first
            .unknown_param
            .get("Pr")
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| (0.0..=1.).contains(v)),
        shininess: first.shininess.filter(|v| v.is_finite() && *v >= 0.),
        name: first.name.clone(),
    })
}

fn texture_slots(source: &mut tobj::Material) -> [(&'static str, Option<String>); 6] {
    [
        ("Diffuse", source.diffuse_texture.take()),
        ("Ambient", source.ambient_texture.take()),
        ("Specular", source.specular_texture.take()),
        ("Normal", source.normal_texture.take()),
        ("Shininess", source.shininess_texture.take()),
        ("Opacity", source.dissolve_texture.take()),
    ]
}

pub(super) fn convert(
    mut source: tobj::Material,
    directory: Option<&Arc<DocumentResources>>,
) -> Material {
    let textures = texture_slots(&mut source)
        .into_iter()
        .filter_map(|(kind, value)| {
            let directory = directory?;
            let name = value.filter(|name| !name.is_empty())?;
            let target = DocumentResources::relative(&name)
                .ok()
                .map(|relative| (Arc::clone(directory), relative.to_owned()));
            let name = Path::new(&name)
                .file_name()
                .map(|filename| filename.to_string_lossy().into_owned())
                .unwrap_or(name);
            Some(TextureReference { kind, name, target })
        })
        .collect();
    Material {
        name: source.name,
        diffuse: color(source.diffuse, [0.65; 3]),
        specular: color(source.specular, [0.0; 3]),
        shininess: finite(source.shininess, 32.0, 1000.0),
        opacity: finite(source.dissolve, 1.0, 1.0),
        optical_density: finite(source.optical_density, 1.0, 10.0),
        textures,
    }
}
