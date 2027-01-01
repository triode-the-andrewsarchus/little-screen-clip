//! Saved DWF and DWFx views. DWF uses backslash-separated package names,
//! whereas DWFx uses OPC part URIs. Neither is a path on the host.
use super::{
    Archive, IMAGE_BYTES, Kind, Preview, Sheets, cancelled, is_preview, largest_preview, picture,
    zip_content,
};
use crate::presentation::model3d::printing::xml;
use roxmltree::{Node, NodeId};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

const MAX_MANIFEST: usize = 4 << 20;
const MAX_PROPERTIES: usize = 256 << 10;
const MAX_VIEWS: usize = 32;

struct Thumbnail {
    row: Option<usize>,
    path: String,
}

pub(in super::super) fn open<'a>(
    view: &mut Preview,
    bytes: &'a [u8],
    at: usize,
) -> Result<Archive<'a>, String> {
    if at == 0 {
        return zip_content::archive(bytes);
    }
    if let Some(version) = bytes[..at]
        .strip_prefix(b"(DWF V")
        .and_then(|v| v.strip_suffix(b")"))
        .and_then(|v| std::str::from_utf8(v).ok())
    {
        view.details.push(("DWF version".into(), version.into()));
    }
    // Autodesk writers count the DWF header in ZIP offsets. Some
    // exporters prepend it to an already complete ZIP instead.
    zip_content::prefixed_archive(bytes, at).or_else(|_| zip_content::archive(&bytes[at..]))
}

#[derive(Default)]
struct Parts {
    manifest: Option<String>,
    properties: Option<String>,
    pages: usize,
    candidates: Vec<String>,
    opc: bool,
}

fn parts(zip: &Archive<'_>) -> Parts {
    let mut parts = Parts::default();
    for name in zip.file_names().flatten().filter(|s| s.len() <= 1024) {
        let path = name.to_ascii_lowercase();
        if path == "manifest.xml" || (path.starts_with("dwf/") && path.ends_with("/manifest.xml")) {
            parts.manifest.get_or_insert_with(|| name.into_owned());
        } else if path.ends_with(".dwfproperties.xml") {
            parts.properties.get_or_insert_with(|| name.into_owned());
        } else if path.ends_with(".fpage") {
            parts.pages += 1;
        } else if path == "[content_types].xml" {
            parts.opc = true;
        } else if is_preview(Kind::Dwf, &path) && parts.candidates.len() < 64 {
            parts.candidates.push(name.into_owned());
        }
    }
    parts
}

pub(in super::super) fn inspect(
    view: &mut Preview,
    zip: &mut Archive<'_>,
    cancel: &AtomicBool,
    sheets: Option<&mut Sheets>,
    images: bool,
) -> Result<(), String> {
    let Parts {
        manifest,
        properties,
        pages,
        mut candidates,
        opc,
    } = parts(zip);
    document_properties(view, zip, properties, pages);
    cancelled(cancel)?;
    let mut pictures = images
        .then(|| package_thumbnail(zip))
        .flatten()
        .map(|path| Thumbnail { row: None, path })
        .into_iter()
        .collect::<Vec<_>>();
    if let Some(path) = manifest {
        let bytes = zip_content::entry(zip, &path, MAX_MANIFEST)?;
        let doc = xml(&bytes)?;
        let root = doc.root_element();
        if !root.has_tag_name("Manifest") {
            return Err("Invalid DWF manifest".into());
        }
        if !images {
            describe(view, root);
            return Ok(());
        }
        if resources(view, root, &mut pictures, zip, &path) {
            // The manifest is authoritative. Other ePlot images can be
            // reference photographs, watermarks, or material textures.
            candidates.clear();
        }
    } else if !opc {
        return Err("Missing DWF package manifest".into());
    }
    cancelled(cancel)?;
    if !images {
        return Ok(());
    }
    decode_views(view, zip, cancel, pictures, sheets)?;
    if view.image.is_none() {
        view.image = largest_preview(zip, candidates);
    }
    Ok(())
}

