//! Interpret librevenge events from isolated libwpd and libetonyek importers.
//! A saved thumbnail or a shared iWork index alone cannot identify a presentation.
use super::{AtomicBool, Drawing, File, Inspection, sandbox};
use little_clip_core::{xml_content, zip_content};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read, Seek, SeekFrom},
    os::unix::fs::FileExt,
    sync::{LazyLock, atomic::Ordering},
};

type Result<T> = std::result::Result<T, String>;

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    let (title, tool) = match ext {
        "wpd" => ("WordPerfect", "/usr/bin/wpd2raw"),
        "pages" => ("Apple Pages", "/usr/bin/pages2raw"),
        "key" => ("Apple Keynote", "/usr/bin/key2raw"),
        _ => return Err("Unsupported office document".into()),
    };
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if !(1..=256 << 20).contains(&size) {
        return Err("Empty document or larger than 256 MiB".into());
    }
    let mut doc = Drawing::new(title);
    let slides = ext == "key";
    let format = if ext == "wpd" {
        wordperfect(&mut doc, file, size)?
    } else {
        iwork(&mut doc, file, slides, cancel)?
    };
    let events = import(file, tool, &mut doc, cancel)?;
    let raw = String::from_utf8_lossy(&events);
    let count = body(&mut doc, &raw, slides, cancel)?;
    let label = if slides { "slide" } else { "paragraph" };
    let suffix = if count == 1 { "" } else { "s" };
    doc.report.summary = format!("{format} · {count} {label}{suffix}");
    doc.finish()
}

fn import(file: &File, tool: &str, doc: &mut Drawing, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let title = &doc.report.title;
    let mut output = sandbox::input(file)?
        .args([tool, "/input"])
        .max_output_bytes(12 << 20)
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "Could not import {title} with {tool}. {}",
            output.stderr_lossy().trim()
        ));
    }
    if output.stdout_truncated {
        doc.report.limited = true;
        let end = output.stdout.iter().rposition(|&b| b == b'\n').unwrap_or(0);
        output.stdout.truncate(end);
    } else if !output.stdout.trim_ascii_end().ends_with(b"endDocument()") {
        return Err(format!("Incomplete {title} document"));
    }
    if !output.stdout.starts_with(b"startDocument(") {
        return Err(format!("Missing {title} document"));
    }
    Ok(output.stdout)
}

fn wordperfect(doc: &mut Drawing, file: &File, size: u64) -> Result<String> {
    let mut header = [0; 16];
    let n = size.min(16) as usize;
    file.read_exact_at(&mut header[..n], 0)
        .map_err(|e| e.to_string())?;
    if !header.starts_with(b"\xffWPC") {
        // Older streams have no WPC header. Require a successful libwpd import.
        doc.row(
            "Format",
            "Legacy WordPerfect",
            "No WPC version header",
            None,
        );
        return Ok("Legacy".into());
    }
    let offset = u32::from_le_bytes(header[4..8].try_into().unwrap());
    if header[12..14] != [0; 2] || !(16..=size).contains(&u64::from(offset)) {
        return Err("Encrypted or invalid WordPerfect document".into());
    }
    let version = format!("{}.{}", header[10], header[11]);
    doc.row(
        "Format version",
        &version,
        "WPC file format major and minor version",
        None,
    );
    doc.row(
        "Document start",
        format!("Byte {offset}"),
        format!(
            "Product 0x{:02X} · File type 0x{:02X} · {size} bytes",
            header[8], header[9]
        ),
        None,
    );
    Ok(format!("WPC {version}"))
}

fn members<R: Read + Seek>(archive: &zip::ZipArchive<R>) -> Result<HashSet<String>> {
    let metadata = archive.metadata();
    if metadata.len() > 16000 {
        return Err("Too many iWork package entries".into());
    }
    let mut remaining = 512_u64 << 20;
    let mut paths = HashSet::with_capacity(metadata.len());
    for i in 0..metadata.len() {
        let entry = metadata.entry(i).map_err(|e| e.to_string())?;
        remaining = remaining
            .checked_sub(entry.size())
            .ok_or("iWork package exceeds expansion limits")?;
        if entry.encrypted() || !paths.insert(entry.name().map_err(|e| e.to_string())?.into_owned())
        {
            return Err("Ambiguous or encrypted iWork package".into());
        }
    }
    Ok(paths)
}

