//! Normalize only explicit properties. A signature part says nothing about
//! certificate trust or the integrity of the rest of the document.
use super::super::{compact, run_text};
use super::{File, OfficeProperties, compound, positive, xml, zip_content};

impl OfficeProperties {
    pub(super) fn properties(&mut self, doc: &roxmltree::Document<'_>) {
        for node in doc.descendants().filter(|n| n.is_element()) {
            let name = node.tag_name().name();
            let text = node.text().unwrap_or_default().trim();
            if name == "document-statistic" {
                for a in node.attributes() {
                    self.statistic(a.name(), a.value());
                }
            } else if !text.is_empty() && !self.statistic(name, text) {
                self.label(name, text);
            }
        }
    }

    fn statistic(&mut self, name: &str, text: &str) -> bool {
        let target = match name {
            "Pages" | "page-count" => &mut self.pages,
            "Words" | "word-count" => &mut self.words,
            "Slides" => &mut self.slides,
            "Notes" => &mut self.notes,
            "HiddenSlides" => &mut self.hidden_slides,
            "MMClips" => &mut self.media,
            "Characters" | "non-whitespace-character-count" => &mut self.nonspace,
            "CharactersWithSpaces" | "character-count" => &mut self.chars,
            _ => return false,
        };
        *target = text.parse().ok();
        true
    }

    fn label(&mut self, name: &str, text: &str) {
        let dest = match name {
            "title" => &mut self.title,
            "creator" | "initial-creator" if self.author.is_none() => &mut self.author,
            "language" => &mut self.language,
            "Application" | "generator" => &mut self.application,
            "subject" => &mut self.subject,
            "description" if self.subject.is_none() => &mut self.subject,
            "keywords" | "keyword" => &mut self.keywords,
            "created" | "creation-date" => &mut self.created,
            "modified" | "date" => &mut self.modified,
            _ => return self.history(name, text),
        };
        if name == "keyword"
            && let Some(keywords) = dest
        {
            if keywords.len() < 400 {
                keywords.push_str(", ");
                keywords.push_str(&compact(text));
            }
        } else {
            *dest = Some(compact(text))
        }
    }

    fn history(&mut self, name: &str, text: &str) {
        match name {
            "revision" | "editing-cycles" => self.revision = text.parse().ok(),
            "TotalTime" => {
                self.edit_seconds = text.parse::<u64>().ok().and_then(|v| v.checked_mul(60))
            }
            "editing-duration" => self.edit_seconds = duration(text),
            _ => {}
        }
    }

    pub(super) fn body(&mut self, text: &str) {
        self.words
            .get_or_insert_with(|| text.split_whitespace().count());
        self.chars.get_or_insert_with(|| text.chars().count());
        self.nonspace
            .get_or_insert_with(|| text.chars().filter(|c| !c.is_whitespace()).count());
    }

    pub(super) fn text_stats(&mut self, archive: &mut zip::ZipArchive<File>, ext: &str) {
        let path = match ext {
            "pages" => "index.xml",
            "odt" | "ott" | "odm" => "content.xml",
            "docx" | "dotx" | "docm" | "dotm" => "word/document.xml",
            _ => return,
        };
        if let Ok(bytes) = zip_content::entry(archive, path, 1 << 20)
            && let Some(doc) = xml(&bytes)
        {
            let body = run_text(doc.root_element(), &["t", "p", "h", "span"], usize::MAX);
            if !body.is_empty() {
                self.body(body.trim());
            }
        }
    }

    pub(super) fn package_flags(&mut self, archive: &mut zip::ZipArchive<File>) {
        if archive.index_for_name("[Content_Types].xml").is_some() {
            self.encrypted = Some(false);
            self.signature_part = Some(
                archive
                    .file_names()
                    .flatten()
                    .any(|path| path.starts_with("_xmlsignatures/") && path.ends_with(".xml")),
            );
        } else if let Ok(data) = zip_content::entry(archive, "META-INF/manifest.xml", 512 << 10)
            && let Some(doc) = xml(&data)
        {
            self.encrypted = Some(doc.descendants().any(|n| n.has_tag_name("encryption-data")));
            self.signature_part = Some(
                archive
                    .index_for_name("META-INF/documentsignatures.xml")
                    .is_some(),
            );
        }
    }

    pub(super) fn legacy_field(&mut self, id: usize, field: &[u8]) {
        match id {
            2 => self.title = compound::text(field),
            3 => self.subject = compound::text(field),
            4 => self.author = compound::text(field),
            5 => self.keywords = compound::text(field),
            9 => self.revision = compound::text(field).and_then(|v| v.trim().parse().ok()),
            10 => self.edit_seconds = ticks(field).map(|value| value / 10_000_000),
            12 => self.created = file_time(field),
            13 => self.modified = file_time(field),
            14 => self.pages = positive(field),
            15 => self.words = positive(field),
            16 => self.chars = positive(field),
            18 => self.application = compound::text(field),
            _ => {}
        }
    }
}

// VT_FILETIME holds intervals and instants in 100 ns ticks.
fn ticks(field: &[u8]) -> Option<u64> {
    if compound::u32_at(field, 0)? != 64 {
        return None;
    }
    Some(u64::from_le_bytes(field.get(4..12)?.try_into().ok()?))
}
fn file_time(field: &[u8]) -> Option<String> {
    let value = ticks(field)?;
    if value == 0 {
        return None;
    }
    let seconds = (value / 10_000_000) as i64 - 11_644_473_600;
    chrono::DateTime::from_timestamp(seconds, ((value % 10_000_000) * 100) as u32)
        .map(|t| t.to_rfc3339())
}

// OpenDocument editing time is a duration, not an instant. Reject calendar
// years/months where the length is undefined.
fn duration(value: &str) -> Option<u64> {
    let mut rest = value.strip_prefix('P')?;
    let mut total = 0u64;
    if let Some((d, tail)) = rest.split_once('D') {
        total = d.parse::<u64>().ok()?.checked_mul(86400)?;
        if tail.is_empty() {
            return Some(total);
        }
        rest = tail;
    }
    rest = rest.strip_prefix('T')?;
    if rest.is_empty() {
        return None;
    }
    for (mark, scale) in [('H', 3600), ('M', 60), ('S', 1)] {
        if let Some((n, tail)) = rest.split_once(mark) {
            let n = if mark == 'S' { n.split('.').next()? } else { n };
            total = total.checked_add(n.parse::<u64>().ok()?.checked_mul(scale)?)?;
            rest = tail;
        }
    }
    rest.is_empty().then_some(total)
}

#[test]
fn editing_time_is_not_a_date() {
    assert_eq!(duration("P1DT1H2M3.4S"), Some(90123));
    assert_eq!(duration("P1M"), None);
    assert_eq!(duration("PT18446744073709551615H"), None);
}