// Charge the expanded ZIP members, source pixels and retained RGBA buffers
// independently. A tiny compressed PNG can still be a very large drawing.
struct Budget {
    encoded: usize,
    pixels: usize,
    retained: usize,
}

impl Budget {
    fn decode(
        &mut self,
        zip: &mut Archive<'_>,
        path: &str,
        copies: usize,
    ) -> Option<crate::ImageThumbnail> {
        let size = usize::try_from(zip.by_name(path).ok()?.size()).ok()?;
        if size > IMAGE_BYTES {
            return None;
        }
        self.encoded = self.encoded.checked_sub(size)?;
        let bytes = zip_content::entry(zip, path, size).ok()?;
        let dimensions = imagesize::blob_size(&bytes).ok()?;
        self.pixels = self
            .pixels
            .checked_sub(dimensions.width.checked_mul(dimensions.height)?)?;
        let image = picture(&bytes)?;
        self.retained = self
            .retained
            .checked_sub(image.premultiplied_rgba.capacity().checked_mul(copies)?)?;
        Some(image)
    }
}

fn decode_views(
    view: &mut Preview,
    zip: &mut Archive<'_>,
    cancel: &AtomicBool,
    pictures: Vec<Thumbnail>,
    mut sheets: Option<&mut Sheets>,
) -> Result<(), String> {
    let mut budget = Budget {
        encoded: 24 << 20,
        pixels: 16 << 20,
        retained: 24 << 20,
    };
    let limit = if sheets.is_some() { MAX_VIEWS } else { 3 };
    let mut limited = pictures.len() > limit;
    for thumbnail in pictures.into_iter().take(limit) {
        cancelled(cancel)?;
        // The inspection and strip each retain a copy of the first preview.
        let first = sheets
            .as_ref()
            .is_some_and(|output| output.images.is_empty());
        let Some(image) = budget.decode(zip, &thumbnail.path, 1 + usize::from(first)) else {
            limited = true;
            continue;
        };
        let Some(output) = sheets.as_deref_mut() else {
            view.image = Some(image);
            break;
        };
        output.images.push((thumbnail.row, image));
    }
    if let Some(output) = sheets {
        output.limited = limited;
        view.image = output.images.first().map(|(_, image)| image.clone());
    }
    Ok(())
}

// Older DWF files qualify href, role and mime with the manifest namespace.
fn attr<'a>(node: Node<'a, '_>, field: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name().eq_ignore_ascii_case(field))
        .map(|a| a.value().trim())
        .filter(|s| !s.is_empty() && s.len() <= 1024)
}

fn package_thumbnail(zip: &mut Archive<'_>) -> Option<String> {
    let bytes = zip_content::entry(zip, "_rels/.rels", MAX_PROPERTIES).ok()?;
    xml(&bytes)
        .ok()?
        .root_element()
        .children()
        .find(|n| {
            n.has_tag_name("Relationship")
                && attr(*n, "Type").is_some_and(|ty| ty.ends_with("/thumbnail"))
                && attr(*n, "TargetMode").is_none_or(|m| m.eq_ignore_ascii_case("Internal"))
        })
        .and_then(|n| attr(n, "Target"))
        .map(|s| s.trim_start_matches('/').to_owned())
}

fn document_properties(
    view: &mut Preview,
    zip: &mut Archive<'_>,
    properties: Option<String>,
    pages: usize,
) {
    if pages != 0 {
        view.details.push(("Fixed pages".into(), pages.to_string()));
    }
    if let Some(path) = properties
        && let Ok(bytes) = zip_content::entry(zip, &path, MAX_PROPERTIES)
        && let Ok(doc) = xml(&bytes)
    {
        product(view, doc.root_element());
    }
}

