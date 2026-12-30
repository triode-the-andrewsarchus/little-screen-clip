//! Passive Office text. Parse one pinned package, retain ordered parts within
//! the text budget, and never open relationship targets outside the archive.
use super::{BAD_CURSOR, PART_LIMIT, Prepared, TEXT_LIMIT, decode, prepared};
use little_clip_core::zip_content;
use regex::Regex;
use roxmltree::{Document, Node, ParsingOptions};
use std::{
    collections::{BTreeSet, HashMap},
    fs::File,
    sync::LazyLock,
};

type Result<T> = std::result::Result<T, String>;
const XML_LIMIT: usize = 8 << 20;
const XML_TOTAL: usize = 32 << 20;

struct Package {
    archive: zip::ZipArchive<File>,
    names: BTreeSet<String>,
    remaining: usize,
    partial: bool,
}

impl Package {
    fn open(file: &File) -> Result<Self> {
        let archive =
            zip_content::archive_file(file.try_clone().map_err(|e| e.to_string())?, 64 << 20)?;
        if archive.len() > 4096 {
            return Err("ZIP entry budget exceeded".into());
        }
        let mut partial = false;
        let mut names = BTreeSet::new();
        for name in archive.file_names() {
            let name = name.map_err(|e| e.to_string())?;
            if name.starts_with('/')
                || name.contains(['\\', '\0'])
                || name.split('/').any(|s| s == "..")
            {
                return Err("Invalid package member path".into());
            }
            partial |= name.contains("/media/")
                || name.contains("/embeddings/")
                || name.ends_with("vbaProject.bin");
            if !names.insert(name.into_owned()) {
                return Err("Duplicate package member".into());
            }
        }
        Ok(Self {
            archive,
            names,
            remaining: XML_TOTAL,
            partial,
        })
    }

    fn read(&mut self, name: &str) -> Result<String> {
        let data = zip_content::entry(&mut self.archive, name, XML_LIMIT.min(self.remaining))?;
        self.remaining -= data.len();
        decode(data, false)
    }

    fn related(&mut self, dir: &str, name: &str) -> Result<HashMap<String, String>> {
        let source = self.read(&format!("{dir}/_rels/{name}.xml.rels"))?;
        let doc = xml(&source)?;
        let mut targets = HashMap::new();
        for node in doc.root_element().children().filter(Node::is_element) {
            if node.attribute("TargetMode") == Some("External") {
                continue;
            }
            let id = node.attribute("Id").ok_or("Missing relationship ID")?;
            let target = node
                .attribute("Target")
                .ok_or("Missing relationship target")?;
            if targets.insert(id.into(), resolve(dir, target)?).is_some() {
                return Err("Duplicate relationship ID".into());
            }
        }
        Ok(targets)
    }

    fn ordered_parts(&mut self, sheets: bool) -> Result<Vec<Part>> {
        let (dir, name, tag, folder) = if sheets {
            ("xl", "workbook", "sheet", "xl/worksheets/")
        } else {
            ("ppt", "presentation", "sldId", "ppt/slides/")
        };
        let targets = self.related(dir, name)?;
        let source = self.read(&format!("{dir}/{name}.xml"))?;
        let doc = xml(&source)?;
        let mut parts = Vec::new();
        for node in doc
            .descendants()
            .filter(|n| n.has_tag_name(tag))
            .take(PART_LIMIT)
        {
            let path = node
                .attributes()
                .find(|a| a.name() == "id" && a.namespace().is_some())
                .and_then(|a| targets.get(a.value()))
                .filter(|p| p.starts_with(folder))
                .ok_or("Missing or invalid document part relationship")?;
            let label = if sheets {
                format!("sheet {}", node.attribute("name").unwrap_or("?"))
            } else {
                format!("slide {}", parts.len() + 1)
            };
            if label.len() + path.len() + 3 > 2048 {
                return Err("Document part location exceeds the staging budget".into());
            }
            parts.push(Part {
                path: path.clone(),
                location: format!("{label} ({path})"),
            });
        }
        Ok(parts)
    }

