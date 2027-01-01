//! Offline citation inspection. Preserve unknown fields and keep BibTeX
//! commands and symbols as text without executing or expanding them.
use super::Report;
use std::fmt::Write;

const MAX_RECORD: usize = 256 << 10;
const MAX_FIELDS: usize = 512;

pub(super) fn read(input: &[u8], ext: &str) -> Result<Report, String> {
    let mut report = Report::new(if ext == "bib" {
        "BibTeX bibliography"
    } else {
        "RIS bibliography"
    });
    visit(input, ext, |entry| entry.append(&mut report))?;
    report.summary = format!("{} references", report.rows.len());
    Ok(report)
}

fn visit(input: &[u8], ext: &str, mut accept: impl FnMut(Reference) -> bool) -> Result<(), String> {
    if input.len() > 16 << 20 {
        return Err("Bibliography exceeds 16 MiB".into());
    }
    let text = std::str::from_utf8(input)
        .map_err(|_| "Expected a UTF-8 bibliography")?
        .trim_start_matches('\u{feff}');
    let mut found = false;
    let mut record = |entry| {
        found = true;
        accept(entry)
    };
    match ext {
        "bib" => bibtex(text, &mut record)?,
        "ris" => ris(text, &mut record)?,
        _ => return Err("Unknown bibliography format".into()),
    }
    if !found {
        return Err("No citation records found".into());
    }
    Ok(())
}

/// Summary of complete records, excluding BibTeX directives and comments.
#[derive(Default)]
pub struct CitationInventory {
    pub references: usize,
    pub with_doi: usize,
    pub earliest: Option<u16>,
    pub latest: Option<u16>,
}

/// Read publication years without retaining formatted citations or expanding macros.
pub fn citation_inventory(
    input: &[u8],
    ext: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<CitationInventory, String> {
    let mut stats = CitationInventory::default();
    visit(input, ext, |entry| {
        stats.references += 1;
        stats.with_doi += usize::from(entry.first(&["doi", "do"]).is_some());
        if let Some(year) = entry
            .date()
            .get(..4)
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|y| *y > 0)
        {
            stats.earliest = Some(stats.earliest.unwrap_or(year).min(year));
            stats.latest = Some(stats.latest.unwrap_or(year).max(year));
        }
        !cancel.load(std::sync::atomic::Ordering::Relaxed)
    })?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("Bibliography cancelled".into());
    }
    Ok(stats)
}

#[derive(Default)]
struct Reference {
    fields: Vec<(String, String)>,
    bytes: usize,
}
impl Reference {
    fn push(&mut self, tag: &str, value: &str) -> Result<(), String> {
        self.bytes += tag.len() + value.len();
        if self.fields.len() >= MAX_FIELDS || self.bytes > MAX_RECORD {
            return Err("Excessive citation fields".into());
        }
        self.fields
            .push((tag.to_ascii_lowercase(), value.to_owned()));
        Ok(())
    }

    fn first(&self, tags: &[&str]) -> Option<&str> {
        tags.iter().find_map(|tag| {
            self.fields
                .iter()
                .find(|(k, v)| k == tag && !v.is_empty())
                .map(|(_, v)| v.as_str())
        })
    }

    fn date(&self) -> &str {
        self.first(&["year", "date", "py", "y1", "da"])
            .unwrap_or("")
            .trim_end_matches('/')
    }

    fn append(self, report: &mut Report) -> bool {
        let title = self
            .first(&["title", "ti", "t1", "ct", "bt", "key", "id"])
            .unwrap_or("Untitled")
            .replace(['{', '}'], "");
        let authors = self
            .fields
            .iter()
            .filter(|(tag, _)| matches!(tag.as_str(), "author" | "au" | "a1"))
            .map(|(_, v)| v.as_str())
            .collect::<Vec<_>>()
            .join("; ")
            .replace(['{', '}'], "");
        let date = self.date();
        let value = nonempty(&[&authors, date], " · ");
        let venue = self
            .first(&["journal", "booktitle", "jo", "jf", "t2", "publisher", "pb"])
            .unwrap_or("");
        let doi = self
            .first(&["doi", "do"])
            .map(|s| format!("doi {s}"))
            .unwrap_or_default();
        let year = if date.is_empty() {
            String::new()
        } else {
            format!("({date})")
        };
        let mut detail = nonempty(
            &[&nonempty(&[&authors, &year], " "), &title, venue, &doi],
            ". ",
        );
        detail.push('\n');
        for (name, value) in &self.fields {
            let _ = write!(detail, "\n{name}  {value}");
        }
        report.row(title, value, detail)
    }
}

