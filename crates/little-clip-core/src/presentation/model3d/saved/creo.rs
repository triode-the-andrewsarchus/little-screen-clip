//! Creo / Pro/ENGINEER PSB containers. TOC and CMNM layout reference:
//! [cadmpeg project](https://github.com/cadmpeg/cadmpeg/blob/d312add6ce668f84926893c5c00709d79499a043/docs/formats/creo_prt.md), CC BY 4.0.
use super::{IMAGE_BYTES, Preview, cancelled, locate, picture};
use std::{path::Path, sync::atomic::AtomicBool};

const END: &[u8] = b"\n#-END_OF_UGC_HEADER\n";
const VIEW: &[u8] = b"#THMB_IMG_MAIN\n";

fn revision(path: &Path) -> Option<&str> {
    path.extension()?
        .to_str()
        .filter(|s| (1..=10).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit()))
}

/// Suffix hint for wall.prt, wall.prt.17, assemblies and drawings. Use
/// [super::detect] on the admitted prefix to distinguish NX and Solid Edge.
pub fn creo_extension(path: &Path) -> Option<&'static str> {
    let path = if revision(path).is_some() {
        Path::new(path.file_stem()?)
    } else {
        path
    };
    let ext = path.extension()?;
    ["prt", "asm", "drw"]
        .into_iter()
        .find(|name| ext.eq_ignore_ascii_case(name))
}

pub(super) fn title(path: &Path, prefix: &[u8]) -> Option<&'static str> {
    let end = locate(prefix, END, 8192)?;
    let first = prefix[..end].split(|&b| b == b'\n').next()?;
    let mut words = std::str::from_utf8(first).ok()?.split_ascii_whitespace();
    if !matches!(words.next()?, "#UGC:1" | "#UGC:2") {
        return None;
    }
    let kind = words.next()?;
    words.next()?.parse::<u32>().ok()?;
    match (creo_extension(path)?, kind) {
        ("prt", "PART" | "P") => Some("Creo part"),
        ("asm", "ASSEMBLY" | "A") => Some("Creo assembly"),
        ("drw", "DRAWING" | "D") => Some("Creo drawing"),
        _ => None,
    }
}

fn model_name(header: &[u8]) -> Option<&str> {
    let mut records = header
        .split(|&b| b == b'\n')
        .filter_map(|line| line.strip_prefix(b"#- CMNM "));
    let entry = records.next()?;
    if records.next().is_some() {
        return None;
    }
    let n = usize::from_str_radix(std::str::from_utf8(entry.get(..3)?).ok()?, 16).ok()?;
    let name = std::str::from_utf8(entry.get(3..3 + n)?).ok()?.trim();
    (!name.is_empty() && !name.chars().any(char::is_control)).then_some(name)
}

pub(super) fn inspect(
    view: &mut Preview,
    path: &Path,
    data: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let end = locate(data, END, 8192).ok_or("Missing Creo header")?;
    if let Some(name) = model_name(&data[..end]) {
        view.details
            .push(("Model".into(), name.chars().take(192).collect()));
    }
    if let Some(version) = revision(path) {
        view.details.push(("File revision".into(), version.into()));
    }
    let body = &data[end + END.len()..];
    let start = locate(body, b"#UGC_TOC ", 2048);
    let banner = &body[..start.unwrap_or(body.len().min(256))];
    if banner.starts_with(b"#Creo") || banner.starts_with(b"#Pro/ENGINEER") {
        let text = String::from_utf8_lossy(banner);
        let product = text
            .trim_start_matches('#')
            .split("(c)")
            .next()
            .unwrap_or_default();
        view.details.push((
            "Application".into(),
            product
                .split_whitespace()
                .filter(|word| *word != "TM")
                .collect::<Vec<_>>()
                .join(" "),
        ));
    }
    if let Some(offset) = start {
        directory(view, body, offset, cancel)?;
    } else if body.starts_with(b"#P_OBJECT ") {
        view.details
            .push(("Storage".into(), "Legacy Pro/ENGINEER object".into()));
    } else {
        return Err("Unsupported Creo directory".into());
    }
    Ok(())
}

