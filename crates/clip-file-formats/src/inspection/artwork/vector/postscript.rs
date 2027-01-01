//! Bounded PDF and DSC inspection for Illustrator and encapsulated PostScript.
use super::{Drawing, Import, MAX_PNG, Render, Result, le32_at, region};
use regex::bytes::Regex;
use std::{collections::HashMap, sync::LazyLock};

pub(super) fn inspect(
    doc: &mut Drawing,
    render: &Render<'_>,
    ext: &str,
    len: u64,
) -> Result<Import> {
    let header = region(render.file, 0, len.min(12))?;
    if ext == "ai" && header.starts_with(b"%PDF-") {
        return illustrator_pdf(doc, render, &header, len);
    }
    let (start, fields) = dsc(render, &header, len, ext)?;
    describe(doc, &start, &fields, render.edge)
}

fn dsc(
    render: &Render<'_>,
    header: &[u8],
    len: u64,
    ext: &str,
) -> Result<(Vec<u8>, HashMap<String, String>)> {
    let (offset, length) = postscript_range(header, len)?;
    let start = region(render.file, offset, length.min(131072))?;
    let mut fields = HashMap::new();
    comments(&start, &mut fields);
    if length > 131072 {
        comments(
            &region(render.file, offset + length - 8192, 8192)?,
            &mut fields,
        );
    }
    check_type(&start, &fields, ext)?;
    Ok((start, fields))
}

pub(super) fn inventory(render: &Render<'_>, ext: &str) -> Result<super::super::LayoutInfo> {
    let len = render.file.metadata().map_err(|e| e.to_string())?.len();
    let header = region(render.file, 0, len.min(12))?;
    let fields = if ext == "ai" && header.starts_with(b"%PDF-") {
        if len > 64 << 20 {
            return Err("Large Illustrator project".into());
        }
        let metadata = render.convert(&["/usr/bin/pdfinfo", "/input"], 32768)?;
        String::from_utf8_lossy(&metadata)
            .lines()
            .filter_map(|line| {
                let (key, value) = line.split_once(':')?;
                Some((key.to_string(), value.trim().to_string()))
            })
            .collect()
    } else {
        dsc(render, &header, len, ext)?.1
    };
    Ok(super::super::LayoutInfo {
        title: fields.get("Title").cloned().unwrap_or_default(),
        pages: fields.get("Pages").and_then(|n| n.parse().ok()),
        paper_points: bounds(&fields).and_then(extent).ok(),
        version: fields
            .get("PDF version")
            .map(|v| format!("PDF {v}"))
            .unwrap_or_default(),
        ..Default::default()
    })
}

fn illustrator_pdf(
    doc: &mut Drawing,
    render: &Render<'_>,
    header: &[u8],
    len: u64,
) -> Result<Import> {
    static VERSION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?-u)^%PDF-[12]\.\d\b").unwrap());
    static END: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?-u)startxref\s+\d+\s+%%EOF").unwrap());
    let tail = region(render.file, len.saturating_sub(4096), len.min(4096))?;
    if !VERSION.is_match(header) || !END.is_match(&tail) {
        return Err("Incomplete Illustrator PDF stream".into());
    }
    doc.row(
        "PDF compatibility",
        String::from_utf8_lossy(&header[..8]),
        "Preview uses the first PDF page",
        None,
    );
    Ok(Import::Pdf)
}

fn describe(
    doc: &mut Drawing,
    start: &[u8],
    fields: &HashMap<String, String>,
    edge: u32,
) -> Result<Import> {
    let first = start[..start.len().min(128)]
        .split(|c| matches!(c, b'\n' | b'\r'))
        .next()
        .unwrap_or_default();
    doc.row("PostScript", String::from_utf8_lossy(first), "", None);
    for key in [
        "Title",
        "Creator",
        "CreationDate",
        "LanguageLevel",
        "DocumentFonts",
        "Pages",
    ] {
        if let Some(value) = fields.get(key) {
            doc.row(key, value, "", None);
        }
    }
    let bounds = bounds(fields)?;
    let [width, height] = extent(bounds)?;
    doc.row(
        "Bounding box",
        format!("{width} × {height} pt"),
        bounds,
        None,
    );
    Ok(Import::PostScript([width, height].map(|side| {
        (side / width.max(height) * f64::from(edge))
            .round_ties_even()
            .clamp(1.0, f64::from(edge)) as u32
    })))
}

