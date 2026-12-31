//! A bounded subset of positioned UXF for passive file rows. Either all
//! elements are understood or the original document goes to UMLet unchanged.
//! The studio and exports always use UMLet, including its Swing font metrics.
mod paint;

use crate::diagram::{ImagePolicy, Painting, bounded_document, paint_svg};
use roxmltree::Node;
use std::fmt::Write;

pub(in crate::diagram) fn render(source: &str) -> Option<Painting> {
    let svg = drawing(source)?;
    let mut output = paint_svg(svg, true, ImagePolicy::Block, "Tinos").ok()?;
    output
        .meta
        .warnings
        .push("Positioned UMLet preview. Open for original label layout.".into());
    Some(output)
}

struct Element<'a> {
    kind: &'a str,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    panel: &'a str,
    points: &'a str,
}

fn fields<'a, 's, const N: usize>(
    parent: Node<'a, 's>,
    keys: [&str; N],
) -> Option<[Option<Node<'a, 's>>; N]> {
    let mut fields = [None; N];
    for child in parent.children().filter(Node::is_element) {
        let index = keys.iter().position(|key| child.has_tag_name(*key))?;
        if fields[index].replace(child).is_some() {
            return None;
        }
    }
    Some(fields)
}

fn text<'a>(node: Option<Node<'a, '_>>) -> Option<&'a str> {
    let Some(node) = node else { return Some("") };
    let mut children = node.children();
    match (children.next(), children.next()) {
        (None, None) => Some(""),
        (Some(child), None) if child.is_text() => child.text(),
        _ => None,
    }
}

fn number(node: Option<Node<'_, '_>>, min: i32, max: i32) -> Option<i32> {
    let value = text(node)?.trim().parse().ok()?;
    (min..=max).contains(&value).then_some(value)
}

impl<'a> Element<'a> {
    fn read(node: Node<'a, '_>) -> Option<Self> {
        let [id, bounds, panel, extra] = fields(
            node,
            [
                "id",
                "coordinates",
                "panel_attributes",
                "additional_attributes",
            ],
        )?;
        let [x, y, w, h] = fields(bounds?, ["x", "y", "w", "h"])?;
        Some(Self {
            kind: text(id)?,
            x: number(x, -16_384, 16_384)?,
            y: number(y, -16_384, 16_384)?,
            w: number(w, 1, 8192)?,
            h: number(h, 1, 8192)?,
            panel: text(panel)?,
            points: text(extra)?,
        })
    }
}

fn elements<'a>(source: &'a roxmltree::Document<'_>) -> Option<Vec<Element<'a>>> {
    let root = source.root_element();
    if !root.has_tag_name("diagram") {
        return None;
    }
    let mut elements = Vec::new();
    let mut zoom = false;
    let mut help = false;
    for node in root.children().filter(Node::is_element) {
        match node.tag_name().name() {
            "element" if elements.len() < 128 => elements.push(Element::read(node)?),
            "zoom_level" if !zoom && text(Some(node))?.trim() == "10" => zoom = true,
            "help_text" if !help && text(Some(node))?.trim().is_empty() => help = true,
            _ => return None,
        }
    }
    Some(elements)
}

fn drawing(source: &str) -> Option<String> {
    let doc = bounded_document(source, 8192).ok()?;
    let elements = elements(&doc)?;
    let x = elements.iter().map(|e| e.x).min()? - 20;
    let y = elements.iter().map(|e| e.y).min()? - 20;
    let width = elements.iter().map(|e| e.x + e.w).max()? - x + 20;
    let height = elements.iter().map(|e| e.y + e.h).max()? - y + 20;
    if width.max(height) > 16_384 || elements.iter().map(|e| e.panel.len()).sum::<usize>() > 8192 {
        return None;
    }
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="{x} {y} {width} {height}" font-size="14" font-family="Tinos">"#
    );
    // In UXF, earlier elements are in front. Connectors overlay the shapes.
    for relations in [false, true] {
        for (index, element) in elements.iter().enumerate().rev() {
            if (element.kind == "Relation") != relations {
                continue;
            }
            let Element { x, y, w, h, .. } = element;
            write!(svg, r#"<g transform="translate({x} {y})"><clipPath id="b{index}"><rect width="{w}" height="{h}"/></clipPath><g clip-path="url(#b{index})">"#).ok()?;
            paint::element(&mut svg, element)?;
            svg.push_str("</g></g>");
        }
    }
    svg.push_str("</svg>");
    Some(svg)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str =
        include_str!("../../../../../docs/examples/diagrams/umlet/class-relations.uxf");

    #[test]
    fn positioned_preview_preserves_envelope_labels_compartments_and_links() {
        let svg = drawing(SOURCE).unwrap();
        assert!(svg.contains("viewBox=\"20 20 660 320\""));
        for label in [
            "FileSource",
            "+read(): Bytes",
            "-geometry: Scene",
            "Reader",
            "stay locally editable.",
            "Inspect a diagram",
            "supplies",
            "1",
            "*",
        ] {
            assert!(svg.contains(&format!(">{label}</text>")), "{label}");
        }
        assert!(svg.contains("#e8f1ff"));
        assert!(svg.contains("10,20 150,20"));
        assert!(svg.contains("rotate(0)"));
        assert_eq!(svg.matches("<clipPath").count(), 6);
        let image = render(SOURCE).unwrap().encoded().unwrap();
        assert_eq!((image.width, image.height), (1320, 640));
        assert!(!image.svg.contains("<text"));
        assert!(image.svg.contains("<path"));
    }

    #[test]
    fn label_text_never_supplies_svg_or_urls() {
        let markup = SOURCE.replace("Reader", "&lt;script&gt;");
        let svg = drawing(&markup).unwrap();
        assert!(svg.contains("&lt;script&gt;"));
        assert!(!svg.contains("<script"));
        assert!(drawing(&SOURCE.replace("yellow", "url(#outside)")).is_none());
    }

    #[test]
    fn complex_or_invalid_panels_decline_the_whole_diagram() {
        for (needle, replacement) in [
            ("UMLActor", "UMLPackage"),
            ("UMLClass", "CustomElement"),
            ("bg=yellow", "lw=5"),
            ("bg=yellow", "_umletcode=bad"),
            ("Reader", "*Reader*"),
            ("Reader", "Reader<custom_code/>"),
            ("<x>40", "<x>20000"),
            ("<x>40", "<x>10</x><x>40"),
            ("<zoom_level>10", "<zoom_level>15"),
            ("<element>", "<element><custom_code/>"),
            ("150;20", "150;NaN"),
            ("150;20", "150;60"),
            ("150;20", "10;20"),
            ("lt=-", "lt=<<<<-"),
            ("lt=-", "lt=-\nlt=-"),
        ] {
            assert!(
                drawing(&SOURCE.replace(needle, replacement)).is_none(),
                "{replacement}"
            );
        }
        assert!(drawing("<diagram/>").is_none());
        assert!(
            drawing("<!DOCTYPE diagram [<!ENTITY x SYSTEM 'file:///none'>]><diagram>&x;</diagram>")
                .is_none()
        );
    }
}
