//! Known OLE property streams only. In particular, an arbitrary bitmap in an
//! attachment or a linked template is not evidence of a saved document view.
mod inventor;
use super::{IMAGE_BYTES, Kind, PNG, Preview, cancelled, locate, picture, u32_at, wide};
use crate::compound::{Ole, SUMMARY, stream, text};
use std::{io::Cursor, sync::atomic::AtomicBool};

const INVENTOR: &str = "\u{5}Zrxrt4arFafyu34gYa3l3ohgHg";
const TRACKING: &str = "\u{5}PypkizqiUjudbposAayal4qdGf";
const EDGE: &str = "\u{5}C3teagxwOttdbfkuIaamtae3Ie";

pub(super) fn inspect(
    view: &mut Preview,
    kind: Kind,
    bytes: &[u8],
    cancel: &AtomicBool,
    images: bool,
) -> Result<(), String> {
    let mut doc = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    cancelled(cancel)?;
    match kind {
        Kind::Revit => revit(view, &mut doc, images)?,
        Kind::Inventor if doc.is_storage("RSeStorage") || doc.is_stream(INVENTOR) => {
            inventor::inspect(&mut doc, view, cancel);
            properties(view, &mut doc, INVENTOR, images);
            properties(view, &mut doc, TRACKING, images);
        }
        Kind::Edge if doc.is_stream(EDGE) || doc.is_stream("PSMroots") => {
            properties(view, &mut doc, EDGE, images);
            properties(view, &mut doc, SUMMARY, images);
        }
        Kind::Drawing
            if doc.is_stream("Preview")
                || doc.is_stream("PreviewPNG")
                || doc.is_storage("Contents") =>
        {
            if images {
                view.image = stream(&mut doc, "PreviewPNG", IMAGE_BYTES)
                    .and_then(|b| picture(&b))
                    .or_else(|| {
                        stream(&mut doc, "Preview", IMAGE_BYTES).and_then(|b| picture(b.get(4..)?))
                    });
            }
            properties(view, &mut doc, SUMMARY, images);
        }
        _ => return Err("Missing CAD document streams".into()),
    }
    Ok(())
}

pub(super) fn summary(view: &mut Preview, bytes: &[u8]) -> Result<(), String> {
    let mut doc = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    properties(view, &mut doc, SUMMARY, false);
    Ok(())
}

fn revit(view: &mut Preview, doc: &mut Ole<'_>, images: bool) -> Result<(), String> {
    let info = stream(doc, "BasicFileInfo", 128 << 10).ok_or("Missing Revit file information")?;
    // New versions store a version year and build separately. Do not
    // expose the subsequent path and workstation fields.
    if let Some(n @ 1..=192) = u32_at(&info, 14)
        && let Some(value) = wide(&info[18..], n)
    {
        view.details.push(("Revit version".into(), value));
    }
    if !images {
        return Ok(());
    }
    let name = doc
        .read_root_storage()
        .take(1024)
        .find(|e| e.is_stream() && e.name().starts_with("RevitPreview"))
        .map(|e| e.name().to_owned());
    if let Some(name) = name
        && let Some(data) = stream(doc, &name, IMAGE_BYTES)
        && let Some(start) = locate(&data, PNG, 4096)
    {
        view.image = picture(&data[start..]);
    }
    if let Some(data) = stream(doc, "PartAtom", 1 << 20)
        && let Ok(xml) = super::super::printing::xml(&data)
    {
        for tag in ["title", "category", "family"] {
            if let Some(value) = xml
                .descendants()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                view.details
                    .push((format!("Family {tag}"), value.chars().take(180).collect()));
            }
        }
    }
    Ok(())
}

fn properties(view: &mut Preview, doc: &mut Ole<'_>, name: &str, images: bool) {
    let Some(data) = stream(doc, name, IMAGE_BYTES) else {
        return;
    };
    for (id, field) in crate::compound::properties(&data) {
        if let Some(label) = label(name, id)
            && let Some(value) = text(field)
        {
            view.details.push((label.into(), value));
        }
        if images && view.image.is_none() && id == if name == EDGE { 10 } else { 17 } {
            view.image = crate::compound::clipboard_image(field, picture);
        }
    }
}

fn label(stream: &str, id: usize) -> Option<&'static str> {
    let fields: &[(usize, &str)] = match stream {
        EDGE => &[],
        TRACKING => &[
            (5, "Part number"),
            (29, "Description"),
            (30, "Vendor"),
            (32, "Document type"),
            (67, "Inventor release"),
        ],
        _ => &[
            (2, "Title"),
            (3, "Subject"),
            (4, "Author"),
            (5, "Keywords"),
            (9, "Revision"),
            (18, "Application"),
        ],
    };
    fields
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, label)| *label)
}