    fn parts(&mut self, kind: &str) -> Result<Vec<Part>> {
        static HEADERS: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^word/(?:header\d+|footer\d+|footnotes|endnotes|comments)\.xml$").unwrap()
        });
        static NOTES: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^ppt/notesSlides/notesSlide\d+\.xml$").unwrap());
        let (mut parts, extra) = match kind {
            "odt" => return Ok(vec![Part::named("content.xml")]),
            "xlsx" => return self.ordered_parts(true),
            "docx" => (vec![Part::named("word/document.xml")], &HEADERS),
            "pptx" => (self.ordered_parts(false)?, &NOTES),
            _ => return Err("Unsupported document kind".into()),
        };
        parts.extend(
            self.names
                .iter()
                .filter(|name| extra.is_match(name))
                .take(PART_LIMIT - parts.len())
                .map(|name| Part::named(name)),
        );
        Ok(parts)
    }

    fn part_text(
        &mut self,
        kind: &str,
        path: &str,
        strings: &[String],
        remaining: usize,
    ) -> Result<Text> {
        let source = self.read(path)?;
        let doc = xml(&source)?;
        let mut text = Text {
            text: String::new(),
            remaining,
            truncated: false,
        };
        match kind {
            "xlsx" => text.sheet(&doc, strings)?,
            "odt" => {
                self.partial |= doc
                    .descendants()
                    .any(|n| matches!(n.tag_name().name(), "image" | "object" | "object-ole"));
                text.paragraphs(&doc, true)?;
            }
            _ => text.paragraphs(&doc, false)?,
        }
        Ok(text)
    }

    fn strings(&mut self) -> Result<Vec<String>> {
        if !self.names.contains("xl/sharedStrings.xml") {
            return Ok(Vec::new());
        }
        let source = self.read("xl/sharedStrings.xml")?;
        let doc = xml(&source)?;
        Ok(doc
            .root_element()
            .children()
            .filter(|n| n.has_tag_name("si"))
            .map(runs)
            .collect())
    }
}

fn resolve(dir: &str, target: &str) -> Result<String> {
    if target.contains([':', '\\']) {
        return Err("Invalid internal relationship".into());
    }
    let mut path = Vec::new();
    if !target.starts_with('/') {
        path.push(dir);
    }
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                path.pop().ok_or("Escaping document relationship")?;
            }
            _ => path.push(segment),
        }
    }
    Ok(path.join("/"))
}

struct Part {
    path: String,
    location: String,
}

impl Part {
    fn named(name: &str) -> Self {
        Self {
            path: name.into(),
            location: name.into(),
        }
    }
}

fn xml(source: &str) -> Result<Document<'_>> {
    if source.contains("<!DOCTYPE") || source.contains("<!ENTITY") {
        return Err("Document type/entity declarations are not admitted".into());
    }
    let options = ParsingOptions {
        nodes_limit: 500_001,
        ..Default::default()
    };
    let doc = Document::parse_with_options(source, options).map_err(|e| e.to_string())?;
    for (index, node) in doc.descendants().filter(Node::is_element).enumerate() {
        if index >= 250_000 || node.ancestors().nth(129).is_some() {
            return Err("XML depth/element budget exceeded".into());
        }
    }
    Ok(doc)
}

// Apply the output bound while expanding repeated worksheet strings and
// OpenDocument whitespace, before an attacker can amplify them in memory.
struct Text {
    text: String,
    remaining: usize,
    truncated: bool,
}

impl Text {
    fn push(&mut self, value: &str) {
        let end = value.floor_char_boundary(self.remaining);
        self.text.push_str(&value[..end]);
        self.remaining -= end;
        if end < value.len() {
            self.truncated = true;
            self.remaining = 0;
        }
    }

    fn paragraphs(&mut self, doc: &Document, odt: bool) -> Result<()> {
        for (i, p) in doc
            .descendants()
            .filter(|n| n.has_tag_name("p") || (odt && n.has_tag_name("h")))
            .enumerate()
        {
            if i != 0 {
                self.push("\n");
            }
            for node in p.descendants() {
                if self.truncated {
                    return Ok(());
                }
                if odt {
                    self.odt_node(node)?;
                } else if node.has_tag_name("t") {
                    self.push(node.text().unwrap_or_default());
                }
            }
        }
        Ok(())
    }

