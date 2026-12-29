//! Paint fractional widths on the native connection paths in both exports.
use base64::{Engine as _, engine::general_purpose::URL_SAFE};
use d2_rs_core::{Graph, edge_abs_id};
use std::{borrow::Cow, collections::BTreeMap};

pub(super) fn widths(graph: &Graph) -> BTreeMap<String, f64> {
    graph
        .edges()
        .filter_map(|(id, _)| {
            let width = graph.edge_style(id).stroke_width?.parse::<f64>().ok()?;
            if width.fract() == 0.0 || !(0.0..=15.0).contains(&width) {
                return None;
            }
            Some((edge_abs_id(graph, id)?, width))
        })
        .collect()
}

pub(super) fn paint_svg(svg: &mut String, widths: &BTreeMap<String, f64>) -> Result<(), String> {
    if widths.is_empty() {
        return Ok(());
    }
    let by_group: BTreeMap<_, _> = widths
        .iter()
        .map(|(id, &width)| (encoded_group(id), width))
        .collect();
    let document = super::super::engine_document(svg)?;
    let mut edits = document
        .descendants()
        .filter_map(|node| {
            if !node.has_tag_name("path")
                || !node
                    .attribute("class")?
                    .split_ascii_whitespace()
                    .any(|class| class == "connection")
            {
                return None;
            }
            let group = node.ancestors().skip(1).find_map(|parent| {
                let key = parent.attribute("class")?.split_ascii_whitespace().next()?;
                by_group.get(key).copied()
            })?;
            let style = node.attribute_node("style")?;
            Some((style.range_value(), fractional_css(style.value(), group)))
        })
        .collect::<Vec<_>>();
    edits.sort_by_key(|(range, _)| range.start);
    for (range, replacement) in edits.into_iter().rev() {
        svg.replace_range(range, &replacement);
    }
    Ok(())
}

pub(super) fn encoded_group(id: &str) -> String {
    let escaped = quick_xml::escape::escape(id);
    URL_SAFE.encode(escaped.as_bytes())
}

fn fractional_css(style: &str, width: f64) -> String {
    // Dash length is width-dependent in native D2. Recover its dimensionless
    // input from the emitted dash length and use the shared D2 dash formula.
    let rounded = width.round().max(1.0);
    style
        .split(';')
        .map(|part| {
            let Some((name, value)) = part.split_once(':') else {
                return Cow::Borrowed(part);
            };
            match name {
                "stroke-width" => Cow::Owned(format!("{name}:{width}")),
                "stroke-dasharray" => {
                    let Some(dash) = value
                        .split(|c: char| c == ',' || c.is_ascii_whitespace())
                        .find(|value| !value.is_empty())
                        .and_then(|value| value.parse::<f64>().ok())
                    else {
                        return Cow::Borrowed(part);
                    };
                    let (dash, gap) =
                        d2_rs_scenebuild::connection_dash_attributes(width, dash / rounded);
                    Cow::Owned(format!("{name}:{dash},{gap}"))
                }
                _ => Cow::Borrowed(part),
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}