fn product(view: &mut Preview, root: Node<'_, '_>) {
    for node in root.children().filter(|n| n.has_tag_name("Property")) {
        let key = match attr(node, "name") {
            Some("SourceProductName") => "Created with",
            Some("SourceProductVersion") => "Product version",
            Some("DWFFormatVersion") => "DWF version",
            _ => continue,
        };
        if let Some(value) = attr(node, "value")
            && !view.details.iter().any(|(name, _)| name == key)
        {
            view.details.push((key.into(), value.into()));
        }
    }
}

fn describe(view: &mut Preview, root: Node<'_, '_>) -> HashMap<NodeId, usize> {
    if let Some(version) = attr(root, "version") {
        view.details
            .push(("Manifest version".into(), version.into()));
    }
    if let Some(properties) = root.children().find(|n| n.has_tag_name("Properties")) {
        product(view, properties);
    }
    let mut sheets = 0;
    let mut models = 0;
    let mut others = 0;
    let mut names = Vec::new();
    for node in root.descendants().filter(|n| n.has_tag_name("Section")) {
        let ty = attr(node, "type").unwrap_or_default();
        let (label, count) = match ty.rsplit('.').next() {
            Some("ePlotGlobal" | "eModelGlobal") => continue,
            Some("ePlot") => ("Sheet", &mut sheets),
            Some("eModel") => ("Model", &mut models),
            _ => ("Section", &mut others),
        };
        *count += 1;
        if names.len() < 64 {
            let name = attr(node, "title")
                .or_else(|| attr(node, "name"))
                .unwrap_or("Untitled");
            names.push((node.id(), (format!("{label} {count}"), name.to_owned())));
        }
    }
    for (key, n) in [
        ("Sheets", sheets),
        ("Models", models),
        ("Other sections", others),
    ] {
        if n != 0 {
            view.details.push((key.into(), n.to_string()));
        }
    }
    let mut rows = HashMap::new();
    for (id, detail) in names {
        rows.insert(id, view.details.len());
        view.details.push(detail);
    }
    rows
}

fn member(zip: &Archive<'_>, manifest: &str, href: &str) -> Option<String> {
    let path = href.trim_start_matches('/');
    let exists = |p: &str| zip.index_for_name_raw(p.as_bytes()).is_some();
    if exists(path) {
        return Some(path.to_owned());
    }
    // Some repackagers normalize just the ZIP separators. OPC references
    // may also be relative to the directory of the DWF document part.
    let normalized = path.replace('\\', "/");
    if exists(&normalized) {
        return Some(normalized);
    }
    if !href.starts_with('/')
        && let Some((base, _)) = manifest.rsplit_once('/')
    {
        let relative = format!("{base}/{normalized}");
        return exists(&relative).then_some(relative);
    }
    None
}

fn resources(
    view: &mut Preview,
    root: Node<'_, '_>,
    pictures: &mut Vec<Thumbnail>,
    zip: &Archive<'_>,
    manifest: &str,
) -> bool {
    let rows = describe(view, root);
    let mut total = 0;
    let mut graphics = 0;
    let mut thumbnails = 0;
    for node in root.descendants().filter(|n| n.has_tag_name("Resource")) {
        total += 1;
        match attr(node, "role") {
            Some("thumbnail" | "preview") => {
                thumbnails += 1;
                if thumbnails <= 64
                    && let Some(path) = attr(node, "href").and_then(|h| member(zip, manifest, h))
                {
                    let row = node.ancestors().find_map(|n| rows.get(&n.id()).copied());
                    // The package cover often references the first sheet.
                    if let Some(previous) = pictures.iter_mut().find(|p| p.path == path) {
                        previous.row = previous.row.or(row);
                    } else if !pictures.iter().any(|p| p.row == row) {
                        pictures.push(Thumbnail { row, path });
                    }
                }
            }
            Some("2d streaming graphics" | "3d streaming graphics") => graphics += 1,
            _ => {}
        }
    }
    if total > 0 {
        view.details.extend([
            ("Resources".into(), total.to_string()),
            ("Graphics streams".into(), graphics.to_string()),
            ("Declared previews".into(), thumbnails.to_string()),
        ]);
    }
    total > 0
}