fn nonempty(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .copied()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

fn ris(text: &str, accept: &mut impl FnMut(Reference) -> bool) -> Result<(), String> {
    let mut reference = Reference::default();
    for line in text.lines().map(str::trim_end).filter(|s| !s.is_empty()) {
        if let Some((tag, value)) = ris_field(line) {
            match tag {
                "ER" if !reference.fields.is_empty() => {
                    if !accept(std::mem::take(&mut reference)) {
                        break;
                    }
                }
                "TY" if reference.fields.is_empty() => reference.push(tag, value)?,
                "TY" | "ER" => return Err("Unexpected RIS record boundary".into()),
                _ if reference.fields.is_empty() => {
                    return Err("Expected an RIS record type".into());
                }
                _ => reference.push(tag, value)?,
            }
        } else {
            let (_, value) = reference.fields.last_mut().ok_or("Invalid RIS header")?;
            reference.bytes += 1 + line.len();
            if reference.bytes > MAX_RECORD {
                return Err("Excessive RIS entry".into());
            }
            value.push(' ');
            value.push_str(line.trim());
        }
    }
    if !reference.fields.is_empty() {
        return Err("Missing RIS end marker".into());
    }
    Ok(())
}

fn ris_field(line: &str) -> Option<(&str, &str)> {
    let (tag, rest) = line.split_at_checked(2)?;
    if !tag
        .bytes()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    Some((tag, rest.strip_prefix("  -")?.trim()))
}

fn bibtex(mut text: &str, accept: &mut impl FnMut(Reference) -> bool) -> Result<(), String> {
    while let Some((_, rest)) = skip(text).split_once('@') {
        let open = rest.find(['{', '(']).ok_or("Missing BibTeX entry body")?;
        let kind = rest[..open].trim().to_ascii_lowercase();
        if kind.len() > 64 || !kind.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err("Invalid BibTeX entry type".into());
        }
        text = &rest[open..];
        let body = group(&mut text)?;
        if matches!(kind.as_str(), "comment" | "preamble" | "string") {
            continue;
        }
        let (key, fields) = body.split_once(',').ok_or("Missing BibTeX key")?;
        let mut entry = Reference::default();
        entry.push("type", &kind)?;
        entry.push("key", key.trim())?;
        read_fields(fields, &mut entry)?;
        if !accept(entry) {
            break;
        }
    }
    Ok(())
}

fn skip(mut text: &str) -> &str {
    loop {
        text = text.trim_start();
        if !text.starts_with('%') {
            return text;
        }
        text = text.split_once('\n').map_or("", |(_, s)| s);
    }
}

fn read_fields(mut text: &str, entry: &mut Reference) -> Result<(), String> {
    while !skip(text).is_empty() {
        let (label, rest) = skip(text)
            .split_once('=')
            .ok_or("Missing BibTeX assignment")?;
        let label = label.trim();
        if label.is_empty() || label.len() > 128 {
            return Err("Invalid BibTeX field".into());
        }
        text = skip(rest);
        let mut value = String::new();
        loop {
            if text.starts_with(['{', '"']) {
                value.push_str(group(&mut text)?);
            } else {
                let end = text.find([',', '#']).unwrap_or(text.len());
                value.push_str(text[..end].trim());
                text = &text[end..];
            }
            text = skip(text);
            let Some(rest) = text.strip_prefix('#') else {
                break;
            };
            text = skip(rest);
        }
        entry.push(
            label,
            &value.split_whitespace().collect::<Vec<_>>().join(" "),
        )?;
        if text.is_empty() {
            break;
        }
        text = text
            .strip_prefix(',')
            .ok_or("Expected comma between BibTeX fields")?;
    }
    Ok(())
}

