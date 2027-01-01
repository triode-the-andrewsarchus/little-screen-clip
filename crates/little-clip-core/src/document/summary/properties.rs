//! Read stored metadata independently of Office rendering and thumbnail jobs.
use super::{Cursor, File, compound, read_held_snapshot, xml, zip_content};

#[derive(Default, Debug)]
pub struct OfficeProperties {
    pub title: Option<String>,
    pub author: Option<String>,
    pub language: Option<String>,
    pub application: Option<String>,
    pub pages: Option<usize>,
    pub slides: Option<usize>,
    pub words: Option<usize>,
}

impl OfficeProperties {
    fn properties(&mut self, doc: &roxmltree::Document<'_>) {
        for node in doc.descendants().filter(|n| n.is_element()) {
            let name = node.tag_name().name();
            let text = node.text().unwrap_or_default().trim();
            match name {
                "title" if !text.is_empty() => self.title = Some(super::compact(text)),
                "creator" | "initial-creator" if self.author.is_none() && !text.is_empty() => {
                    self.author = Some(super::compact(text))
                }
                "language" if !text.is_empty() => self.language = Some(super::compact(text)),
                "Application" | "generator" if !text.is_empty() => {
                    self.application = Some(super::compact(text))
                }
                "Pages" => self.pages = text.parse().ok(),
                "Words" => self.words = text.parse().ok(),
                "Slides" => self.slides = text.parse().ok(),
                "document-statistic" => {
                    for a in node.attributes() {
                        match a.name() {
                            "page-count" => self.pages = a.value().parse().ok(),
                            "word-count" => self.words = a.value().parse().ok(),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn legacy(file: &mut File, ext: &str) -> Option<Self> {
        let (bytes, _) = read_held_snapshot(file, 16 << 20).ok()?;
        let mut doc = compound::Ole::open(Cursor::new(&bytes)).ok()?;
        let mut out = Self::default();
        let summary = compound::stream(&mut doc, compound::SUMMARY, 2 << 20).unwrap_or_default();
        for (id, field) in compound::properties(&summary) {
            match id {
                2 => out.title = compound::text(field),
                4 => out.author = compound::text(field),
                14 => out.pages = positive(field),
                15 => out.words = positive(field),
                // PIDSI_APPNAME in the SummaryInformation property set.
                18 => out.application = compound::text(field),
                _ => {}
            }
        }
        if ext == "doc" {
            if (out.pages.is_none() || out.words.is_none())
                && let Some(dop) = word_statistics(&mut doc)
            {
                let words = i32::from_le_bytes(dop[0x26..0x2a].try_into().unwrap());
                let pages = i16::from_le_bytes([dop[0x2e], dop[0x2f]]);
                out.words = out
                    .words
                    .or_else(|| usize::try_from(words).ok().filter(|n| *n != 0));
                out.pages = out
                    .pages
                    .or_else(|| usize::try_from(pages).ok().filter(|n| *n != 0));
            }
        } else if let Some(data) =
            compound::stream(&mut doc, "\u{5}DocumentSummaryInformation", 2 << 20)
        {
            out.slides = compound::properties(&data)
                .into_iter()
                .find(|(id, _)| *id == 7)
                .and_then(|(_, field)| positive(field));
        }
        Some(out)
    }
}

// Some .doc writers fill only the document properties in the table stream.
// MS-DOC FibRgFcLcb97 entry 31 gives fcDop and lcbDop. See Apache POI's
// hwpf/model/FIBFieldHandler.java and hwpf/model/types/DOPAbstractType.java.
fn word_properties_location(doc: &mut compound::Ole<'_>) -> Option<(&'static str, usize, usize)> {
    use std::io::Read;
    const DOP: usize = 0x9a + 31 * 8;
    let mut fib = [0; DOP + 8];
    doc.open_stream("WordDocument")
        .ok()?
        .read_exact(&mut fib)
        .ok()?;
    let word = |at: usize| u16::from_le_bytes([fib[at], fib[at + 1]]);
    let flags = word(10);
    // Refuse encrypted/obfuscated streams and incompatible FIB layouts.
    if word(0) != 0xa5ec
        || flags & 0x8100 != 0
        || word(0x20) != 14
        || word(0x3e) != 22
        || word(0x98) <= 31
    {
        return None;
    }
    let offset = compound::u32_at(&fib, DOP)?;
    let size = compound::u32_at(&fib, DOP + 4)?;
    let name = if flags & 0x200 != 0 {
        "1Table"
    } else {
        "0Table"
    };
    Some((name, offset, size))
}

fn word_statistics(doc: &mut compound::Ole<'_>) -> Option<[u8; 48]> {
    use std::io::{Read, Seek, SeekFrom};
    let (name, offset, size) = word_properties_location(doc)?;
    let mut stats = [0; 48];
    if size < stats.len() || offset.checked_add(size)? as u64 > doc.entry(name).ok()?.len() {
        return None;
    }
    let mut table = doc.open_stream(name).ok()?;
    table.seek(SeekFrom::Start(offset as u64)).ok()?;
    table.read_exact(&mut stats).ok()?;
    Some(stats)
}

fn positive(field: &[u8]) -> Option<usize> {
    (compound::u32_at(field, 0) == Some(3))
        .then(|| compound::u32_at(field, 4))?
        .filter(|n| (1..=i32::MAX as usize).contains(n))
}

/// Inspect the saved property sets and slide list on an admitted file. Never
/// infer pagination by rendering text or treating a PDF thumbnail as the body.
pub fn office_properties(file: &mut File, ext: &str) -> Option<OfficeProperties> {
    if matches!(ext, "abw" | "rtf") {
        let (bytes, _) =
            read_held_snapshot(file, if ext == "rtf" { 64 << 10 } else { 512 << 10 }).ok()?;
        let body = if ext == "rtf" {
            super::flat_rtf(&bytes)?
        } else {
            let doc = super::super::isolated::abiword_xml(&bytes).ok()?;
            super::run_text(doc.root_element(), &["c", "p"], usize::MAX)
        };
        return Some(OfficeProperties {
            words: Some(body.split_whitespace().count()),
            ..Default::default()
        });
    }
    if matches!(ext, "doc" | "ppt" | "pps") {
        return OfficeProperties::legacy(file, ext);
    }
    package(file, ext)
}

fn package(file: &File, ext: &str) -> Option<OfficeProperties> {
    let mut archive = zip_content::package_archive(file.try_clone().ok()?, 0).ok()?;
    let mut out = OfficeProperties::default();
    for name in ["docProps/core.xml", "docProps/app.xml", "meta.xml"] {
        if let Ok(bytes) = zip_content::entry(&mut archive, name, 256 << 10)
            && let Some(doc) = xml(&bytes)
        {
            out.properties(&doc);
        }
    }
    let listing = match ext {
        "key" => Some(("index.apxl", "slide")),
        "odp" | "otp" => Some(("content.xml", "page")),
        "pptx" | "ppsx" | "pptm" | "ppsm" | "potx" | "potm" => {
            Some(("ppt/presentation.xml", "sldId"))
        }
        _ => None,
    };
    if out.slides.is_none()
        && let Some((path, tag)) = listing
        && let Ok(bytes) = zip_content::entry(&mut archive, path, 1 << 20)
        && let Some(doc) = xml(&bytes)
    {
        out.slides =
            Some(doc.descendants().filter(|n| n.has_tag_name(tag)).count()).filter(|n| *n > 0)
    }
    if out.words.is_none() && listing.is_none() {
        out.words = word_count(&mut archive, ext);
    }
    Some(out)
}

// Some templates omit the saved word count. Count complete text runs only
// for small XML bodies, joining adjacent runs across style changes.
fn word_count(archive: &mut zip::ZipArchive<File>, ext: &str) -> Option<usize> {
    let path = match ext {
        "pages" => "index.xml",
        "odt" | "ott" | "odm" => "content.xml",
        "docx" | "dotx" | "docm" | "dotm" => "word/document.xml",
        _ => return None,
    };
    let bytes = zip_content::entry(archive, path, 1 << 20).ok()?;
    let doc = xml(&bytes)?;
    let body = super::run_text(doc.root_element(), &["t", "p", "h", "span"], usize::MAX);
    Some(body.split_whitespace().count()).filter(|n| *n != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_word_falls_back_to_its_selected_table_for_saved_statistics() {
        use std::io::Write;
        let mut fib = [0u8; 512];
        fib[0..2].copy_from_slice(&0xa5ecu16.to_le_bytes());
        fib[0x20] = 14;
        fib[0x3e] = 22;
        fib[0x98] = 93;
        fib[0x192] = 7;
        fib[0x196] = 48;
        let mut table = [0u8; 55];
        table[7 + 0x26..7 + 0x2a].copy_from_slice(&2304u32.to_le_bytes());
        table[7 + 0x2e] = 9;
        let read = |flags: u16, bytes: &[u8]| {
            let file = tempfile::tempfile().unwrap();
            let mut ole = cfb::CompoundFile::create(file).unwrap();
            let mut header = fib;
            header[10..12].copy_from_slice(&flags.to_le_bytes());
            ole.create_stream("WordDocument")
                .unwrap()
                .write_all(&header)
                .unwrap();
            ole.create_stream("1Table")
                .unwrap()
                .write_all(bytes)
                .unwrap();
            office_properties(&mut ole.into_inner(), "doc").unwrap()
        };
        let saved = read(0x200, &table);
        assert_eq!((saved.pages, saved.words), (Some(9), Some(2304)));
        assert!(read(0, &table).words.is_none());
        assert!(read(0x300, &table).pages.is_none());
        assert!(read(0x200, &table[..54]).words.is_none());
    }

    #[test]
    fn absent_statistics_preserve_language_and_whole_words_across_runs() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        let mut zip = zip::ZipWriter::new(&mut file);
        for (path, data) in [
            (
                "docProps/core.xml",
                "<properties><creator>Harbor</creator><language>en-US</language></properties>",
            ),
            (
                "docProps/app.xml",
                "<Properties><Application>Harbor Writer</Application></Properties>",
            ),
            (
                "word/document.xml",
                "<document><p><t>blue</t><t>bird</t></p><p><t>ocean</t></p></document>",
            ),
        ] {
            zip.start_file(path, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let stats = office_properties(&mut file, "docx").unwrap();
        assert_eq!(stats.language.as_deref(), Some("en-US"));
        assert_eq!(stats.application.as_deref(), Some("Harbor Writer"));
        assert_eq!(stats.words, Some(2));
        assert_eq!(stats.pages, None);
    }
}