fn iwork(doc: &mut Drawing, file: &File, slides: bool, cancel: &AtomicBool) -> Result<String> {
    let mut archive =
        zip_content::package_archive(file.try_clone().map_err(|e| e.to_string())?, 0)?;
    let paths = members(&archive)?;
    let root = paths
        .iter()
        .next()
        .and_then(|p| p.split_once('/'))
        .map(|(first, _)| format!("{first}/"))
        .filter(|prefix| prefix != "Index/" && paths.iter().all(|p| p.starts_with(prefix)))
        .unwrap_or_default();
    let mut budget = 32 << 20;
    let format = index_version(doc, &mut archive, slides, &paths, &root, &mut budget)?;
    for item in [
        "Metadata/Properties.plist",
        "Metadata/BuildVersionHistory.plist",
        "buildVersionHistory.plist",
    ] {
        let path = format!("{root}{item}");
        if paths.contains(&path) {
            let metadata = zip_content::entry(&mut archive, &path, 256 << 10)
                .ok()
                .and_then(|bytes| {
                    budget -= bytes.len();
                    properties(&bytes)
                });
            if let Some(props) = metadata {
                property_rows(doc, props);
            } else {
                doc.report.limited = true;
            }
        }
    }
    for (i, path) in saved_previews(&paths, &root, slides)
        .into_iter()
        .enumerate()
    {
        if cancel.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        let Ok(raw) = zip_content::entry(&mut archive, &path, budget.min(doc.encoded)) else {
            doc.report.limited = true;
            break;
        };
        budget -= raw.len();
        let name = if slides {
            format!("Slide {}", i + 1)
        } else {
            "Saved preview".into()
        };
        let sheet = doc.page(&name)?;
        doc.preview(sheet, &raw);
        doc.row("Saved preview", name, path, Some(sheet));
    }
    Ok(format.into())
}

fn index_version(
    doc: &mut Drawing,
    archive: &mut zip::ZipArchive<File>,
    slides: bool,
    paths: &HashSet<String>,
    root: &str,
    budget: &mut usize,
) -> Result<&'static str> {
    let legacy = if slides {
        ["index.apxl", "index.apxl.gz"]
    } else {
        ["index.xml", "index.xml.gz"]
    };
    let index = legacy
        .into_iter()
        .chain(["Index/Document.iwa", "Index.zip"])
        .find(|name| paths.contains(&format!("{root}{name}")))
        .ok_or("Missing iWork package index")?;
    if index == "Index.zip" {
        let bytes = zip_content::entry(archive, &format!("{root}{index}"), 16 << 20)?;
        *budget -= bytes.len();
        let nested = zip_content::archive(&bytes)?;
        if !members(&nested)?.contains("Index/Document.iwa") {
            return Err("Missing iWork document index".into());
        }
    }
    let format = if legacy.contains(&index) {
        "iWork XML"
    } else {
        "iWork IWA"
    };
    doc.row(
        "Package",
        format,
        format!("{index} · {} entries", paths.len()),
        None,
    );
    Ok(format)
}

fn saved_previews(paths: &HashSet<String>, root: &str, slides: bool) -> Vec<String> {
    let cover = [
        "preview.jpg",
        "QuickLook/Thumbnail.jpg",
        "QuickLook/Thumbnail.png",
        "preview-web.jpg",
        "preview-micro.jpg",
    ]
    .into_iter()
    .map(|s| format!("{root}{s}"))
    .find(|s| paths.contains(s));
    let mut result: Vec<_> = cover.into_iter().collect();
    if slides {
        for i in result.len()..12 {
            let Some(path) = ["jpg", "png"]
                .into_iter()
                .map(|ext| format!("{root}thumbs/st{i}.{ext}"))
                .find(|s| paths.contains(s))
            else {
                break;
            };
            result.push(path);
        }
    }
    result
}

// A binary property list can share references. Bound the total data visited,
// including revisits, independently of the compressed and expanded ZIP sizes.
struct PropertyReader<'a> {
    bytes: Cursor<&'a [u8]>,
    remaining: usize,
}

