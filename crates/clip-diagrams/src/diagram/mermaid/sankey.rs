//! Keep the native flow proportions and connectivity. When text would run
//! through adjacent bars, put terminal labels outside and give each interior
//! column its own gutter. Scale the geometry, never the text.
use super::layout::{Edits, attr, ems, number};
use roxmltree::Node;

struct Label<'a, 'input> {
    node: Node<'a, 'input>,
    left: f64,
    bar: f64,
    y: f64,
    width: f64,
}

fn dimensions(labels: &[Label<'_, '_>], font: f64) -> Option<(f64, f64)> {
    let (first, last) = (labels.first()?.left, labels.last()?.left);
    let mut sx = 1_f64;
    let mut sy = 1_f64;
    let mut crowded = false;
    let mut column = labels;
    while let Some(top) = column.first() {
        let (current, rest) = column.split_at(column.partition_point(|c| c.left == top.left));
        for pair in current.windows(2) {
            let step = pair[1].y - pair[0].y;
            if step <= 0. {
                return None;
            }
            sy = sy.max(1.5 * font / step);
        }
        if let Some(next) = rest.first() {
            let gap = next.left - top.left - top.bar;
            if gap <= 0. {
                return None;
            }
            let widest = current.iter().map(|c| c.width).fold(0., f64::max);
            crowded |= widest + 10. > gap;
            if top.left != first {
                sx = sx.max((widest + font * 1.6) / gap);
            }
            if next.left == last {
                crowded |= rest.iter().any(|c| c.width + 10. > gap);
            }
        }
        column = rest;
    }
    if !crowded && sy <= 1. {
        return None;
    }
    // Avoid turning pathological labels into an unbounded viewport.
    Some((sx.min(5.), sy.min(4.)))
}

fn measure<'a, 'input>(
    nodes: Node<'a, 'input>,
    names: Node<'a, 'input>,
    font: f64,
) -> Option<Vec<Label<'a, 'input>>> {
    let texts = names.children().filter(|n| n.has_tag_name("text"));
    let bars = nodes
        .children()
        .filter(|n| n.attribute("class") == Some("node"));
    // Outlined native labels already have their own placement and halo.
    if texts.clone().count() != bars.clone().count() {
        return None;
    }
    let mut labels = Vec::new();
    for (node, bar) in texts.zip(bars) {
        labels.push(Label {
            node,
            left: number(bar, "x")?,
            bar: number(bar.first_element_child()?, "width")?,
            y: number(node, "y")?,
            width: ems(node.text()?) * font * 1.06,
        });
    }
    labels.sort_by(|a, b| a.left.total_cmp(&b.left).then(a.y.total_cmp(&b.y)));
    Some(labels)
}

fn arrange(doc: &roxmltree::Document<'_>, edits: &mut Edits) -> Option<()> {
    let group = |class| {
        doc.root_element()
            .children()
            .find(|c| c.attribute("class") == Some(class))
    };
    let nodes = group("nodes")?;
    let names = group("node-labels")?;
    let links = group("links")?;
    let font = number(names, "font-size")?;
    let labels = measure(nodes, names, font)?;
    let (sx, sy) = dimensions(&labels, font)?;
    let first = labels.first()?.left;
    // Stack ribbons below the bars and labels, including palettes which
    // already paint the links first. The original IDs keep gradients local.
    let input = doc.input_text();
    let geometry = format!(
        r#"<g transform="scale({sx} {sy})">{}{}</g>"#,
        &input[links.range()],
        &input[nodes.range()]
    );
    let range = names.range();
    let halo = r##"<g stroke="#ffffff" stroke-width="3.5" stroke-linejoin="round" paint-order="stroke fill">"##;
    edits.push((range.start..range.start, halo.into()));
    edits.push((range.end..range.end, "</g>".into()));
    edits.push((nodes.range(), geometry));
    edits.push((links.range(), String::new()));
    for l in labels {
        let outside = l.left == first;
        let x = if outside {
            l.left * sx - 7.
        } else {
            (l.left + l.bar) * sx + 7.
        };
        attr(edits, l.node, "x", x);
        attr(edits, l.node, "y", l.y * sy);
        attr(
            edits,
            l.node,
            "text-anchor",
            if outside { "end" } else { "start" },
        );
    }
    Some(())
}

pub(super) fn fit(svg: &str) -> Result<String, String> {
    let doc = super::super::engine_document(svg)?;
    let mut edits = Vec::new();
    arrange(&doc, &mut edits);
    little_clip_core::diagram::apply_edits(svg, edits)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dense_node_labels_clear_bars_and_stay_above_the_ribbons() {
        let raw = r#"<svg><g class="nodes"><g class="node" x="0"><rect width="10"/></g><g class="node" x="75"><rect width="10"/></g><g class="node" x="150"><rect width="10"/></g></g><g class="node-labels" font-size="14"><text x="16" y="10" text-anchor="start">Suppliers</text><text x="91" y="10" text-anchor="start">Thermal generation</text><text x="144" y="10" text-anchor="end">Output</text></g><g class="links"><path/></g></svg>"#;
        let svg = super::fit(raw).unwrap();
        let doc = roxmltree::Document::parse(&svg).unwrap();
        let labels = doc
            .descendants()
            .filter(|n| n.has_tag_name("text"))
            .collect::<Vec<_>>();
        assert_eq!(labels[0].attribute("text-anchor"), Some("end"));
        assert!(
            super::number(labels[2], "x").unwrap() - super::number(labels[1], "x").unwrap() > 130.
        );
        assert!(svg.find("links").unwrap() < svg.find("node-labels").unwrap());
    }
}
