//! Guarded inputs requiring the LibreOffice import filters.
use super::formats::{Format, Package};
use crate::{CommandRequest, file_source::read_held_snapshot, xml_content, zip_content};
use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
};

const LIMIT: usize = 64 << 20;
const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const MASTER_XML: &[(&str, &str, &str)] = &[
    ("content.xml", OFFICE, "document-content"),
    ("styles.xml", OFFICE, "document-styles"),
    ("meta.xml", OFFICE, "document-meta"),
    ("settings.xml", OFFICE, "document-settings"),
    (
        "META-INF/manifest.xml",
        "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0",
        "manifest",
    ),
    (
        "manifest.rdf",
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#",
        "RDF",
    ),
];

pub(super) enum Input {
    Pinned(File),
    Mounted(String),
}

impl Input {
    pub(super) fn append(self, request: CommandRequest) -> Result<CommandRequest, String> {
        match self {
            Self::Pinned(source) => request
                .arg_owned_content_file(source)
                .map_err(|e| e.to_string()),
            Self::Mounted(path) => Ok(request.arg(path)),
        }
    }
}

pub(super) fn command(
    format: Format,
    mut source: File,
    out_dir: &Path,
) -> Result<(CommandRequest, Input), String> {
    let binary = ["/usr/bin/libreoffice", "/usr/bin/soffice"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or("LibreOffice is required for this document preview")?;
    let (bytes, _) = read_held_snapshot(&mut source, LIMIT).map_err(|e| e.to_string())?;
    let bytes = match format.package {
        Package::AbiWord => abiword(&bytes)?.to_vec(),
        Package::Visio => {
            match format.extension {
                "vsd" => {
                    super::visio::binary(&bytes)?;
                }
                "vdx" => {
                    super::visio::drawing(&bytes)?;
                }
                _ => format.check_archive(&mut zip_content::archive(&bytes)?)?,
            }
            bytes
        }
        Package::MasterDocument => {
            master_document(format, &bytes)?;
            bytes
        }
        _ => unreachable!(),
    };

    let mount = format!("/input.{}", format.extension);
    let request = CommandRequest::helper("/usr/bin/bwrap")
        .resource_limit(rustix::process::Resource::As, 3 << 30)
        .resource_limit(rustix::process::Resource::Cpu, 25)
        .resource_limit(rustix::process::Resource::Core, 0)
        .stdin_bytes(bytes)
        .args([
            "--unshare-all",
            "--die-with-parent",
            "--new-session",
            "--clearenv",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "PATH",
            "/usr/bin",
            "--setenv",
            "LC_ALL",
            "C.UTF-8",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--ro-bind-try",
            "/etc/fonts",
            "/etc/fonts",
            "--ro-bind-try",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--bind",
        ])
        .arg(out_dir)
        .args([
            "/job",
            "--chdir",
            "/job",
            "--ro-bind-data",
            "0",
            &mount,
            binary,
        ]);
    Ok((request, Input::Mounted(mount)))
}

fn abiword(bytes: &[u8]) -> Result<&[u8], String> {
    Ok(&bytes[abiword_xml(bytes)?.root_element().range()])
}

pub(super) fn abiword_xml(bytes: &[u8]) -> Result<roxmltree::Document<'_>, String> {
    // The historical external AWML DTD is common. Parse without resolving it,
    // reject custom entities and forward only the verified document element.
    xml_content::validate(bytes, 500_000, 128)?;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let xml = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let root = xml.root_element();
    if !root.has_tag_name("abiword")
        || !matches!(
            root.tag_name().namespace(),
            None | Some("http://www.abisource.com/awml.dtd")
        )
    {
        return Err("Expected an AbiWord XML document".into());
    }
    reject_references(root)?;
    Ok(xml)
}

fn master_document(format: Format, bytes: &[u8]) -> Result<(), String> {
    let mut archive = zip_content::archive(bytes)?;
    check_master_archive(format, &mut archive, 8 << 20)
}

pub(super) fn check_master_archive<R: Read + Seek>(
    format: Format,
    archive: &mut zip::ZipArchive<R>,
    xml_limit: usize,
) -> Result<(), String> {
    format.check_archive(archive)?;
    // Only the standard self-contained package parts are opened. In particular
    // nested packages and linked chapter documents do not enter the converter.
    if !archive.file_names().all(|name| {
        name.is_ok_and(|name| {
            matches!(
                name.as_ref(),
                "mimetype" | "META-INF/" | "Thumbnails/" | "Thumbnails/thumbnail.png"
            ) || MASTER_XML.iter().any(|&(part, _, _)| name == part)
        })
    }) {
        return Err("Unsupported asset in OpenDocument master document".into());
    }
    if archive.index_for_name("Thumbnails/thumbnail.png").is_some() {
        let thumbnail = zip_content::entry(archive, "Thumbnails/thumbnail.png", 1 << 20)?;
        if !thumbnail.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Invalid OpenDocument master thumbnail".into());
        }
    }
    for &(name, namespace, tag) in MASTER_XML {
        if archive.index_for_name(name).is_some() {
            let bytes = zip_content::entry(archive, name, xml_limit)?;
            check_master_xml(&bytes, namespace, tag)?;
        }
    }
    Ok(())
}

fn check_master_xml(bytes: &[u8], namespace: &str, tag: &str) -> Result<(), String> {
    xml_content::validate(bytes, 250_000, 128)?;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let xml = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let root = xml.root_element();
    if !root.has_tag_name((namespace, tag)) {
        return Err(format!("Expected OpenDocument {tag}"));
    }
    if tag == "document-content"
        && !root
            .children()
            .filter(|node| node.has_tag_name((OFFICE, "body")))
            .any(|body| {
                body.children()
                    .any(|node| node.has_tag_name((OFFICE, "text")))
            })
    {
        return Err("Expected OpenDocument master document text".into());
    }
    reject_references(xml.root())
}