impl Read for PropertyReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let len = out.len().min(self.remaining);
        let read = self.bytes.read(&mut out[..len])?;
        self.remaining -= read;
        Ok(read)
    }
}
impl Seek for PropertyReader<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(to)
    }
}

fn properties(bytes: &[u8]) -> Option<plist::Value> {
    if bytes.starts_with(b"bplist00") {
        let trailer = bytes.last_chunk::<32>()?;
        let objects = u64::from_be_bytes(trailer[8..16].try_into().ok()?);
        if objects > 256 {
            return None;
        }
        plist::Value::from_reader(PropertyReader {
            bytes: Cursor::new(bytes),
            remaining: 1 << 20,
        })
        .ok()
    } else {
        xml_content::validate(bytes, 8192, 48).ok()?;
        plist::Value::from_reader_xml(bytes).ok()
    }
}

fn property_rows(doc: &mut Drawing, props: plist::Value) {
    if let Some(dict) = props.as_dictionary() {
        for (key, label) in [
            ("fileFormatVersion", "Format version"),
            ("locale", "Locale"),
            ("language", "Language"),
        ] {
            if let Some(value) = dict.get(key).and_then(plist::Value::as_string) {
                doc.row(label, value, "", None);
            }
        }
    }
    if let Some(builds) = props.as_array() {
        for build in builds
            .iter()
            .rev()
            .take(12)
            .rev()
            .filter_map(plist::Value::as_string)
        {
            doc.row("Build history", build, "", None);
        }
    }
}

// Commas occur within values such as keyword lists. A new property must
// introduce another namespace-qualified key.
fn attributes(args: &str) -> Vec<(String, &str)> {
    static KEY: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?:^|, )[\w-]+:([\w-]+): ").unwrap());
    let mut fields = KEY.captures_iter(args).peekable();
    let mut result = Vec::new();
    while let Some(part) = fields.next() {
        let start = part.get(0).unwrap().end();
        let end = fields
            .peek()
            .map_or(args.len(), |next| next.get(0).unwrap().start());
        if end > start {
            let mut name = part[1].replace('-', " ").to_ascii_lowercase();
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            result.push((name, &args[start..end]));
        }
    }
    result
}

fn style_row(doc: &mut Drawing, label: &str, args: &str, count: usize) {
    let attrs = attributes(args);
    let names = [
        "Font name",
        "Font size",
        "Font weight",
        "Font style",
        "Text align",
        "Master page name",
        "Print orientation",
    ];
    let title = names
        .into_iter()
        .filter_map(|name| attrs.iter().find(|(k, _)| k == name).map(|(_, v)| *v))
        .collect::<Vec<_>>()
        .join(" · ");
    let detail = attrs
        .into_iter()
        .map(|(k, v)| format!("{k}  {v}"))
        .collect::<Vec<_>>()
        .join("\n");
    doc.row(
        label,
        format!("{title}  ×{count}").trim_start(),
        detail,
        None,
    );
}

#[derive(Default)]
struct Styles<'a> {
    counts: HashMap<(&'static str, &'a str), usize>,
    order: Vec<(&'static str, &'a str)>,
}

impl<'a> Styles<'a> {
    fn record(&mut self, doc: &mut Drawing, event: &str, args: &'a str) {
        if args.is_empty() {
            return;
        }
        let label = match event {
            "setDocumentMetaData" => None,
            "openSpan" => Some("Character style"),
            "openParagraph" => Some("Paragraph style"),
            "openPageSpan" => Some("Page layout"),
            "startSlide" => Some("Slide layout"),
            _ => return,
        };
        if args.len() > 64 << 10 {
            doc.report.limited = true;
            return;
        }
        let Some(label) = label else {
            for (key, value) in attributes(args) {
                doc.row(key, value, value, None);
            }
            return;
        };
        let key = (label, args);
        if let Some(count) = self.counts.get_mut(&key) {
            *count += 1;
        } else if self.counts.len() < 256 {
            self.order.push(key);
            self.counts.insert(key, 1);
        } else {
            doc.report.limited = true;
        }
    }
}

