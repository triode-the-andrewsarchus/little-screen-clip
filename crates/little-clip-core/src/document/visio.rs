//! Check the drawing itself before handing it to the isolated Draw importer.
//! The summary path only needs a few small XML members or OLE properties.
use crate::{compound, xml_content, zip_content};
use std::io::{Cursor, Read, Seek};

pub(super) fn validate(format: super::formats::Format, bytes: &[u8]) -> Result<(), String> {
    match format.extension {
        "vsd" => binary(bytes).map(drop),
        "vdx" => drawing(bytes).map(drop),
        _ => format.check_archive(&mut zip_content::archive(bytes)?),
    }
}

pub(super) fn binary(bytes: &[u8]) -> Result<compound::Ole<'_>, String> {
    let mut ole = compound::Ole::open(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut signature = [0; 18];
    ole.open_stream("VisioDocument")
        .and_then(|mut stream| stream.read_exact(&mut signature))
        .map_err(|_| "Missing Visio drawing stream")?;
    if signature != *b"Visio (TM) Drawing" {
        return Err("Expected a Visio drawing".into());
    }
    Ok(ole)
}

fn xml(bytes: &[u8]) -> Result<roxmltree::Document<'_>, String> {
    xml_content::validate(bytes, 500_000, 128)?;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    roxmltree::Document::parse(text).map_err(|e| e.to_string())
}

pub(super) fn drawing(bytes: &[u8]) -> Result<roxmltree::Document<'_>, String> {
    let doc = xml(bytes)?;
    let root = doc.root_element();
    let ns = root.tag_name().namespace();
    if root.tag_name().name() != "VisioDocument"
        || !matches!(
            ns,
            Some(
                "http://schemas.microsoft.com/visio/2003/core"
                    | "http://schemas.microsoft.com/visio/2002/core"
            )
        )
        || !root
            .children()
            .any(|n| n.has_tag_name("Pages") && n.tag_name().namespace() == ns)
    {
        return Err("Expected a Visio XML drawing with pages".into());
    }
    Ok(doc)
}

pub(super) fn package<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Result<bool, String> {
    page_index(archive).map(|part| part.is_some())
}

fn page_index<R: Read + Seek>(archive: &mut zip::ZipArchive<R>) -> Result<Option<Vec<u8>>, String> {
    const NS: &str = "http://schemas.microsoft.com/office/visio/2012/main";
    let types = zip_content::entry(archive, "[Content_Types].xml", 256 << 10)?;
    let valid = xml(&types)?.root_element().children().any(|n| {
        n.has_tag_name((
            "http://schemas.openxmlformats.org/package/2006/content-types",
            "Override",
        )) && n.attribute("PartName") == Some("/visio/document.xml")
            && n.attribute("ContentType") == Some("application/vnd.ms-visio.drawing.main+xml")
    });
    if !valid {
        return Ok(None);
    }
    let doc = zip_content::entry(archive, "visio/document.xml", 8 << 20)?;
    if !xml(&doc)?
        .root_element()
        .has_tag_name((NS, "VisioDocument"))
    {
        return Ok(None);
    }
    let bytes = zip_content::entry(archive, "visio/pages/pages.xml", 8 << 20)?;
    let valid = xml(&bytes)?.root_element().has_tag_name((NS, "Pages"));
    Ok(valid.then_some(bytes))
}

/// Saved drawing facts. Master shapes are separate from placed instances.
#[derive(Default)]
pub struct VisioInventory {
    pub pages: usize,
    pub shapes: Option<usize>,
    pub links: Option<usize>,
    pub masters: Vec<String>,
}

impl VisioInventory {
    fn masters(&mut self, doc: &roxmltree::Document<'_>) {
        self.masters = doc
            .descendants()
            .filter(|n| n.has_tag_name("Master"))
            .filter_map(|n| n.attribute("Name").or_else(|| n.attribute("NameU")))
            .take(64)
            .map(|s| s.chars().take(96).collect())
            .collect();
    }
}