// Scan iteratively so malicious nesting cannot overflow the stack. A quoted
// value may contain protected braces and escaped quotes, commas or newlines.
fn group<'a>(text: &mut &'a str) -> Result<&'a str, String> {
    let end = match text.as_bytes().first() {
        Some(b'{') => b'}',
        Some(b'(') => b')',
        Some(b'"') => b'"',
        _ => return Err("Missing BibTeX delimiter".into()),
    };
    let mut depth = 0usize;
    let mut escaped = false;
    let mut quoted = false;
    for (i, b) in text.bytes().take(MAX_RECORD).enumerate().skip(1) {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'{' => {
                depth += 1;
                if depth > 128 {
                    return Err("Excessive BibTeX nesting".into());
                }
            }
            b'}' if depth > 0 => depth -= 1,
            _ if depth == 0 && !quoted && b == end => {
                let value = &text[1..i];
                *text = &text[i + 1..];
                return Ok(value);
            }
            b'"' if depth == 0 => quoted = !quoted,
            _ => {}
        }
    }
    Err("Unclosed or excessive BibTeX entry".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bibtex_nested_titles_quoted_fields_and_concatenation() {
        let raw = br#"% @book{not-a-record}
@string{team="Staff"}
@article{a,
title={An {XML} field,
  with {two {levels}}},
author = "Chao, A. and Evans, B.", year=2023, journal="Data" # " Science", doi={10.0000/example}}
@book(b,title="An \"example\", with punctuation")"#;
        let stats = citation_inventory(raw, "bib", &false.into()).unwrap();
        assert_eq!(
            (stats.references, stats.with_doi, stats.latest),
            (2, 1, Some(2023))
        );
        let report = read(raw, "bib").unwrap();
        assert_eq!(report.rows.len(), 2);
        let row = &report.rows[0];
        assert_eq!(row.name, "An XML field, with two levels");
        assert_eq!(row.value, "Chao, A. and Evans, B. · 2023");
        let first = row.detail.lines().next().unwrap();
        assert!(first.contains("Data Science") && first.contains("10.0000/example"));
        assert!(row.detail.contains("key  a"));
        assert!(report.rows[1].name.contains("punctuation"));
    }

    #[test]
    fn ris_preserves_multiple_authors_and_continuations() {
        let raw=b"TY  - JOUR\r\nAU  - Ali\r\nAU  - Bevan\r\nPY  - 2020///\r\nTI  - A multiline\r\n   title\r\nER  - \r\nTY  - BOOK\nT1  - Next\nER  -";
        let stats = citation_inventory(raw, "ris", &false.into()).unwrap();
        assert_eq!((stats.references, stats.earliest), (2, Some(2020)));
        assert!(citation_inventory(raw, "ris", &true.into()).is_err());
        let report = read(raw, "ris").unwrap();
        assert_eq!(report.rows.len(), 2);
        assert_eq!(report.rows[0].value, "Ali; Bevan · 2020");
        assert_eq!(report.rows[0].name, "A multiline title");
    }

    #[test]
    fn reject_truncation_oversized_and_deep_entries() {
        assert!(read(b"TY  - BOOK\nTI  - partial", "ris").is_err());
        assert!(read(b"@article{key, title={missing}", "bib").is_err());
        let nested = format!(
            "@book{{key,title={}x{} }}",
            "{".repeat(130),
            "}".repeat(130)
        );
        assert!(read(nested.as_bytes(), "bib").is_err());
        let fields = format!("TY  - BOOK\n{}ER  -\n", "AU  - a\n".repeat(MAX_FIELDS));
        assert!(read(fields.as_bytes(), "ris").is_err());
    }
}
