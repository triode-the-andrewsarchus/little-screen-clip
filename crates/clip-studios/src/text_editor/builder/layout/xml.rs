//! Exact XML edits. Attribute insertion respects named/default namespaces.
//! Keep arbitrary attributes, extensions and element order in their source.
use super::*;
pub(super) type Span = Range<usize>;
pub(super) type Patch = (Span, String);
pub(super) type Coords = [Span; 2];

pub(super) fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn attr(n: Node, key: &str) -> Option<Span> {
    n.attribute_node(key).map(|a| a.range_value())
}

pub(super) fn child<'a, 'i>(n: Node<'a, 'i>, tag: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|v| v.has_tag_name(tag))
}

pub(super) fn start_end(s: &str, n: Node) -> usize {
    // Find the closing delimiter of the open tag even for '>' in quotes.
    let mut delimiter = None;
    let start = n.range().start;
    for (offset, b) in s[n.range()].bytes().enumerate() {
        match delimiter {
            Some(q) if b == q => delimiter = None,
            None if b == b'"' || b == b'\'' => delimiter = Some(b),
            None if b == b'>' => return start + offset,
            _ => {}
        }
    }
    unreachable!("roxmltree validated this element")
}

pub(super) fn end(s: &str, n: Node) -> Option<usize> {
    let range = n.range();
    (!s[range.clone()].ends_with("/>")).then(|| range.start + s[range].rfind("</").unwrap())
}

pub(super) fn element_name<'a>(s: &'a str, n: Node) -> &'a str {
    let name = &s[n.range().start + 1..n.range().end];
    name.split([' ', '\t', '\r', '\n', '/', '>'])
        .next()
        .unwrap()
}

#[derive(Clone)]
pub(super) enum Attribute {
    Value(Span),
    Html(Box<Self>),
    Missing(usize, String),
    Insert(Span, String, String),
}

impl Attribute {
    pub fn read(s: &str, n: Node, key: &str) -> Self {
        match attr(n, key) {
            Some(span) => Self::Value(span),
            None => Self::new(s, n, key.to_owned()),
        }
    }

    pub fn new(s: &str, n: Node, name: String) -> Self {
        let close = start_end(s, n);
        Self::Missing(close - usize::from(s.as_bytes()[close - 1] == b'/'), name)
    }

    pub fn put(&self, value: &str) -> Patch {
        let raw = escape(value);
        match self {
            Self::Html(inner) => inner.put(&raw),
            Self::Value(span) => (span.clone(), raw),
            Self::Insert(span, before, after) => (span.clone(), format!("{before}{raw}{after}")),
            Self::Missing(pos, key) => (*pos..*pos, format!(" {key}=\"{raw}\"")),
        }
    }
}

pub(super) struct Text {
    pub value: String,
    pub slot: Option<Attribute>,
}

impl Text {
    pub fn attribute(s: &str, n: Node, key: &str) -> Self {
        let value = n.attribute(key).unwrap_or_default().to_owned();
        Self {
            value,
            slot: Some(Attribute::read(s, n, key)),
        }
    }
}

pub(super) fn point(s: &str, spans: &Coords) -> Option<Pos2> {
    let value = |i: usize| {
        s[spans[i].clone()]
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.abs() <= 100_000.)
    };
    Some(pos2(value(0)?, value(1)?))
}

pub(super) fn coords(n: Node) -> Option<Coords> {
    Some([attr(n, "x")?, attr(n, "y")?])
}

pub(super) fn put_pair(changes: &mut Vec<Patch>, spans: &Coords, old: Pos2, next: Pos2) {
    for ((span, a), b) in spans.iter().zip([old.x, old.y]).zip([next.x, next.y]) {
        if (a - b).abs() > 0.0001 {
            changes.push((span.clone(), b.to_string()));
        }
    }
}

pub(super) struct Geometry {
    pub rect: Rect,
    origin: [Attribute; 2],
    dimensions: Coords,
}