/// Scan the page relationships, with no external or arbitrary ZIP reads.
/// Unknown, incomplete or oversized page sets retain the document counts.
pub fn visio_inventory(
    file: &mut std::fs::File,
    ext: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<VisioInventory> {
    let mut info = VisioInventory::default();
    let mut counts = Counts::default();
    if ext == "vdx" {
        let (bytes, _) = crate::file_source::read_held_snapshot(file, 4 << 20).ok()?;
        let doc = drawing(&bytes).ok()?;
        info.masters(&doc);
        for page in doc.descendants().filter(|n| n.has_tag_name("Page")) {
            info.pages += 1;
            counts.add(page);
        }
    } else if ext == "vsdx" {
        let mut zip = zip_content::archive_file(file.try_clone().ok()?, 256 << 20).ok()?;
        let bytes = page_index(&mut zip).ok()??;
        let doc = xml(&bytes).ok()?;
        let pages: Vec<_> = doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("Page"))
            .collect();
        info.pages = pages.len();
        if let Ok(data) = zip_content::entry(&mut zip, "visio/masters/masters.xml", 1 << 20)
            && let Ok(masters) = xml(&data)
        {
            info.masters(&masters)
        }
        if pages.len() > 64 || counts.parts(&mut zip, &pages, cancel).is_none() {
            return Some(info);
        }
    } else {
        return None;
    }
    info.shapes = Some(counts.shapes);
    info.links = Some(counts.links);
    Some(info)
}

fn page_targets<'a>(
    rels: &'a roxmltree::Document<'a>,
) -> Option<std::collections::HashMap<&'a str, &'a str>> {
    let mut targets = std::collections::HashMap::new();
    for rel in rels.root_element().children().filter(|r| {
        r.has_tag_name("Relationship")
            && r.attribute("Type").is_some_and(|t| t.ends_with("/page"))
            && r.attribute("TargetMode").is_none_or(|m| m == "Internal")
    }) {
        if targets
            .insert(rel.attribute("Id")?, rel.attribute("Target")?)
            .is_some()
        {
            return None;
        }
    }
    Some(targets)
}

#[derive(Default)]
struct Counts {
    shapes: usize,
    links: usize,
}
impl Counts {
    fn add(&mut self, page: roxmltree::Node<'_, '_>) {
        let connectors: std::collections::HashSet<_> = page
            .descendants()
            .filter(|n| n.has_tag_name("Connect"))
            .filter_map(|n| n.attribute("FromSheet"))
            .collect();
        self.links += connectors.len();
        self.shapes += page
            .descendants()
            .filter(|n| {
                n.has_tag_name("Shape")
                    && !n.attribute("ID").is_some_and(|id| connectors.contains(id))
            })
            .count();
    }
    fn parts(
        &mut self,
        zip: &mut zip::ZipArchive<std::fs::File>,
        pages: &[roxmltree::Node<'_, '_>],
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Option<()> {
        const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        let data = zip_content::entry(zip, "visio/pages/_rels/pages.xml.rels", 512 << 10).ok()?;
        let rels = xml(&data).ok()?;
        let mut targets = page_targets(&rels)?;
        let mut budget = 6 << 20;
        for page in pages {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            let id = page
                .children()
                .find(|n| n.has_tag_name("Rel"))?
                .attribute((REL, "id"))?;
            let name = targets.remove(id)?;
            if name.contains(['/', '\\', ':']) || !name.ends_with(".xml") {
                return None;
            }
            let data = zip_content::entry(zip, &format!("visio/pages/{name}"), budget).ok()?;
            budget -= data.len();
            let doc = xml(&data).ok()?;
            let root = doc.root_element();
            if !root.has_tag_name("PageContents") {
                return None;
            }
            self.add(root);
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{formats::identify, office_summary};
    use std::{path::Path, sync::atomic::AtomicBool};
    const FLAT: &[u8] = include_bytes!("../../tests/fixtures/office/process.vdx");
    const DRAWING: &[u8] = include_bytes!("../../tests/fixtures/office/process.vsdx");

    #[test]
    fn verify_visio_containers_and_summarize_first_page_text() {
        assert!(drawing(DRAWING).is_err());
        assert!(drawing(b"<VisioDocument><Pages/></VisioDocument>").is_err());
        assert!(binary(DRAWING).is_err());
        let word = include_bytes!("../../tests/fixtures/office/preview.dotx");
        let format = identify(Path::new("example.VSDX")).unwrap();
        assert!(
            format
                .check_archive(&mut zip_content::archive(word).unwrap())
                .is_err()
        );
        let root = tempfile::tempdir().unwrap();
        for (ext, bytes) in [("vdx", FLAT), ("vsdx", DRAWING)] {
            let path = root.path().join(format!("drawing.{ext}"));
            std::fs::write(&path, bytes).unwrap();
            let report = office_summary(&path, &AtomicBool::new(false)).unwrap();
            assert_eq!(report.excerpt, "Capture Review");
        }
    }
}
