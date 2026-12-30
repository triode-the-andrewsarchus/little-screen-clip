//! Inspect only annotation metadata. Never load attachments, decode model bytes,
//! resolve external files or invoke activation scripts.
use super::{PdfOutlineEntry, load_pdf_document, outline};
use lopdf::{Dictionary, Document, Object};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_MODELS: usize = 256;
const MAX_PAGES: usize = 16_384;
const MAX_ENTRIES: usize = 65_536;

/// Data for the PDF contents sidebar, collected in a single bounded parse.
#[derive(Debug)]
pub struct PdfNavigationIndex {
    /// The outline can be malformed independently of the page annotations.
    pub bookmarks: Result<Vec<PdfOutlineEntry>, String>,
    /// One-based page links for embedded U3D and PRC model annotations.
    pub models: Vec<PdfOutlineEntry>,
    /// More pages or annotations may exist beyond the inspection budget.
    pub models_limited: bool,
}

/// Read bookmarks and inert 3D annotation links on the PDF indexing worker.
///
/// # Errors
/// Returns an error for an unreadable, oversized or cancelled document.
pub fn read_pdf_navigation(path: &Path, cancel: &AtomicBool) -> Result<PdfNavigationIndex, String> {
    check(cancel)?;
    let document = load_pdf_document(path)?;
    let (models, models_limited) = scan(&document, cancel)?;
    let bookmarks = outline::read(&document);
    check(cancel)?;
    Ok(PdfNavigationIndex {
        bookmarks,
        models,
        models_limited,
    })
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("PDF indexing cancelled".into())
    } else {
        Ok(())
    }
}

fn array<'a>(obj: &'a Dictionary, key: &[u8], doc: &'a Document) -> &'a [Object] {
    obj.get_deref(key, doc)
        .and_then(Object::as_array)
        .map_or(&[], Vec::as_slice)
}

fn dict<'a>(obj: &'a Dictionary, key: &[u8], doc: &'a Document) -> Option<&'a Dictionary> {
    obj.get_deref(key, doc).ok()?.as_dict().ok()
}

fn subtype<'a>(obj: &'a Dictionary, doc: &'a Document) -> Option<&'a [u8]> {
    obj.get_deref(b"Subtype", doc).ok()?.as_name().ok()
}

fn title(obj: &Dictionary, doc: &Document, keys: &[&[u8]]) -> Option<String> {
    keys.iter().find_map(|key| {
        let value = obj.get_deref(key, doc).ok()?;
        if value.as_str().ok()?.len() > 4096 {
            return None;
        }
        let text: String = lopdf::decode_text_string(value)
            .ok()?
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect();
        (!text.trim().is_empty()).then_some(text)
    })
}

fn link(page: usize, format: &str, name: Option<String>) -> PdfOutlineEntry {
    let name = name.unwrap_or_else(|| "Embedded model".into());
    PdfOutlineEntry {
        page,
        depth: 0,
        title: format!("3D · {format} · {name}"),
    }
}

fn native(page: usize, annot: &Dictionary, doc: &Document) -> Option<PdfOutlineEntry> {
    let data = annot.get_deref(b"3DD", doc).ok()?;
    let stream = match data {
        Object::Stream(stream) => stream,
        Object::Dictionary(reference)
            if reference.get_deref(b"Type", doc).ok()?.as_name().ok()? == b"3DRef" =>
        {
            reference.get_deref(b"3DD", doc).ok()?.as_stream().ok()?
        }
        _ => return None,
    };
    if stream.dict.has(b"F") {
        return None;
    }
    let format = match subtype(&stream.dict, doc)? {
        b"U3D" => "U3D",
        b"PRC" => "PRC",
        _ => return None,
    };
    // Some exporters (notably movie15) use the author field for a filename
    // and put only a generic media description in Contents.
    let filename = title(annot, doc, &[b"T"]).filter(|text| {
        text.rsplit_once('.')
            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(format))
    });
    let name = filename.or_else(|| title(annot, doc, &[b"Contents", b"NM"]));
    Some(link(page, format, name))
}

