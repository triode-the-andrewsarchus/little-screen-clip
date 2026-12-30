//! XPS reading order follows the root relationship, fixed document
//! sequence and document references. Other ZIP members may be stale.
use super::{AtomicBool, File, Ordering, sandbox};
use crate::ebook::resource;
use little_clip_core::{kernel_interface, zip_content};
use std::{collections::HashMap, os::fd::AsRawFd, path::Path};

struct Index {
    archive: zip::ZipArchive<File>,
    names: HashMap<String, String>,
    remaining: usize,
}

impl Index {
    fn open(file: &File) -> Result<Self, String> {
        // A cloned descriptor would share its seek position with simultaneous
        // page requests. Reopen only the already pinned regular file.
        let path = format!("/proc/self/fd/{}", file.as_raw_fd());
        let handle =
            kernel_interface::open_content(Path::new(&path), true).map_err(|e| e.to_string())?;
        let archive = zip_content::archive_file(handle, u32::MAX.into())?;
        let mut names = HashMap::new();
        for name in archive.file_names() {
            let name = name.map_err(|e| e.to_string())?;
            if name.ends_with('/') {
                continue;
            }
            let key = percent_encoding::percent_decode_str(&name)
                .decode_utf8()
                .map_err(|e| e.to_string())?
                .to_lowercase();
            if names.insert(key, name.into_owned()).is_some() {
                return Err("Ambiguous XPS part names".into());
            }
        }
        Ok(Self {
            archive,
            names,
            remaining: 32 << 20,
        })
    }

    fn read(&mut self, part: &str) -> Result<Vec<u8>, String> {
        let name = self
            .names
            .get(&part.to_lowercase())
            .ok_or("Missing XPS index part")?;
        let bytes = zip_content::entry(&mut self.archive, name, self.remaining.min(8 << 20))?;
        self.remaining -= bytes.len();
        if let Some((encoding, skip)) = encoding_rs::Encoding::for_bom(&bytes) {
            let text = encoding
                .decode_without_bom_handling_and_without_replacement(&bytes[skip..])
                .ok_or("Invalid XPS index encoding")?;
            return Ok(text.into_owned().into_bytes());
        }
        Ok(bytes)
    }

    fn sequence_path(&mut self) -> Result<String, String> {
        let rels = self.read("_rels/.rels")?;
        let relationships = crate::xml(&rels)?;
        let target = relationships
            .root_element()
            .children()
            .find(|r| {
                r.attribute("Type")
                    .is_some_and(|s| s.ends_with("/fixedrepresentation"))
                    && r.attribute("TargetMode") != Some("External")
            })
            .and_then(|r| r.attribute("Target"))
            .ok_or("Missing XPS fixed representation")?;
        Ok(target.to_owned())
    }

    fn locate(&mut self, page: usize, token: &AtomicBool) -> Result<Page, String> {
        let target = self.sequence_path()?;
        let bytes = self.read(&resource("/", &target)?)?;
        let sequence = crate::xml(&bytes)?;
        let mut selected = None;
        let mut total = 0;
        for (i, reference) in sequence
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("DocumentReference"))
            .enumerate()
        {
            if token.load(Ordering::Relaxed) {
                return Err("XPS inspection cancelled".into());
            }
            let source = reference
                .attribute("Source")
                .ok_or("Missing XPS document reference")?;
            let bytes = self.read(&resource(&target, source)?)?;
            let count = crate::xml(&bytes)?
                .root_element()
                .children()
                .filter(|n| n.has_tag_name("PageContent"))
                .count();
            if (total..total + count).contains(&page) {
                selected = Some((i + 1, page - total + 1, count));
            }
            total += count;
        }
        let (doc, index, count) = selected.ok_or("Page outside XPS document")?;
        Ok(Page {
            doc,
            index,
            count,
            total,
        })
    }
}

struct Page {
    doc: usize,
    index: usize,
    count: usize,
    total: usize,
}

pub(super) fn render(
    file: &File,
    page: usize,
    large: bool,
    token: &AtomicBool,
) -> Result<(usize, Vec<u8>), String> {
    let selected = Index::open(file)?.locate(page, token)?;
    let temp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
    let (request, fd) = sandbox::input(file)?
        .inherit_handle(temp.as_file())
        .map_err(|e| e.to_string())?;
    // xpstopng pads its suffix to the page count of the selected document.
    // Grant write access only to that single retained output.
    let digits = selected.count.ilog10() as usize + 1;
    let output = format!("/tmp/page-{:0digits$}.png", selected.index);
    let index = selected.index.to_string();
    let command = request
        .args([
            "--bind-fd",
            &fd.to_string(),
            &output,
            "/usr/bin/xpstopng",
            "-d",
            &selected.doc.to_string(),
            "-f",
            &index,
            "-l",
            &index,
            "-r",
            if large { "140" } else { "32" },
            "/input",
            "/tmp/page",
        ])
        .max_output_bytes(1024);
    sandbox::output(command, token)?;
    let bytes = crate::inspection::bytes(&mut temp.into_file(), 32 << 20)?;
    Ok((selected.total, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, Write};

    fn package(source: &str) -> File {
        let mut zip = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        let mut part = |name: &str, xml: &str| {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
        };
        part(
            "_rels/.rels",
            r#"<Relationships><Relationship Type="urn:test/fixedrepresentation" Target="/Book/list.fdseq"/></Relationships>"#,
        );
        part(
            "book/list.fdseq",
            &format!(
                r#"<FixedDocumentSequence>
            <DocumentReference Source="../B%20part.fdoc"/>
            <DocumentReference Source="{source}"/>
        </FixedDocumentSequence>"#
            ),
        );
        part("A.fdoc", "<FixedDocument><PageContent/></FixedDocument>");
        part(
            "B part.fdoc",
            "<FixedDocument><PageContent/><PageContent/></FixedDocument>",
        );
        part(
            "unused.fdoc",
            "<FixedDocument><PageContent/></FixedDocument>",
        );
        zip.finish().unwrap()
    }

    #[test]
    fn pages_follow_document_references_without_seeking_the_shared_handle() {
        let mut file = package("/A.fdoc");
        let offset = file.stream_position().unwrap();
        let mut index = Index::open(&file).unwrap();
        let token = AtomicBool::new(false);
        for (page, doc, local) in [(0, 1, 1), (1, 1, 2), (2, 2, 1)] {
            let p = index.locate(page, &token).unwrap();
            assert_eq!((p.doc, p.index, p.total), (doc, local, 3));
        }
        assert_eq!(file.stream_position().unwrap(), offset);
        assert!(index.locate(3, &token).is_err());
        assert!(index.locate(0, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn index_rejects_remote_and_missing_document_references() {
        for name in ["https://example.org/A.fdoc", "missing.fdoc"] {
            let mut index = Index::open(&package(name)).unwrap();
            assert!(index.locate(0, &AtomicBool::new(false)).is_err());
        }
    }
}