fn reject_references(root: roxmltree::Node<'_, '_>) -> Result<(), String> {
    let external = root.descendants().any(|node| {
        node.is_pi()
            || matches!(
                node.tag_name().name(),
                "section-source" | "dde-source" | "binary-data" | "object" | "object-ole"
            )
            || node.tag_name().namespace() == Some("http://www.w3.org/2001/XInclude")
            || node.attributes().any(|attribute| {
                matches!(attribute.name(), "href" | "src" | "base")
                    && !attribute.value().is_empty()
                    && !attribute.value().starts_with('#')
            })
    });
    if external {
        return Err("Document links to external resources".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Cursor, Write},
        sync::atomic::AtomicBool,
    };

    const ABIWORD: &[u8] = br#"<?xml version="1.0"?>
<!DOCTYPE abiword PUBLIC "-//ABISOURCE//DTD AWML 1.0 Strict//EN" "http://www.abisource.com/awml.dtd">
<abiword xmlns="http://www.abisource.com/awml.dtd" version="1.0" fileformat="1.0"><section><p><c>AbiWord preview</c></p></section></abiword>"#;

    fn master(body: &str, mime: &str) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            ("mimetype", mime.to_owned()),
            (
                "content.xml",
                format!(
                    r#"<office:document-content xmlns:office="{OFFICE}" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.2"><office:body><office:text text:global="true">{body}</office:text></office:body></office:document-content>"#
                ),
            ),
            (
                "META-INF/manifest.xml",
                format!(
                    r#"<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2"><manifest:file-entry manifest:full-path="/" manifest:media-type="{mime}"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#
                ),
            ),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn office_imports_validate_content_without_resolving_external_resources() {
        assert!(abiword(ABIWORD).unwrap().starts_with(b"<abiword "));
        assert!(abiword(br#"<abiword><section/></abiword>"#).is_ok());
        assert!(abiword(br#"<html>You must not import this as AbiWord.</html>"#).is_err());
        assert!(abiword(br#"<abiword><image href="file:///example.png"/></abiword>"#).is_err());
        assert!(
            abiword(br#"<!DOCTYPE abiword [<!ENTITY x "custom">]><abiword>&x;</abiword>"#).is_err()
        );

        let format = super::super::formats::identify(Path::new("master.odm")).unwrap();
        let contents = "<text:p>Master document preview</text:p>";
        master_document(format, &master(contents, format.mime)).unwrap();
        assert!(master_document(format, &master(contents, "application/zip")).is_err());
        let linked = r#"<text:section text:name="chapter"><text:section-source xlink:href="chapter.odt"/><text:p>Cached chapter</text:p></text:section>"#;
        let error = master_document(format, &master(linked, format.mime)).unwrap_err();
        assert_eq!(error, "Document links to external resources");
    }

    #[test]
    fn summaries_read_saved_abiword_and_master_text_and_decline_mislabeled_input() {
        let root = tempfile::tempdir().unwrap();
        let summary = super::super::office_summary;
        let cancel = AtomicBool::new(false);
        let abw = root.path().join("document.abw");
        let odm = root.path().join("master.odm");
        let mime = "application/vnd.oasis.opendocument.text-master";
        let package = master("<text:p>Master document preview</text:p>", mime);
        std::fs::write(&abw, ABIWORD).unwrap();
        std::fs::write(&odm, &package).unwrap();
        assert_eq!(summary(&abw, &cancel).unwrap().excerpt, "AbiWord preview");
        assert_eq!(
            summary(&odm, &cancel).unwrap().excerpt,
            "Master document preview"
        );

        std::fs::write(&abw, &package).unwrap();
        assert!(summary(&abw, &cancel).is_none());
        let linked = r#"<text:section text:name="chapter"><text:section-source xlink:href="chapter.odt"/><text:p>Cached chapter</text:p></text:section>"#;
        std::fs::write(&odm, master(linked, mime)).unwrap();
        assert!(summary(&odm, &cancel).is_none());
    }

    #[test]
    #[ignore = "requires LibreOffice, bubblewrap and pdftotext"]
    fn isolated_office_formats_produce_cached_pdf_previews() {
        let root = tempfile::tempdir().unwrap();
        let mime = "application/vnd.oasis.opendocument.text-master";
        for (name, bytes, expected) in [
            ("document.ABW", ABIWORD.to_vec(), "AbiWord preview"),
            (
                "diagram.vsdx",
                include_bytes!("../../tests/fixtures/office/process.vsdx").to_vec(),
                "Capture",
            ),
            (
                "diagram.vdx",
                include_bytes!("../../tests/fixtures/office/process.vdx").to_vec(),
                "Capture",
            ),
            (
                "master.odm",
                master("<text:p>Master document preview</text:p>", mime),
                "Master document preview",
            ),
        ] {
            let path = root.path().join(name);
            std::fs::write(&path, &bytes).unwrap();
            assert!(super::super::is_office_document(&path));
            let pdf = super::super::ensure_rendered_pdf_cancellable(&path, &AtomicBool::new(false))
                .unwrap();
            assert!(std::fs::read(pdf.as_path()).unwrap().starts_with(b"%PDF-"));
            let text = crate::pdf::extract_pdf_page_text(pdf.as_path(), 1).unwrap();
            assert!(text.contains(expected), "{text}");
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }
}
