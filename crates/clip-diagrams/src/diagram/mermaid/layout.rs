//! Measurements and disjoint edits of the native renderer’s own SVG.
use roxmltree::Node;
use std::ops::Range;

pub(super) type Edits = Vec<(Range<usize>, String)>;

pub(super) fn attr(edits: &mut Edits, node: Node<'_, '_>, key: &str, value: impl ToString) {
    if let Some(a) = node.attribute_node(key) {
        edits.push((
            a.range_value(),
            quick_xml::escape::escape(value.to_string()).into_owned(),
        ));
    }
}

pub(super) fn number(node: Node<'_, '_>, key: &str) -> Option<f64> {
    node.attribute(key)?
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
}

/// The portable Mermaid CSS stack falls through to the bundled Arial alias.
/// Use advances rather than character counts (e.g. "ill" vs. "WWW"). Allow
/// one em for glyphs supplied by the CJK/emoji fallback.
pub(super) fn ems(text: &str) -> f64 {
    use resvg::usvg::fontdb::{Family, Query};
    let fonts = super::super::default_fonts();
    let id = fonts.query(&Query {
        families: &[Family::SansSerif],
        ..Query::default()
    });
    id.and_then(|id| {
        fonts.with_face_data(id, |data, index| {
            let face = ttf_parser::Face::parse(data, index).ok()?;
            let units = face.units_per_em();
            let width = text
                .chars()
                .map(|c| {
                    face.glyph_index(c)
                        .and_then(|g| face.glyph_hor_advance(g))
                        .unwrap_or(units)
                })
                .map(f64::from)
                .sum::<f64>();
            Some(width / f64::from(units))
        })
    })
    .flatten()
    .unwrap_or_else(|| text.chars().count() as f64)
}
