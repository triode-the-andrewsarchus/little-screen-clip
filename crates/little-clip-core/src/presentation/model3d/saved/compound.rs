//! Known OLE property streams only. In particular, an arbitrary bitmap in an
//! attachment or a linked template is not evidence of a saved document view.
use super::{IMAGE_BYTES, Kind, PNG, Preview, cancelled, locate, picture, u32_at, wide};
use std::{
    io::{Cursor, Read},
    sync::atomic::AtomicBool,
};

type Ole<'a> = cfb::CompoundFile<Cursor<&'a [u8]>>;
const SUMMARY: &str = "\u{5}SummaryInformation";
const INVENTOR: &str = "\u{5}Zrxrt4arFafyu34gYa3l3ohgHg";
const TRACKING: &str = "\u{5}PypkizqiUjudbposAayal4qdGf";
const EDGE: &str = "\u{5}C3teagxwOttdbfkuIaamtae3Ie";

pub(super) fn inspect(
    view: &mut Preview,
    kind: Kind,
    bytes: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut doc = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    cancelled(cancel)?;
    match kind {
        Kind::Revit => revit(view, &mut doc)?,
        Kind::Inventor if doc.is_storage("RSeStorage") || doc.is_stream(INVENTOR) => {
            properties(view, &mut doc, INVENTOR);
            properties(view, &mut doc, TRACKING);
        }
        Kind::Edge if doc.is_stream(EDGE) || doc.is_stream("PSMroots") => {
            properties(view, &mut doc, EDGE);
            properties(view, &mut doc, SUMMARY);
        }
        Kind::Drawing
            if doc.is_stream("Preview")
                || doc.is_stream("PreviewPNG")
                || doc.is_storage("Contents") =>
        {
            view.image = stream(&mut doc, "PreviewPNG", IMAGE_BYTES)
                .and_then(|b| picture(&b))
                .or_else(|| {
                    stream(&mut doc, "Preview", IMAGE_BYTES).and_then(|b| picture(b.get(4..)?))
                });
            properties(view, &mut doc, SUMMARY);
        }
        _ => return Err("Missing CAD document streams".into()),
    }
    Ok(())
}

fn stream(doc: &mut Ole<'_>, name: &str, limit: usize) -> Option<Vec<u8>> {
    let n = doc.entry(name).ok()?.len();
    if n == 0 || n > limit as u64 {
        return None;
    }
    let mut data = vec![0; n as usize];
    doc.open_stream(name).ok()?.read_exact(&mut data).ok()?;
    Some(data)
}

fn revit(view: &mut Preview, doc: &mut Ole<'_>) -> Result<(), String> {
    let info = stream(doc, "BasicFileInfo", 128 << 10).ok_or("Missing Revit file information")?;
    // New versions store a version year and build separately. Do not
    // expose the subsequent path and workstation fields.
    if let Some(n @ 1..=192) = u32_at(&info, 14)
        && let Some(value) = wide(&info[18..], n)
    {
        view.details.push(("Revit version".into(), value));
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

fn properties(view: &mut Preview, doc: &mut Ole<'_>, name: &str) {
    let Some(data) = stream(doc, name, IMAGE_BYTES) else {
        return;
    };
    if !data.starts_with(&[0xfe, 0xff]) {
        return;
    }
    let Some(section) = u32_at(&data, 44).and_then(|start| data.get(start..)) else {
        return;
    };
    let Some(section) = u32_at(section, 0).and_then(|n| section.get(..n)) else {
        return;
    };
    let Some(n @ 1..=512) = u32_at(section, 4) else {
        return;
    };
    let Some(table) = section.get(8..8 + n * 8) else {
        return;
    };
    let mut seen = [false; 256];
    for entry in table.as_chunks::<8>().0 {
        let Some(id) = u32_at(entry, 0) else { continue };
        if id >= seen.len() || std::mem::replace(&mut seen[id], true) {
            continue;
        }
        let Some(field) = u32_at(entry, 4).and_then(|start| section.get(start..)) else {
            continue;
        };
        if let Some(label) = label(name, id)
            && let Some(value) = text(field)
        {
            view.details.push((label.into(), value));
        }
        if view.image.is_none() && id == if name == EDGE { 10 } else { 17 } {
            view.image = clipboard_image(field);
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

fn text(field: &[u8]) -> Option<String> {
    let n = u32_at(field, 4)?;
    let data = &field[8..];
    match u32_at(field, 0)? {
        31 if n <= data.len() / 2 => wide(data, n),
        30 => {
            let raw = data.get(..n)?.split(|&b| b == 0).next()?;
            let text = String::from_utf8_lossy(raw)
                .trim()
                .chars()
                .take(256)
                .collect::<String>();
            (!text.is_empty()).then_some(text)
        }
        _ => None,
    }
}

fn clipboard_image(field: &[u8]) -> Option<crate::ImageThumbnail> {
    if u32_at(field, 0)? != 71 {
        return None;
    }
    let bytes = field.get(8..)?.get(..u32_at(field, 4)?)?;
    if let Some(start) = locate(bytes, PNG, 96) {
        return picture(&bytes[start..]);
    }
    // VT_CF may have a platform marker and a clipboard format before the DIB.
    [8, 4, 0]
        .into_iter()
        .find_map(|at| picture(bytes.get(at..)?))
}