    fn odt_node(&mut self, node: Node) -> Result<()> {
        match node.tag_name().name() {
            "s" => {
                let count = node
                    .attributes()
                    .find(|a| a.name() == "c")
                    .map_or("1", |a| a.value());
                let count = count
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n <= 4096)
                    .ok_or("ODT whitespace expansion budget exceeded")?;
                self.push(&" ".repeat(count));
            }
            "tab" => self.push("\t"),
            "line-break" => self.push("\n"),
            _ if node.is_text() => self.push(node.text().unwrap_or_default()),
            _ => {}
        }
        Ok(())
    }

    fn sheet(&mut self, doc: &Document, strings: &[String]) -> Result<()> {
        for cell in doc.descendants().filter(|n| n.has_tag_name("c")) {
            let value = cell
                .children()
                .find(|c| c.has_tag_name("v"))
                .and_then(|v| v.text())
                .unwrap_or("");
            let inline;
            let value = match (cell.attribute("t"), value) {
                (Some("s"), index) => index
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| strings.get(i))
                    .ok_or("Invalid shared-string index")?
                    .as_str(),
                (Some("inlineStr"), _) => {
                    inline = runs(cell);
                    &inline
                }
                (Some("b"), "0") => "false",
                (Some("b"), "1") => "true",
                _ => value,
            };
            if value.is_empty() {
                continue;
            }
            if !self.text.is_empty() {
                self.push("\n");
            }
            self.push(cell.attribute("r").unwrap_or("?"));
            self.push(": ");
            self.push(value);
            if self.truncated {
                break;
            }
        }
        Ok(())
    }
}

fn runs(node: Node) -> String {
    node.descendants()
        .filter(|n| n.has_tag_name("t"))
        .filter_map(|n| n.text())
        .collect()
}