impl Geometry {
    pub fn read(s: &str, n: Node, uml: bool) -> Option<Self> {
        let (origin, dimensions, at) = if uml {
            let [x, y, w, h] = uml_coordinates(n)?;
            let origin = [x, y];
            let pt = point(s, &origin)?;
            (origin.map(Attribute::Value), [w, h], pt)
        } else {
            let origin = ["x", "y"].map(|k| Attribute::read(s, n, k));
            let value = |k| {
                n.attribute(k)
                    .unwrap_or("0")
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.abs() <= 100_000.)
            };
            (
                origin,
                [attr(n, "width")?, attr(n, "height")?],
                pos2(value("x")?, value("y")?),
            )
        };
        let size = point(s, &dimensions)?.to_vec2();
        (size.x > 0. && size.y > 0.).then_some(Self {
            rect: Rect::from_min_size(at, size),
            origin,
            dimensions,
        })
    }

    pub fn change(&self, changes: &mut Vec<Patch>, next: Rect) {
        for (i, (old, new)) in [
            (self.rect.left(), next.left()),
            (self.rect.top(), next.top()),
        ]
        .into_iter()
        .enumerate()
        {
            if old != new {
                changes.push(self.origin[i].put(&new.to_string()));
            }
        }
        put_pair(
            changes,
            &self.dimensions,
            self.rect.size().to_pos2(),
            next.size().to_pos2(),
        );
    }
}

pub(super) fn inner(s: &str, node: Node) -> Option<Span> {
    let range = start_end(s, node) + 1..end(s, node)?;
    (!s[range.clone()].contains('<')).then_some(range)
}

pub(super) struct Container {
    pub span: Span,
    pub suffix: String,
}
impl Container {
    pub fn read(s: &str, n: Node) -> Self {
        if let Some(at) = end(s, n) {
            Self {
                span: at..at,
                suffix: String::new(),
            }
        } else {
            let last = n.range().end;
            Self {
                span: last - 2..last,
                suffix: format!("</{}>", element_name(s, n)),
            }
        }
    }

    pub fn append(&self, body: &str) -> Patch {
        let open = if self.span.is_empty() { "" } else { ">" };
        (self.span.clone(), format!("{open}{body}{}", self.suffix))
    }
}

fn uml_coordinates(n: Node) -> Option<[Span; 4]> {
    let text = |key| Some(child(n, key)?.first_child()?.range());
    Some([text("x")?, text("y")?, text("w")?, text("h")?])
}

// Keep new element and relation bounds inside the companion's integer limits.
pub(super) fn uml_bounds(s: &str, n: Node) -> bool {
    let Some(spans) = uml_coordinates(n) else {
        return false;
    };
    spans.into_iter().enumerate().all(|(i, r)| {
        let bounds = if i < 2 { -16384..=16384 } else { 1..=8192 };
        s[r].trim()
            .parse::<i32>()
            .is_ok_and(|v| bounds.contains(&v))
    })
}

/// UXF stores element positions in the saved grid, but relation offsets
/// stay on the default ten-unit grid across zoom levels.
pub(super) fn uml_grid(page: Node) -> Result<f32, String> {
    let Some(level) = child(page, "zoom_level") else {
        return Ok(10.);
    };
    level
        .text()
        .unwrap_or_default()
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|v| (1..=40).contains(v))
        .map(f32::from)
        .ok_or_else(|| "Use an integer UMLet zoom level from 1 through 40.".into())
}

/// Preserve compact XML inline. For a closing tag on its own line, infer
/// one level of indentation from the previous child, retaining local EOLs.
pub(super) fn element(s: &str, at: usize, tag: &str) -> String {
    let text = tag.trim();
    let Some((body, margin)) = s[..at].rsplit_once('\n') else {
        return text.to_owned();
    };
    if !margin.trim().is_empty() {
        return text.to_owned();
    }
    let extra = if s[at..].starts_with("</") {
        let prior = body.rsplit('\n').next().unwrap_or_default();
        let space = &prior[..prior.len() - prior.trim_start().len()];
        space
            .strip_prefix(margin)
            .filter(|v| !v.is_empty())
            .unwrap_or("  ")
    } else {
        ""
    };
    let nl = if body.ends_with('\r') { "\r\n" } else { "\n" };
    format!("{extra}{text}{nl}{margin}")
}
