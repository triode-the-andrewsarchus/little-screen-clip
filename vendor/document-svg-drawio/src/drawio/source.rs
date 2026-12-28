//! Pure data operations shared with the chart and layout workspace.
//! Parsing and mutation of complete mxGraphModels stay with the caller.
use super::*;
use std::io::Write;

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
        let rect = |[x, y, width, height]: [f64; 4]| {
            Some(Rect {
                x,
                y,
                width,
                height,
            })
        };
        let a = rect(from);
        let b = rect(to);
        let exit = endpoint(&self.0, a, "exit");
        let entry = endpoint(&self.0, b, "entry");
        orthogonal_route(a, b, exit.as_ref(), entry.as_ref(), None, None, via).unwrap_or_default()
    }
}
