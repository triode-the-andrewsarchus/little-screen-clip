//! Bounded selection of a dotLottie animation. No linked resources are loaded.
use super::Deserialize;
use crate::zip_content;
use std::fs::File;

const JSON_LIMIT: usize = 8 << 20;

#[derive(Deserialize)]
struct Manifest {
    animations: Vec<Animation>,
}

#[derive(Deserialize)]
struct Animation {
    id: String,
}

/// Return the manifest order and JSON bytes of the requested animation.
///
/// # Errors
/// Returns an error for malformed packages, missing sections or oversized input.
pub fn section(file: File, section: usize) -> Result<(Vec<String>, Vec<u8>), String> {
    let mut archive = zip_content::archive_file(file, 128 << 20)?;
    let manifest = zip_content::entry(&mut archive, "manifest.json", JSON_LIMIT)?;
    let manifest: Manifest = serde_json::from_slice(&manifest).map_err(|e| e.to_string())?;
    let sections: Vec<_> = manifest
        .animations
        .into_iter()
        .take(256)
        .map(|a| a.id)
        .collect();
    if sections.iter().any(|id| {
        id.is_empty()
            || id.len() > 480
            || id.chars().count() > 120
            || id.contains(['/', '\\'])
            || id.chars().any(char::is_control)
    }) {
        return Err("Invalid animation identifier".into());
    }
    let name = sections.get(section).ok_or("Invalid animation selection")?;
    let key = ["a", "animations"]
        .map(|dir| format!("{dir}/{name}.json"))
        .into_iter()
        .find(|key| archive.index_for_name(key).is_some())
        .ok_or("Missing animation")?;
    let raw = zip_content::entry(&mut archive, &key, JSON_LIMIT)?;
    Ok((sections, raw))
}

/// Read the first animation's canvas without building a composition or starting a renderer.
///
/// # Errors
/// Returns an error if a bounded first section or valid size is unavailable.
pub fn dimensions(file: &File) -> Result<(u32, u32), String> {
    #[derive(Deserialize)]
    struct Size {
        w: u32,
        h: u32,
    }
    let (_, raw) = section(file.try_clone().map_err(|e| e.to_string())?, 0)?;
    let Size { w, h } = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if w == 0 || h == 0 {
        return Err("Empty animation size".into());
    }
    Ok((w, h))
}
