//! Pure data operations shared with the chart and layout workspace.
//! Parsing and mutation of complete mxGraphModels stay with the caller.
pub use super::electrical::{Circuit, Symbol};
use super::*;
use std::io::Write;

/// A cached native style for repeated use during pan, zoom and drag.
#[derive(Default)]
pub struct CellStyle(Style);

fn rect([x, y, width, height]: [f64; 4]) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// A connector end may belong to a vertex or be a free point on the page.
pub struct Terminal<'a> {
    pub(super) vertex: Option<(Rect, &'a Style)>,
    pub(super) point: Option<(f64, f64)>,
}

impl Terminal<'_> {
    pub fn free(x: f64, y: f64) -> Self {
        Self {
            vertex: None,
            point: Some((x, y)),
        }
    }
}

impl CellStyle {
    pub fn parse(style: &str) -> Self {
        Self(Style::parse(style))
    }

    pub fn terminal(&self, bounds: [f64; 4]) -> Terminal<'_> {
        Terminal {
            vertex: Some((rect(bounds), &self.0)),
            point: None,
        }
    }

    /// Hit test in the upright frame. The linear part of this placement
    /// contains only flips and rotation, so its inverse is its transpose.
    pub fn contains(&self, bounds: [f64; 4], point: (f64, f64)) -> bool {
        let (area, [a, b, c, d, tx, ty]) = shape_placement(rect(bounds), &self.0);
        let (x, y) = (point.0 - tx, point.1 - ty);
        (area.x..=area.right()).contains(&(a * x + b * y))
            && (area.y..=area.bottom()).contains(&(c * x + d * y))
    }

    pub fn lifeline_height(&self, height: f64) -> f64 {
        lifeline_head(
            Rect {
                height,
                ..Rect::default()
            },
            &self.0,
        )
        .height
    }

    pub fn label_frame(&self, bounds: [f64; 4]) -> [f64; 4] {
        let bounds = label_bounds(rect(bounds), &self.0);
        [bounds.x, bounds.y, bounds.width, bounds.height]
    }

    pub fn route(
        &self,
        source: Terminal<'_>,
        target: Terminal<'_>,
        bends: &[(f64, f64)],
    ) -> Vec<(f64, f64)> {
        route_terminals(&self.0, source, target, bends)
    }

    /// Bounds are [left, top, width, height] in the caller's coordinates.
    pub fn circuit(&self, symbol: Circuit, bounds: [f64; 4]) -> Symbol {
        let (area, matrix) = shape_placement(rect(bounds), &self.0);
        symbol.draw(area, matrix)
    }

    /// Prepare the same symbol or embedded artwork used by the preview.
    /// The returned frame is relative to the cell's top-left corner.
    pub fn artwork(&self, size: [f64; 2]) -> Option<(String, [f64; 4])> {
        self.artwork_with_icons(size, |_| None)
    }

    /// Uses the same in-memory symbol catalog as full document rendering.
    pub fn artwork_with_icons(
        &self,
        size: [f64; 2],
        symbol: fn(&str) -> Option<String>,
    ) -> Option<(String, [f64; 4])> {
        let [width, height] = size;
        if !size.iter().all(|value| (1.0..=8_192.0).contains(value)) {
            return None;
        }
        let mut style = self.0.clone();
        let mut remaining = 32_768;
        style.bundle_icon(symbol, &mut remaining);
        let style = &style;
        let shape = style.get("shape").unwrap_or_default().to_ascii_lowercase();
        let image = style.get("image");
        if image.is_some_and(|image| !image.starts_with("data:") || image.len() > 32_768)
            || !(image.is_some()
                || matches!(shape.as_str(), "mxgraph.c4.person" | "mxgraph.c4.person2")
                || stencil::builtin(&shape).is_some())
        {
            return None;
        }
        let area = rect([0.0, 0.0, width, height]);
        let cell = Cell {
            id: "artwork".into(),
            style: style.clone(),
            ..Cell::default()
        };
        let (drawing, matrix) = shape_placement(area, style);
        let mut frame = Some(area);
        for x in [drawing.x, drawing.right()] {
            for y in [drawing.y, drawing.bottom()] {
                let (x, y) = crate::ir::transform_point(matrix, x, y);
                extend(&mut frame, rect([x, y, 0.0, 0.0]));
            }
        }
        let frame = frame?.grow(style.number("strokewidth", 1.0).clamp(0.0, 8.0) + 2.0);
        let mut page = Page::new(1, frame.width, frame.height, "drawio");
        let mut nodes = Vec::new();
        let mut warnings = Vec::new();
        draw_vertex(
            &cell,
            area,
            &mut nodes,
            &mut warnings,
            &mut None,
            &mut page.clips,
            &mut stencil::Library::default(),
        );
        if nodes.is_empty() || !warnings.is_empty() {
            return None;
        }
        page.nodes.push(Node::Group {
            id: "artwork".into(),
            nodes,
            transform: [1.0, 0.0, 0.0, 1.0, -frame.x, -frame.y],
            opacity: 1.0,
            clip_id: None,
            meta: SourceMeta::default(),
        });
        let mut svg = Vec::new();
        crate::svg::write_page(&page, &mut svg, crate::svg::SvgOptions::default()).ok()?;
        Some((
            String::from_utf8(svg).ok()?,
            [
                frame.x / width,
                frame.y / height,
                frame.right() / width,
                frame.bottom() / height,
            ],
        ))
    }
}