/// Return true when this event completes a paragraph or slide.
fn append_event(text: &mut String, event: &str, args: &str, slides: bool) -> bool {
    match event {
        "insertText" => text.push_str(if slides {
            args
        } else {
            args.strip_prefix("text: ").unwrap_or(args)
        }),
        "insertSpace" => text.push(' '),
        "insertTab" => text.push('\t'),
        "insertLineBreak" => text.push('\n'),
        "closeParagraph" | "closeListElement" if slides => text.push('\n'),
        "closeParagraph" | "closeListElement" => return true,
        "endSlide" => return slides,
        _ => {}
    }
    false
}

fn body(doc: &mut Drawing, raw: &str, slides: bool, cancel: &AtomicBool) -> Result<usize> {
    let mut styles = Styles::default();
    let mut active = !slides;
    let mut text = String::new();
    let mut count = 0;
    for line in raw.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        let Some((event, args)) = line
            .trim_start()
            .strip_suffix(')')
            .and_then(|s| s.split_once('('))
        else {
            continue;
        };
        styles.record(doc, event, args);
        // Master layers may contain text but are not slides in the reading order.
        if event == "startSlide" {
            active = true;
        }
        if !active || !append_event(&mut text, event, args, slides) {
            continue;
        }
        // Keep empty slides in their original slots, including the saved art.
        let title = if slides { "Slide" } else { "Paragraph" };
        let content = text.trim();
        if slides || !content.is_empty() {
            let sheet = (slides && count < doc.art.sheets.len()).then_some(count);
            count += 1;
            let row = doc.report.rows.len();
            let value: String = content
                .lines()
                .next()
                .unwrap_or("No text")
                .chars()
                .take(240)
                .collect();
            if doc.row(format!("{title} {count}"), value, content, sheet) {
                doc.report.reading_order.push(row);
            }
        }
        text.clear();
        active = !slides;
    }
    for (label, args) in styles.order {
        style_row(doc, label, args, styles.counts[&(label, args)]);
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_reader_joins_spans_and_counts_styles() {
        let events = "setDocumentMetaData(dc:title: City, dc:keywords: boats, tiles, water)\n\
            openSpan(style:font-name: Mono)\ninsertText(text: City)\ncloseSpan()\ninsertSpace()\n\
            openSpan(style:font-name: Mono)\ninsertText(text: tiles)\ncloseParagraph()\n";
        let mut doc = Drawing::new("Pages");
        let count = body(&mut doc, events, false, &AtomicBool::new(false)).unwrap();
        assert_eq!(count, 1);
        assert_eq!(doc.report.reading_order, [2]);
        assert_eq!(doc.report.rows[1].value, "boats, tiles, water");
        assert_eq!(doc.report.rows[2].detail, "City tiles");
        assert_eq!(doc.report.rows[3].value, "Mono  ×2");
    }

    #[test]
    fn blank_slides_keep_their_sheet_number_and_skip_master_text() {
        let events = "insertText(master)\nstartSlide()\nendSlide()\nstartSlide()\ninsertText(visible)\nendSlide()";
        let mut doc = Drawing::new("Keynote");
        doc.page("1").unwrap();
        doc.page("2").unwrap();
        assert!(body(&mut doc, events, true, &AtomicBool::new(true)).is_err());
        assert_eq!(
            body(&mut doc, events, true, &AtomicBool::new(false)).unwrap(),
            2
        );
        assert!(doc.report.rows[0].detail.is_empty());
        assert_eq!(doc.report.rows[1].detail, "visible");
        assert_eq!(doc.art.elements[1].sheet, Some(1));
    }

    #[test]
    fn rejects_invalid_inputs_before_running_a_tool() {
        use std::io::Write;
        let mut key = tempfile::tempfile().unwrap();
        key.write_all(b"-----BEGIN PRIVATE KEY-----\nSample")
            .unwrap();
        assert!(read(&key, "key", &AtomicBool::new(false)).is_err());
        let mut encrypted = tempfile::tempfile().unwrap();
        encrypted
            .write_all(b"\xffWPC\x10\0\0\0\x01\x2c\x02\x02\x01\0\0\0")
            .unwrap();
        let err = read(&encrypted, "wpd", &AtomicBool::new(false))
            .err()
            .unwrap();
        assert!(err.contains("Encrypted"));
        assert!(properties(b"bplist00").is_none());
        assert!(properties(b"<!DOCTYPE plist [<!ENTITY invalid 'bad'>]><plist/>").is_none());
    }
}
