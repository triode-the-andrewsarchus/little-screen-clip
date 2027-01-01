//! Read the saved project view, never a material, user attachment or arbitrary
//! image in the package. A distributed Fusion archive identifies its root by name.
pub(super) mod dwf;

use super::{
    IMAGE_BYTES, Kind, MAX_BYTES, PNG, Preview, Sheets, ZIP, cancelled, locate, picture, wide,
};
use crate::zip_content;
use std::{io::Cursor, sync::atomic::AtomicBool};
type Archive<'a> = zip::ZipArchive<Cursor<&'a [u8]>>;

pub(super) fn inspect(
    view: &mut Preview,
    kind: Kind,
    bytes: &[u8],
    cancel: &AtomicBool,
    sheets: Option<&mut Sheets>,
) -> Result<(), String> {
    if matches!(kind, Kind::Sketchup) {
        let n = usize::from(*bytes.get(35).ok_or("Missing SketchUp version")?);
        let version = wide(&bytes[36..], n)
            .filter(|v| v.starts_with('{') && v.ends_with('}'))
            .ok_or("Invalid SketchUp version")?;
        view.details.push(("Model version".into(), version));
        if locate(bytes, ZIP, 160).is_none() {
            if let Some(offset) = locate(bytes, PNG, 2048) {
                view.image = picture(&bytes[offset..]);
            }
            return Ok(());
        }
    }
    let at = locate(bytes, ZIP, 160).ok_or("Missing CAD package")?;
    let mut zip = if matches!(kind, Kind::Dwf) {
        dwf::open(view, bytes, at)?
    } else {
        zip_content::archive(&bytes[at..])?
    };
    cancelled(cancel)?;
    view.details
        .push(("Package entries".into(), zip.len().to_string()));
    match kind {
        Kind::FusionSet => distributed(view, &mut zip, cancel),
        Kind::Sketchup => {
            for path in ["meta/preview_thumbnail.png", "meta/model_thumbnail.png"] {
                if let Some(image) = preview(&mut zip, path) {
                    view.image = Some(image);
                    break;
                }
            }
            Ok(())
        }
        Kind::Dwf => dwf::inspect(view, &mut zip, cancel, sheets, true),
        Kind::ThreeDXml | Kind::Fusion => design(view, kind, &mut zip),
        _ => Err("Unsupported CAD package".into()),
    }
}

fn distributed(
    view: &mut Preview,
    zip: &mut Archive<'_>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let manifest = zip_content::entry(zip, "Manifest.json", 1 << 20)?;
    let root: serde_json::Value = serde_json::from_slice(&manifest).map_err(|e| e.to_string())?;
    let path = root["root"]
        .as_str()
        .filter(|s| s.len() <= 512 && s.to_ascii_lowercase().ends_with(".f3d"))
        .ok_or("Missing Fusion root design")?;
    let count = zip
        .file_names()
        .flatten()
        .filter(|p| p.to_ascii_lowercase().ends_with(".f3d"))
        .count();
    view.details
        .push(("Fusion designs".into(), count.to_string()));
    view.details.push(("Root design".into(), path.into()));
    let bytes = zip_content::entry(zip, path, MAX_BYTES)?;
    cancelled(cancel)?;
    design(view, Kind::Fusion, &mut zip_content::archive(&bytes)?)
}

fn design(view: &mut Preview, kind: Kind, zip: &mut Archive<'_>) -> Result<(), String> {
    let mut candidates = Vec::new();
    let mut parts = 0;
    let mut manifest = false;
    for name in zip.file_names().flatten() {
        if name.len() > 1024 {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        manifest |= match kind {
            Kind::Fusion => lower == "manifest.dat",
            Kind::ThreeDXml => lower == "manifest.xml",
            _ => false,
        };
        if lower.ends_with(".3drep") || lower.ends_with(".smb") {
            parts += 1;
        }
        if is_preview(kind, &lower) && candidates.len() < 64 {
            candidates.push(name.into_owned());
        }
    }
    if !manifest {
        return Err("Missing CAD package manifest".into());
    }
    if parts > 0 {
        view.details
            .push(("Representation files".into(), parts.to_string()));
    }
    view.image = largest_preview(zip, candidates);
    Ok(())
}

fn largest_preview(
    zip: &mut Archive<'_>,
    mut candidates: Vec<String>,
) -> Option<crate::ImageThumbnail> {
    // Prefer larger saved pictures, keeping all access inside the document.
    candidates.sort_by_cached_key(|name| {
        std::cmp::Reverse(
            zip.by_name(name)
                .ok()
                .map(|f| f.size())
                .filter(|&n| n <= IMAGE_BYTES as u64),
        )
    });
    candidates
        .iter()
        .take(3)
        .find_map(|path| preview(zip, path))
}

fn is_preview(kind: Kind, name: &str) -> bool {
    if ![".png", ".jpeg", ".jpg", ".bmp"]
        .iter()
        .any(|s| name.ends_with(s))
    {
        return false;
    }
    match kind {
        Kind::Fusion => name.starts_with("fusionassetname[active]/previews/"),
        Kind::ThreeDXml => name.contains("thumbnail") || name.contains("preview"),
        Kind::Dwf => {
            name.contains("thumbnail") || name.contains("preview") || name.contains("eplot")
        }
        _ => false,
    }
}

fn preview(zip: &mut Archive<'_>, path: &str) -> Option<crate::ImageThumbnail> {
    picture(&zip_content::entry(zip, path, IMAGE_BYTES).ok()?)
}