/// Return the same visible words and line breaks as an HTML cell in the renderer.
/// Tags and styles never appear as literal source text on the editing canvas.
pub fn display_label(html: &str) -> String {
    label::html_runs(html, &TextRun::default())
        .into_iter()
        .map(|run| run.text)
        .collect()
}

/// Expand a single diagram body, bounded before percent decoding.
pub fn decode_page(body: &[u8], limit: u64) -> Result<Vec<u8>> {
    let trimmed = body.trim_ascii();
    if trimmed.is_empty() {
        return Err(Error::InvalidInput("drawio diagram is empty".into()));
    }
    if trimmed.starts_with(b"<") {
        if trimmed.len() as u64 > limit {
            return Err(Error::LimitExceeded(
                "draw.io page exceeds the editing budget".into(),
            ));
        }
        return Ok(trimmed.to_vec());
    }
    let packed = base64::engine::general_purpose::STANDARD
        .decode(strip_whitespace(trimmed))
        .map_err(|error| {
            Error::InvalidInput(format!("drawio diagram is not valid base64: {error}"))
        })?;
    let mut inflated = Vec::new();
    // The editor stores the body as a raw DEFLATE stream with no zlib
    // header, so this has to be the headerless decoder.
    flate2::read::DeflateDecoder::new(packed.as_slice())
        .take(limit.saturating_add(1))
        .read_to_end(&mut inflated)
        .map_err(|error| {
            Error::InvalidInput(format!("drawio diagram is not deflate data: {error}"))
        })?;
    if inflated.len() as u64 > limit {
        return Err(Error::LimitExceeded(format!(
            "drawio diagram expands past {limit} bytes"
        )));
    }
    let text = String::from_utf8(inflated)
        .map_err(|error| Error::InvalidInput(format!("drawio diagram is not UTF-8: {error}")))?;
    // The editor URI-encodes the XML before compressing it. A body that
    // already starts with an element was written by a tool that skipped
    // that step, so decoding it again would corrupt literal percent signs.
    let decoded = if text.trim_start().starts_with('<') {
        text
    } else {
        percent_decode(&text)?
    };
    Ok(decoded.into_bytes())
}

/// Pack UTF-8 XML as encodeURIComponent, raw DEFLATE, then Base64. The
/// caller supplies a page budget and verifies the complete mxfile size.
pub fn encode_page(xml: &str, limit: usize) -> Result<String> {
    if xml.len() > limit {
        return Err(Error::LimitExceeded(
            "draw.io page exceeds the editing budget".into(),
        ));
    }
    let mut encoded = Vec::with_capacity(xml.len());
    const HEX: &[u8] = b"0123456789ABCDEF";
    for b in xml.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            encoded.push(b)
        } else {
            encoded.extend([b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]]);
        }
        if encoded.len() > limit {
            return Err(Error::LimitExceeded(
                "encoded draw.io page exceeds the editing budget".into(),
            ));
        }
    }
    let mut deflater =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    let packed = deflater
        .write_all(&encoded)
        .and_then(|_| deflater.finish())
        .map_err(|e| Error::InvalidInput(e.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(packed))
}

/// Parsed routing options for a local edge between two top-level vertices.
pub struct Orthogonal(Style);

impl Orthogonal {
    pub fn from_style(style: &str) -> Option<Self> {
        let parsed = Style::parse(style);
        uses_orthogonal(&parsed).then_some(Self(parsed))
    }

    /// Vertex bounds are [left, top, width, height] in diagram pixels.
    pub fn route(&self, from: [f64; 4], to: [f64; 4], via: &[(f64, f64)]) -> Vec<(f64, f64)> {
        let a = Some(rect(from));
        let b = Some(rect(to));
        let exit = endpoint(&self.0, a, "exit", None);
        let entry = endpoint(&self.0, b, "entry", None);
        orthogonal_route(a, b, exit.as_ref(), entry.as_ref(), None, None, via).unwrap_or_default()
    }
}