fn rows(data: &[u8]) -> Option<std::slice::ChunksExact<'_, u8>> {
    let first = data.iter().take(512).position(|&b| b == b'\n')?;
    let header = std::str::from_utf8(&data[..first])
        .ok()?
        .strip_prefix("#UGC_TOC 2 ")?;
    let mut fields = header.split_ascii_whitespace();
    let count: usize = fields.next()?.parse().ok()?;
    let width: usize = fields.next()?.parse().ok()?;
    if !(1..=4096).contains(&count) || width != first + 1 {
        return None;
    }
    Some(data.get(width..width * (1 + count))?.chunks_exact(width))
}

fn directory(
    view: &mut Preview,
    body: &[u8],
    mut offset: usize,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut count = 0;
    let mut preview = None;
    for _ in 0..32 {
        cancelled(cancel)?;
        let table = body
            .get(offset..)
            .and_then(rows)
            .ok_or("Invalid Creo table of contents")?;
        let mut next = None;
        for row in table {
            let Some(section) = section(row, body) else {
                continue;
            };
            match section.name {
                "NEXT_TOC_ENTRY" if section.at > offset => next = Some(section.at),
                "THMB_IMG_MAIN" if preview.is_none() => preview = Some(section),
                _ => count += 1,
            }
        }
        let Some(at) = next else { break };
        offset = at;
    }
    view.details
        .push(("Document sections".into(), count.to_string()));
    if let Some(section) = preview {
        view.image = thumbnail(section, cancel);
    }
    Ok(())
}

struct Section<'a> {
    name: &'a str,
    at: usize,
    data: &'a [u8],
    expanded: usize,
}

fn section<'a>(row: &'a [u8], body: &'a [u8]) -> Option<Section<'a>> {
    let mut fields = std::str::from_utf8(row).ok()?.split_ascii_whitespace();
    let name = fields.next()?;
    if name == "ModelView" {
        fields.next()?;
    }
    let mut hex = || usize::from_str_radix(fields.next()?, 16).ok();
    let at = hex()?;
    let n = hex()?;
    let data = body.get(at..)?.get(..n)?;
    if name == "NEXT_TOC_ENTRY" {
        return data.starts_with(b"#UGC_TOC ").then_some(Section {
            name,
            at,
            data,
            expanded: 0,
        });
    }
    let after = data.strip_prefix(b"#")?.strip_prefix(name.as_bytes())?;
    if !matches!(after.first(), Some(b'\n' | b'#')) {
        return None;
    }
    Some(Section {
        name,
        at,
        data,
        expanded: hex().unwrap_or_default(),
    })
}

fn thumbnail(section: Section<'_>, cancel: &AtomicBool) -> Option<crate::ImageThumbnail> {
    let data = section.data.strip_prefix(VIEW)?;
    if data.len() > IMAGE_BYTES || !(1..=IMAGE_BYTES).contains(&section.expanded) {
        return None;
    }
    if data.starts_with(b"\x1f\x9d") {
        // Older thumbnails can use Unix compress. Only the validated payload
        // enters this isolated helper, with the expected output length as cap.
        let result = super::super::conversion_sandbox("/tmp")
            .ok()?
            .args(["--ro-bind", "/usr/bin/gzip", "/gzip", "--", "/gzip", "-dc"])
            .max_output_bytes(section.expanded)
            .stdin_bytes(data.to_vec())
            .run_cancellable(cancel)
            .ok()?;
        if !result.status.success()
            || result.stdout_truncated
            || result.stdout.len() != section.expanded
        {
            return None;
        }
        return picture(&result.stdout);
    }
    (data.len() == section.expanded)
        .then(|| picture(data))
        .flatten()
}