fn asset(page: usize, instance: &Dictionary, doc: &Document) -> Option<PdfOutlineEntry> {
    let spec = dict(instance, b"Asset", doc)?;
    let files = dict(spec, b"EF", doc)?;
    let stream = files
        .get_deref(b"UF", doc)
        .or_else(|_| files.get_deref(b"F", doc))
        .ok()?
        .as_stream()
        .ok()?;
    if stream.dict.has(b"F") {
        return None;
    }
    let name = title(spec, doc, &[b"UF", b"F"]);
    // LaTeX media9 stores a typed RichMedia instance with an untyped file
    // stream. Only infer its encoding from the embedded file specification.
    let format = match subtype(&stream.dict, doc) {
        Some(b"U3D" | b"model/u3d") => "U3D",
        Some(b"PRC" | b"model/prc") => "PRC",
        _ => match name
            .as_deref()?
            .rsplit_once('.')?
            .1
            .to_ascii_lowercase()
            .as_str()
        {
            "prc" => "PRC",
            "u3d" => "U3D",
            _ => return None,
        },
    };
    Some(link(page, format, name))
}

#[derive(Default)]
struct Scan {
    links: Vec<PdfOutlineEntry>,
    visited: usize,
}
impl Scan {
    fn limit(&mut self) -> bool {
        self.visited += 1;
        self.visited > MAX_ENTRIES || self.links.len() >= MAX_MODELS
    }
    fn rich(&mut self, doc: &Document, page: usize, content: &Dictionary) -> bool {
        for config in array(content, b"Configurations", doc) {
            if self.limit() {
                return true;
            }
            let Ok((_, Object::Dictionary(config))) = doc.dereference(config) else {
                continue;
            };
            if subtype(config, doc) != Some(b"3D") {
                continue;
            }
            for item in array(config, b"Instances", doc) {
                if self.limit() {
                    return true;
                }
                if let Ok((_, Object::Dictionary(instance))) = doc.dereference(item)
                    && let Some(link) = asset(page, instance, doc)
                {
                    self.links.push(link);
                }
            }
        }
        false
    }
    fn annotation(&mut self, doc: &Document, page: usize, annot: &Dictionary) -> bool {
        match subtype(annot, doc) {
            Some(b"3D") => self.links.extend(native(page, annot, doc)),
            Some(b"RichMedia") => {
                if let Some(content) = dict(annot, b"RichMediaContent", doc) {
                    return self.rich(doc, page, content);
                }
            }
            _ => {}
        }
        false
    }
}

