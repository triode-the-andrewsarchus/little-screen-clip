//! Optional, explicitly registered diagram artwork. A reference is only an
//! opaque catalog key. The only filenames used for pictures are verified
//! hex digests from the user's private index, never authored paths or URLs.
use super::images::{self, Budget, DecodedImage};
use little_clip_core::{config, kernel_interface::DocumentResources};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

const MAX_FILES: usize = 16;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_INDEX: usize = 64 * 1024;
pub(super) type Pictures = HashMap<String, DecodedImage>;

pub(super) fn load<'a>(names: impl Iterator<Item = &'a str>) -> Pictures {
    let requested = names
        .filter(|name| name.len() <= 2048)
        .collect::<HashSet<_>>();
    if requested.is_empty() {
        return Pictures::new();
    }
    config::user_cache_dir()
        .and_then(|base| {
            from_directory(&base.join("little-screen-clip/diagram-images"), &requested)
        })
        .unwrap_or_default()
}

fn from_directory(dir: &Path, requested: &HashSet<&str>) -> Option<Pictures> {
    let files = DocumentResources::in_directory(dir).ok()?;
    let index = files
        .read_reference_bounded("pins.sha256", MAX_INDEX)
        .ok()?;
    let mut pictures = Pictures::new();
    let mut bytes = MAX_BYTES;
    let mut seen = HashSet::new();
    let pixels = Budget::default();
    let matches = std::str::from_utf8(&index)
        .ok()?
        .lines()
        .filter_map(|line| line.split_once("  "))
        .filter(|(_, key)| requested.contains(key));
    for (hash, key) in matches {
        if !seen.insert(key) {
            pictures.remove(key);
            continue;
        }
        if seen.len() <= MAX_FILES
            && let Some(image) = read(&files, hash, &mut bytes, &pixels)
        {
            pictures.insert(key.to_owned(), image);
        }
    }
    Some(pictures)
}

fn read(
    files: &DocumentResources,
    hash: &str,
    bytes: &mut usize,
    pixels: &Budget,
) -> Option<DecodedImage> {
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let raw = files.read_reference_bounded(hash, *bytes).ok()?;
    *bytes -= raw.len();
    if format!("{:x}", Sha256::digest(&raw)) != hash {
        return None;
    }
    let mime = image::guess_format(&raw).ok()?.to_mime_type();
    images::decode(mime, &raw, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn picture_keys_never_become_paths_and_changed_or_unregistered_bytes_are_ignored() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let png = tiny_skia::Pixmap::new(9, 3).unwrap().encode_png().unwrap();
        let hash = format!("{:x}", Sha256::digest(&png));
        let index = dir.join("pins.sha256");
        let data = dir.join(&hash);
        fs::write(&data, &png).unwrap();
        fs::write(dir.join("local.png"), &png).unwrap();
        let refs = HashSet::from(["local.png", "https://example.invalid/diagram.png"]);
        let load = || from_directory(dir, &refs).unwrap();
        fs::write(
            &index,
            format!("{hash}  https://example.invalid/diagram.png\nlocal.png  local.png\n"),
        )
        .unwrap();
        let images = load();
        assert_eq!(images.len(), 1);
        assert_eq!(
            images["https://example.invalid/diagram.png"]
                .pixels
                .dimensions(),
            (9, 3)
        );
        fs::write(
            &data,
            tiny_skia::Pixmap::new(4, 4).unwrap().encode_png().unwrap(),
        )
        .unwrap();
        assert!(load().is_empty());
        fs::write(&index, format!("{hash}  local.png\n{hash}  local.png\n")).unwrap();
        fs::write(&data, png).unwrap();
        assert!(load().is_empty());
    }
}
