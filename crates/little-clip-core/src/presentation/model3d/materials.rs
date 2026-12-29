//! Bounded Wavefront material libraries shared by mesh and file previews.
use super::inputs::{MAX_RESOURCES, MAX_SOURCE};
use crate::kernel_interface::DocumentResources;
use std::{
    io::{BufRead, BufReader, Read},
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
    let directory = DocumentResources::new(path).map_err(|error| error.to_string())?;
    load_with_resources(path, Some(&Arc::new(directory)))
}

pub(super) fn load_with_resources(
    path: &Path,
    directory: Option<&Arc<DocumentResources>>,
) -> Result<Vec<Material>, String> {
    const MAX_BYTES: u64 = 2 * 1024 * 1024;
    let file =
        crate::kernel_interface::open_content(path, true).map_err(|error| error.to_string())?;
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
    Ok(materials
        .into_iter()
        .map(|source| convert(source, directory))
        .collect())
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
fn convert(source: tobj::Material, directory: Option<&Arc<DocumentResources>>) -> Material {
    let textures = [
        ("Diffuse", source.diffuse_texture),
        ("Ambient", source.ambient_texture),
        ("Specular", source.specular_texture),
        ("Normal", source.normal_texture),
        ("Shininess", source.shininess_texture),
        ("Opacity", source.dissolve_texture),
    ]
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

/// Finds library declarations using the same filename-with-spaces rule as tobj.
pub(super) fn obj_library(line: &str) -> Result<Option<&Path>, String> {
    let line = line.trim();
    if line.split_whitespace().next() != Some("mtllib") {
        return Ok(None);
    }
    DocumentResources::relative(line[6..].trim())
        .map(Some)
        .map_err(|error| error.to_string())
}

pub(super) fn obj_libraries(
    file: &mut std::fs::File,
    limit: usize,
) -> Result<Vec<PathBuf>, String> {
    use std::io::Seek;

    const MAX_LINE: u64 = 1024 * 1024;
    let limit = limit.min(MAX_SOURCE);
    file.rewind().map_err(|error| error.to_string())?;
    if file.metadata().map_err(|error| error.to_string())?.len() > limit as u64 {
        return Err("OBJ exceeds the material discovery read limit".into());
    }
    let mut input = BufReader::new(file.take(limit as u64 + 1));
    let mut paths = Vec::new();
    let mut line = String::new();
    let mut consumed = 0;
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take(MAX_LINE + 1)
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        if size == 0 {
            return Ok(paths);
        }
        consumed += size;
        if consumed > limit || size as u64 > MAX_LINE {
            return Err("OBJ exceeds the material discovery read limit".into());
        }
        let Some(relative) = obj_library(&line)? else {
            continue;
        };
        if paths.len() >= MAX_RESOURCES {
            return Err("OBJ exceeds the 4096-material-reference limit".into());
        }
        paths.push(relative.into());
    }
}
