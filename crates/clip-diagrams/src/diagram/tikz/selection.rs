//! Keep source locations through the normal SVG outlining pass. Only
//! numeric positions survive. The TeX payload in the renderer's metadata
//! and accessible descriptions are never part of an editor identifier.
use std::ops::Range;

pub const PREFIX: &str = "graph-0-clip-tikz-";

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    Statement(Range<usize>),
    /// TeX (0,0) relative to the raw view box, and width, in PostScript points.
    Plane {
        zero: [f32; 2],
        width: f32,
    },
}

impl Mark {
    pub fn read(id: &str) -> Option<Self> {
        let mut fields = id.strip_prefix(PREFIX)?.split('_');
        // Both marks have exactly three numeric fields. The final one
        // disambiguates multiple drawable parts of a single statement.
        let (Some(kind), Some(a), Some(b), Some(c), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return None;
        };
        match kind {
            "plane" => Some(Self::Plane {
                zero: [a.parse().ok()?, b.parse().ok()?],
                width: c.parse().ok()?,
            }),
            "part" if c.bytes().all(|d| d.is_ascii_digit()) => {
                Some(Self::Statement(a.parse().ok()?..b.parse().ok()?))
            }
            _ => None,
        }
    }
}

// Tikra reports one-based Unicode line and column numbers, inclusive.
// Record both indices once per document, even for many parts on one line.
struct Positions {
    lines: Vec<usize>,
    bytes: Vec<usize>,
}
impl Positions {
    fn new(source: &str) -> Self {
        let mut lines = vec![0];
        let body = source.trim_start_matches('\u{feff}');
        let base = source.len() - body.len();
        let mut bytes = vec![];
        for (at, c) in body.char_indices() {
            bytes.push(base + at);
            if c == '\n' {
                lines.push(bytes.len());
            }
        }
        bytes.push(source.len());
        Self { lines, bytes }
    }

    fn at(&self, place: &str, end: bool) -> Option<usize> {
        let (line, col) = place.split_once(':')?;
        let line = line.parse::<usize>().ok()?.checked_sub(1)?;
        let column = col.parse::<usize>().ok()?.checked_sub(1)?;
        let index = self
            .lines
            .get(line)?
            .checked_add(column)?
            .checked_add(usize::from(end))?;
        self.bytes.get(index).copied()
    }

    fn range(&self, part: roxmltree::Node<'_, '_>) -> Option<Range<usize>> {
        let value = part.descendants().find_map(|n| n.attribute("data-src"))?;
        let (start, end) = value.split_once('-')?;
        let span = self.at(start, false)?..self.at(end, true)?;
        (!span.is_empty()).then_some(span)
    }
}

pub(super) fn annotate(output: &tikra::Output, source: &str) -> Result<String, String> {
    let svg = &output.svg;
    let document = super::super::svg_document(svg)?;
    let root = document.root_element();
    let Some(view_box) = super::super::svg_viewbox(root)? else {
        return Ok(svg.clone());
    };
    let origin = (
        output.origin.0 as f32 - view_box.x(),
        output.origin.1 as f32 - view_box.y(),
    );
    let positions = Positions::new(source);
    let mut result = String::with_capacity(svg.len());
    let mut cursor = 0;
    let parts = root
        .descendants()
        .filter(|n| n.has_tag_name("g") && n.has_attribute("data-part"));
    for (i, group) in parts.take(4096).enumerate() {
        let Some(span) = positions.range(group) else {
            continue;
        };
        let at = group.range().start + 2; // just past <g
        result.push_str(&svg[cursor..at]);
        result.push_str(&format!(
            r#" id="clip-tikz-part_{}_{}_{i}""#,
            span.start, span.end
        ));
        cursor = at;
    }
    result.push_str(&svg[cursor..]);
    let open = result.find('>').ok_or("Missing TikZ SVG root")? + 1;
    let close = result.rfind("</svg>").ok_or("Missing TikZ SVG end")?;
    result.insert_str(close, "</g>");
    result.insert_str(
        open,
        &format!(
            r#"<g id="clip-tikz-plane_{}_{}_{}">"#,
            origin.0,
            origin.1,
            view_box.width()
        ),
    );
    Ok(result)
}
