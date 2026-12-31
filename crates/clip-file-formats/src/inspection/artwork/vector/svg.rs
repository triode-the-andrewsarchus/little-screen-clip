//! Converters emit an intermediate SVG. Only the isolated rasterizer parses
//! that document. The inspection reads a small sample of literal colors.
use super::{Drawing, File, MAX_PNG, Render, Result, sandbox};
use crate::inspection::artwork::Element;
use regex::bytes::Regex;
use std::{
    io::{Seek, Write},
    sync::LazyLock,
};

const SVG_LIMIT: usize = 32 << 20;

pub(super) fn convert(doc: &mut Drawing, render: &Render<'_>, ext: &str) -> Result<Vec<u8>> {
    if ext == "cdr"
        && let Ok(xhtml) = render.convert(&["/usr/bin/cdr2xhtml", "/input"], SVG_LIMIT)
        && let Some(svg) = single_drawing(&xhtml)
        && let Ok(png) = rasterize(render, svg)
        && png.starts_with(b"\x89PNG\r\n\x1a\n")
    {
        swatches(doc, svg);
        return Ok(png);
    }
    // Inkscape handles ambiguous or unsupported CorelDRAW exports as well
    // as the metafiles. Its extension-based filters need a private filename.
    let name = format!("/tmp/input.{ext}");
    let request = sandbox::input(render.file)?.args(["--symlink", "/input", &name]);
    let svg = render.run(
        request,
        &[
            "/usr/bin/inkscape",
            &name,
            "--export-plain-svg",
            "--export-filename=-",
        ],
        SVG_LIMIT,
    )?;
    let png = rasterize(render, &svg)?;
    swatches(doc, &svg);
    Ok(png)
}

// libcdr wraps each page in a separate namespaced SVG. Only fast-path a
// single, complete drawing. Don't rewrite links or trust the surrounding HTML.
fn single_drawing(xhtml: &[u8]) -> Option<&[u8]> {
    let doc = std::str::from_utf8(xhtml).ok()?;
    let root = &doc[doc.find("<svg:svg")?..];
    if !root.as_bytes().get("<svg:svg".len())?.is_ascii_whitespace() {
        return None;
    }
    let (drawing, rest) = root.split_once("</svg:svg>")?;
    if rest.contains("<svg:svg") || drawing[1..].contains("<svg:svg") {
        return None;
    }
    Some(&root.as_bytes()[..drawing.len() + "</svg:svg>".len()])
}

fn rasterize(render: &Render<'_>, svg: &[u8]) -> Result<Vec<u8>> {
    // Copy the bounded bytes into a private tmpfs file through a descriptor.
    // No drawing-controlled path or reference is opened by the application.
    let mut source = File::from(
        rustix::fs::memfd_create("drawing.svg", rustix::fs::MemfdFlags::CLOEXEC)
            .map_err(|e| e.to_string())?,
    );
    source
        .write_all(svg)
        .and_then(|_| source.rewind())
        .map_err(|e| e.to_string())?;
    let (request, fd) = sandbox::request(true)
        .inherit_handle(&source)
        .map_err(|e| e.to_string())?;
    let request = request
        .arg("--file")
        .arg(fd.to_string())
        .arg("/tmp/design.svg");
    let edge = render.edge.to_string();
    render.run(
        request,
        &[
            "/usr/bin/rsvg-convert",
            "--keep-aspect-ratio",
            "-w",
            &edge,
            "-h",
            &edge,
            "/tmp/design.svg",
        ],
        MAX_PNG,
    )
}

fn swatches(doc: &mut Drawing, svg: &[u8]) {
    static COLORS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r##"(?-u)(?:fill|stroke)[:=][ "]*#([a-fA-F0-9]{6})\b"##).unwrap()
    });
    let colors = COLORS
        .captures_iter(&svg[..svg.len().min(1 << 20)])
        .filter_map(|hit| {
            let value = u32::from_str_radix(std::str::from_utf8(&hit[1]).ok()?, 16).ok()?;
            let [_, r, g, b] = value.to_be_bytes();
            Some([r, g, b])
        });
    palette(doc, colors);
}

pub(super) fn palette(doc: &mut Drawing, colors: impl Iterator<Item = [u8; 3]>) {
    let mut seen = std::collections::HashSet::new();
    for rgb @ [r, g, b] in colors {
        if seen.insert(rgb) {
            doc.element(
                format!("#{r:02X}{g:02X}{b:02X}"),
                "Swatch",
                format!("{rgb:?}"),
                Element {
                    sheet: None,
                    bounds: None,
                    color: Some(rgb),
                },
            );
            if seen.len() == 24 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_one_complete_libcdr_drawing_can_bypass_the_general_importer() {
        let page = "<svg:svg width=\"1\"></svg:svg>";
        assert_eq!(
            single_drawing(format!("<body>{page}</body>").as_bytes()),
            Some(page.as_bytes())
        );
        assert!(single_drawing(format!("{page}{page}").as_bytes()).is_none());
        assert!(single_drawing(b"<svg:svg width=\"1\">").is_none());
    }
}