fn scan(doc: &Document, cancel: &AtomicBool) -> Result<(Vec<PdfOutlineEntry>, bool), String> {
    let mut scan = Scan::default();
    for (i, id) in doc.page_iter().enumerate() {
        check(cancel)?;
        if i >= MAX_PAGES {
            return Ok((scan.links, true));
        }
        let Ok(page) = doc.get_dictionary(id) else {
            continue;
        };
        for entry in array(page, b"Annots", doc) {
            check(cancel)?;
            if scan.limit() {
                return Ok((scan.links, true));
            }
            if let Ok((_, Object::Dictionary(annot))) = doc.dereference(entry)
                && scan.annotation(doc, i + 1, annot)
            {
                return Ok((scan.links, true));
            }
        }
    }
    Ok((scan.links, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::{Stream, dictionary};

    fn two_pages(doc: &mut Document, annots: Vec<Object>) {
        let pages = doc.new_object_id();
        let empty = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages});
        let array = doc.add_object(annots);
        let second = doc.add_object(dictionary! {"Type"=>"Page","Parent"=>pages,"Annots"=>array});
        doc.objects.insert(
            pages,
            dictionary! {"Type"=>"Pages","Kids"=>vec![empty.into(),second.into()],"Count"=>2}
                .into(),
        );
        let root = doc.add_object(dictionary! {"Type"=>"Catalog","Pages"=>pages});
        doc.trailer.set("Root", root);
    }

    #[test]
    fn direct_and_referenced_streams_are_page_links_only() {
        let mut doc = Document::new();
        let data = doc.add_object(Stream::new(
            dictionary! {"Type"=>"3D","Subtype"=>"U3D","Filter"=>"Unsupported"},
            vec![0],
        ));
        let annotation = doc.add_object(dictionary! {
            "Subtype"=>"3D","3DD"=>data,"Contents"=>lopdf::text_string("車"),
            "A"=>dictionary!{"S"=>"JavaScript","JS"=>Object::string_literal("inactive")}
        });
        let prc = doc.add_object(Stream::new(
            dictionary! {"Type"=>"3D","Subtype"=>"PRC"},
            vec![0],
        ));
        let reference = dictionary! {"Type"=>"3DRef","3DD"=>prc};
        two_pages(
            &mut doc,
            vec![
                annotation.into(),
                dictionary! {"Subtype"=>"Link","3DD"=>data}.into(),
                dictionary! {"Subtype"=>"3D","3DD"=>reference,"NM"=>Object::string_literal("Body")}
                    .into(),
            ],
        );
        let (items, limited) = scan(&doc, &AtomicBool::new(false)).unwrap();
        assert!(!limited);
        assert_eq!(
            items,
            [
                link(2, "U3D", Some("車".into())),
                link(2, "PRC", Some("Body".into()))
            ]
        );
        assert!(scan(&doc, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn navigation_survives_broken_bookmarks_and_skips_external_streams() {
        let mut doc = Document::new();
        let model = doc.add_object(Stream::new(dictionary! {"Subtype"=>"U3D"}, vec![1]));
        let external = doc.add_object(Stream::new(
            dictionary! {"Subtype"=>"U3D","F"=>Object::string_literal("external.u3d")},
            Vec::new(),
        ));
        let title = Object::string_literal("dice.u3d");
        two_pages(&mut doc,vec![
            dictionary!{"Subtype"=>"3D","3DD"=>model,"Contents"=>Object::string_literal("3D object"),"T"=>title}.into(),
            dictionary!{"Subtype"=>"3D","3DD"=>external}.into()
        ]);
        doc.catalog_mut().unwrap().set("Outlines", false);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("models.pdf");
        doc.save(&path).unwrap();
        let index = read_pdf_navigation(&path, &AtomicBool::new(false)).unwrap();
        assert!(index.bookmarks.is_err());
        assert_eq!(index.models, [link(2, "U3D", Some("dice.u3d".into()))]);
    }

    #[test]
    fn rich_media_needs_an_embedded_file_and_honors_limits() {
        let mut doc = Document::new();
        let content = doc.add_object(Stream::new(dictionary! {}, vec![1, 2, 3]));
        let spec =
            dictionary! {"F"=>Object::string_literal("dice.u3d"),"EF"=>dictionary!{"F"=>content}};
        let local = doc.add_object(dictionary! {"Subtype"=>"3D","Asset"=>spec});
        let remote = dictionary! {"Subtype"=>"3D","Asset"=>dictionary!{"F"=>Object::string_literal("remote.prc")}};
        let config = dictionary! {"Subtype"=>"3D","Instances"=>vec![remote.into(),local.into()]};
        let annotation=doc.add_object(dictionary!{
            "Subtype"=>"RichMedia","RichMediaContent"=>dictionary!{"Configurations"=>vec![config.into()]}
        });
        two_pages(&mut doc, vec![annotation.into(); MAX_MODELS + 1]);
        let (items, limited) = scan(&doc, &AtomicBool::new(false)).unwrap();
        assert!(limited);
        assert_eq!(items.len(), MAX_MODELS);
        assert!(
            items
                .iter()
                .all(|entry| entry.title == "3D · U3D · dice.u3d")
        );
    }
}