pub(super) fn extract(file: &File, kind: &str, cursor: usize) -> Result<Prepared> {
    let mut package = Package::open(file)?;
    let parts = package.parts(kind)?;
    if cursor >= parts.len() {
        return Err(BAD_CURSOR.into());
    }
    package.partial |= parts.len() == PART_LIMIT || kind == "xlsx";
    let strings = if kind == "xlsx" {
        package.strings()?
    } else {
        Vec::new()
    };
    let mut remaining = TEXT_LIMIT;
    let mut output = Vec::new();
    for (i, part) in parts.into_iter().enumerate() {
        let text = package.part_text(kind, &part.path, &strings, remaining)?;
        remaining = text.remaining;
        if i >= cursor {
            output.push((part.location, text.text));
        }
        if text.truncated {
            package.partial = true;
            break;
        }
    }
    output.reverse();
    let (location, text) = output.pop().ok_or(BAD_CURSOR)?;
    let mut part = prepared(text, location, package.partial);
    part.next = (!output.is_empty()).then_some(cursor + 1);
    part.document_parts = output;
    Ok(part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn package(parts: &[(&str, &str)]) -> File {
        let mut writer = zip::ZipWriter::new(tempfile::tempfile().unwrap());
        for &(name, text) in parts {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(text.as_bytes()).unwrap();
        }
        writer.finish().unwrap()
    }

    #[test]
    fn docx_preserves_run_boundaries_and_supports_independent_resume() {
        let file = package(&[
            (
                "word/document.xml",
                r#"<w:document xmlns:w="word"><w:body><w:p><w:r><w:t>finan</w:t></w:r><w:r><w:t>cial</w:t></w:r></w:p><w:p><w:r><w:t>Second line</w:t></w:r></w:p></w:body></w:document>"#,
            ),
            ("word/header1.xml", "<hdr><p><t>Report header</t></p></hdr>"),
        ]);
        let mut first = extract(&file, "docx", 0).unwrap();
        assert_eq!(first.text, "financial\nSecond line");
        assert_eq!(first.next, Some(1));
        assert_eq!(first.coverage, "complete");
        let resumed = extract(&file, "docx", 1).unwrap();
        assert!(extract(&file, "docx", 2).is_err());
        drop(file);
        let last = first.take_document_part().unwrap();
        assert_eq!(last.text, "Report header");
        assert_eq!(last.location, "word/header1.xml");
        assert_eq!(resumed.text, last.text);
        assert!(last.next.is_none());
    }

    #[test]
    fn odt_keeps_whitespace_and_bounds_expansion() {
        let file = package(&[(
            "content.xml",
            r#"<document xmlns:t="text"><t:p>foo<t:s t:c="3"/>bar<t:tab/>next<t:line-break/>line</t:p><object/></document>"#,
        )]);
        let result = extract(&file, "odt", 0).unwrap();
        assert_eq!(result.text, "foo   bar\tnext\nline");
        assert!(result.coverage.starts_with("partial:"));
        let invalid = package(&[("content.xml", r#"<p><s c="4097"/></p>"#)]);
        assert!(extract(&invalid, "odt", 0).is_err());
    }

    #[test]
    fn pptx_follows_presentation_order_and_appends_notes_without_following_external_links() {
        let file = package(&[
            (
                "ppt/presentation.xml",
                r#"<presentation xmlns:r="relations"><sldId id="4" r:id="two"/><sldId id="5" r:id="one"/></presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<Relationships><Relationship Id="one" Target="slides/slide1.xml"/><Relationship Id="two" Target="/ppt/slides/slide2.xml"/><Relationship Id="other" TargetMode="External" Target="file:///etc/hosts"/></Relationships>"#,
            ),
            (
                "ppt/slides/slide1.xml",
                "<slide><p><t>Zip first</t></p></slide>",
            ),
            (
                "ppt/slides/slide2.xml",
                "<slide><p><t>Presentation first</t></p></slide>",
            ),
            ("ppt/notesSlides/notesSlide1.xml", "<p><t>Note</t></p>"),
        ]);
        let mut first = extract(&file, "pptx", 0).unwrap();
        assert_eq!(first.text, "Presentation first");
        assert_eq!(first.location, "slide 1 (ppt/slides/slide2.xml)");
        let mut second = first.take_document_part().unwrap();
        assert_eq!(second.text, "Zip first");
        assert_eq!(second.next, Some(2));
        let notes = second.take_document_part().unwrap();
        assert_eq!(notes.text, "Note");
        assert!(notes.next.is_none());
    }

    #[test]
    fn xlsx_indexes_only_saved_values_and_discloses_style_limits() {
        let file = package(&[
            (
                "xl/workbook.xml",
                r#"<workbook xmlns:r="relations"><sheets><sheet name="Data" r:id="data"/></sheets></workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                r#"<Relationships><Relationship Id="data" Target="worksheets/data.xml"/></Relationships>"#,
            ),
            (
                "xl/sharedStrings.xml",
                "<sst><si><r><t>Balance</t></r></si></sst>",
            ),
            (
                "xl/worksheets/data.xml",
                r#"<worksheet><sheetData><row><c r="A1" t="s"><v>0</v></c><c r="B1"><f>WEBSERVICE("https://invalid.test/secret")</f><v>42.5</v></c><c r="C1" t="b"><v>0</v></c><c r="D1" t="inlineStr"><is><t>Inline</t></is></c></row></sheetData></worksheet>"#,
            ),
        ]);
        let sheet = extract(&file, "xlsx", 0).unwrap();
        assert_eq!(sheet.text, "A1: Balance\nB1: 42.5\nC1: false\nD1: Inline");
        assert_eq!(sheet.location, "sheet Data (xl/worksheets/data.xml)");
        assert!(sheet.coverage.starts_with("partial:"));
    }

    #[test]
    fn reject_entities_path_escapes_excessive_nesting_and_oversized_xml() {
        assert!(
            xml(r#"<!DOCTYPE x [<!ENTITY payload SYSTEM "file:///etc/passwd">]><x>&payload;</x>"#)
                .is_err()
        );
        assert!(xml(&format!("{}{}", "<x>".repeat(129), "</x>".repeat(129))).is_err());
        assert!(resolve("xl", "../../etc/hosts").is_err());
        assert!(resolve("ppt", "https://invalid.test/secret").is_err());
        let file = package(&[("../word/document.xml", "<x/>")]);
        assert!(extract(&file, "docx", 0).is_err());
        let file = package(&[(
            "word/document.xml",
            &format!("<p>{}</p>", "a".repeat(XML_LIMIT)),
        )]);
        assert!(extract(&file, "docx", 0).is_err());
    }
}