fn postscript_range(header: &[u8], len: u64) -> Result<(u64, u64)> {
    if !header.starts_with(b"\xc5\xd0\xd3\xc6") {
        return Ok((0, len));
    }
    let start = u64::from(le32_at(header, 4)?);
    let size = u64::from(le32_at(header, 8)?);
    if start < 30 || start + size > len {
        return Err("Invalid binary EPS offset".into());
    }
    Ok((start, size))
}

fn check_type(start: &[u8], fields: &HashMap<String, String>, ext: &str) -> Result<()> {
    if !start.starts_with(b"%!PS-Adobe-") {
        return Err("Expected an encapsulated PostScript document".into());
    }
    if start[..start.len().min(80)]
        .windows(5)
        .any(|s| s == b"EPSF-")
        || (ext == "ai"
            && fields
                .get("Creator")
                .is_some_and(|v| v.contains("Illustrator")))
    {
        return Ok(());
    }
    Err("Unrecognized PostScript drawing".into())
}

fn comments(data: &[u8], fields: &mut HashMap<String, String>) {
    // Later trailer fields replace DSC placeholders such as (atend).
    for line in data.split(|c| matches!(c, b'\n' | b'\r')) {
        let Some(line) = line.strip_prefix(b"%%") else {
            continue;
        };
        let Some(colon) = line.iter().position(|&c| c == b':') else {
            continue;
        };
        let Ok(key) = std::str::from_utf8(&line[..colon]) else {
            continue;
        };
        if !matches!(
            key,
            "Title"
                | "Creator"
                | "CreationDate"
                | "LanguageLevel"
                | "DocumentFonts"
                | "Pages"
                | "HiResBoundingBox"
                | "BoundingBox"
        ) {
            continue;
        }
        let raw = line[colon + 1..].trim_ascii();
        if raw != b"(atend)" && !raw.is_empty() {
            let value = raw.iter().take(1024).copied().map(char::from).collect();
            fields.insert(key.to_owned(), value);
        }
    }
}

fn bounds(fields: &HashMap<String, String>) -> Result<&str> {
    let bounds = fields
        .get("HiResBoundingBox")
        .filter(|s| !s.is_empty())
        .or_else(|| fields.get("BoundingBox"))
        .ok_or("Missing EPS bounding box")?;
    Ok(bounds)
}

fn extent(bounds: &str) -> Result<[f64; 2]> {
    let values = bounds
        .split_ascii_whitespace()
        .map(str::parse::<f64>)
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|_| "Invalid EPS bounding box")?;
    let &[x, y, x1, y1] = values.as_slice() else {
        return Err("Invalid EPS bounding box".into());
    };
    let size = [x1 - x, y1 - y];
    if !size.iter().all(|&v| v > 0.0 && v <= 1e6) {
        return Err("Invalid EPS bounding box".into());
    }
    Ok(size)
}

pub(super) fn pdf(doc: &mut Drawing, render: &Render<'_>) -> Result<Vec<u8>> {
    if let Ok(info) = render.convert(&["/usr/bin/pdfinfo", "/input"], 32768) {
        for line in String::from_utf8_lossy(&info).lines() {
            if let Some((key, value)) = line.split_once(':')
                && matches!(
                    key,
                    "Title"
                        | "Creator"
                        | "Author"
                        | "Producer"
                        | "Page size"
                        | "Pages"
                        | "CreationDate"
                        | "ModDate"
                        | "Encrypted"
                        | "PDF version"
                )
            {
                doc.row(key, value.trim(), "", None);
            }
        }
    }
    render.convert(
        &[
            "/usr/bin/pdftocairo",
            "-png",
            "-singlefile",
            "-f",
            "1",
            "-l",
            "1",
            "-scale-to",
            &render.edge.to_string(),
            "/input",
            "-",
        ],
        MAX_PNG,
    )
}

pub(super) fn eps(render: &Render<'_>, [w, h]: [u32; 2]) -> Result<Vec<u8>> {
    // PostScript is executable. Keep the private filesystem, network namespace
    // and resource limits in addition to Ghostscript's file policy.
    render.convert(
        &[
            "/usr/bin/gs",
            "-q",
            "-dSAFER",
            "-dBATCH",
            "-dNOPAUSE",
            "-dLastPage=1",
            "-dEPSCrop",
            "-dEPSFitPage",
            "-dFIXEDMEDIA",
            "-dGraphicsAlphaBits=4",
            "-dTextAlphaBits=4",
            &format!("-g{w}x{h}"),
            "-sDEVICE=png16m",
            "-sstdout=%stderr",
            "-sOutputFile=%stdout",
            "-f",
            "/input",
        ],
        MAX_PNG,
    )
}
