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
        return Ok(false);
    }
    for (path, root) in [
        ("visio/document.xml", "VisioDocument"),
        ("visio/pages/pages.xml", "Pages"),
    ] {
        let part = zip_content::entry(archive, path, 8 << 20)?;
        if !xml(&part)?.root_element().has_tag_name((NS, root)) {
            return Ok(false);
        }
    }
    Ok(true)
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
