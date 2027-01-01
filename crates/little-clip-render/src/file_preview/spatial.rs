//! Copied COLMAP components and standalone Wavefront material libraries.
use super::{Preview, Summary};
use little_clip_core::{
    file_source::{FileSource, ReadCheck},
    kernel_interface::DocumentResources,
    model3d::{Model3d, colmap_input, is_colmap, materials},
};
use std::{
    fs::File,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn candidate(path: &Path) -> bool {
    is_colmap(path) || materials::is_material_file(path)
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let summary = if materials::is_material_file(path) {
        material_library(path, &file)?
    } else if colmap_input(path, &file) {
        reconstruction(path, &source, &mut file, cancel)?
    } else {
        return None;
    };
    source.check_file(&file).ok()?;
    (!cancel.load(Ordering::Relaxed)).then_some(Preview::Summary(summary))
}

fn material_library(path: &Path, file: &File) -> Option<Summary> {
    // Texture references are inert for a copied material library.
    let materials = materials::read(file, None).ok()?;
    if materials.is_empty() {
        return None;
    }
    let mut summary = Summary::new(
        path.file_name()?.to_string_lossy(),
        format!("Wavefront · {} materials", materials.len()),
    );
    for material in materials.iter().take(6) {
        let [r, g, b] = material.diffuse.map(|value| (value * 255.0).round() as u8);
        summary.row(
            &material.name,
            format!(
                "#{r:02X}{g:02X}{b:02X} · {:.0}% opacity",
                100.0 * material.opacity
            ),
        );
    }
    Some(summary)
}

fn reconstruction(
    path: &Path,
    source: &FileSource,
    file: &mut File,
    cancel: &AtomicBool,
) -> Option<Summary> {
    let parent = source.path().parent()?;
    let root = DocumentResources::in_directory(parent).ok()?;
    let mut summary = Summary::new("COLMAP", path.file_name()?.to_string_lossy());
    let model = Model3d::load_spatial_input(path, file, true, cancel, |name| {
        // The COLMAP reader requests only the fixed names for the other two
        // same-format components. Image paths in the export stay inert.
        let sibling = root.open_reference(name).ok();
        let identity = sibling
            .as_ref()
            .and_then(|file| FileSource::capture_file(file).ok());
        summary.companions.push((parent.join(name), identity));
        sibling
    })
    .ok()?;
    for (label, value) in model.details.properties.into_iter().take(6) {
        summary.row(label, value);
    }
    Some(summary)
}

#[cfg(test)]
mod tests;
