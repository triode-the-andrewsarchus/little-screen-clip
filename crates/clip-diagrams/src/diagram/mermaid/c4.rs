//! C4's native SVG places relation text at the endpoints' midpoint, even
//! when a card or a nested boundary heading occupies that position. Use the
//! actual outlines and original markers to route the complete set together.
mod route;

use super::super::{ImagePolicy, default_fonts, engine_document, parse_svg};
use super::{
    layout::{Edits, attr, ems, number},
    source::{self, Model, families::c4::C4Relation},
};
use route::{Card, Plan, Route};
use roxmltree::Node;
use std::{collections::HashMap, fmt::Write};
use tiny_skia::{Point, Rect};

fn card(tree: &resvg::usvg::Tree, node: Node<'_, '_>) -> Option<Card> {
    let local = tree.node_by_id(node.attribute("id")?)?.bounding_box()?;
    let offset = node
        .parent()?
        .attribute("transform")?
        .parse::<svgtypes::Transform>()
        .ok()?;
    let (x, y) = (offset.e as f32, offset.f as f32);
    let bounds = Rect::from_xywh(local.x() + x, local.y() + y, local.width(), local.height())?;
    let side_y = if let Some(body) = node
        .first_element_child()?
        .first_element_child()
        .filter(|r| r.has_tag_name("rect"))
    {
        y + number(body, "y")? as f32 + number(body, "height")? as f32 / 2.
    } else {
        y
    };
    Some(Card { bounds, side_y })
}

fn font_size(n: Node<'_, '_>) -> Option<f32> {
    n.attribute("style")?
        .split(';')
        .find_map(|s| s.trim().strip_prefix("font-size:"))?
        .trim()
        .strip_suffix("px")?
        .parse()
        .ok()
}

fn caption_width(line: Node<'_, '_>) -> f32 {
    let caption = line
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .collect::<String>();
    (ems(&caption) as f32 * font_size(line).unwrap_or(16.) * 1.1).ceil() + 12.
}

fn boundary(plan: &mut Plan, rect: Node<'_, '_>) -> Option<()> {
    let x = number(rect, "x")? as f32;
    let y = number(rect, "y")? as f32;
    let w = number(rect, "width")? as f32;
    let h = number(rect, "height")? as f32;
    for top in [y, y + h] {
        plan.borders.push(Rect::from_xywh(x, top - 1., w, 2.)?);
    }
    for side in [x, x + w] {
        plan.borders.push(Rect::from_xywh(side - 1., y, 2., h)?);
    }
    for line in rect.parent()?.children().filter(|n| n.has_tag_name("text")) {
        let w = caption_width(line);
        let x = number(line, "x")? as f32;
        let y = number(line, "y")? as f32;
        plan.obstacles
            .push(Rect::from_xywh(x - w / 2., y - 12., w, 26.)?);
    }
    Some(())
}

fn arrow(old: Node<'_, '_>, route: &Route) -> String {
    let mut path = String::from("<path fill=\"none\" d=\"M");
    for p in &route.points {
        write!(path, "{:.2} {:.2} ", p.x, p.y).unwrap();
    }
    path.push('"');
    for key in [
        "marker-start",
        "marker-end",
        "stroke",
        "stroke-width",
        "stroke-dasharray",
        "style",
    ] {
        if let Some(value) = old.attribute(key) {
            write!(path, r#" {key}="{}""#, quick_xml::escape::escape(value)).unwrap();
        }
    }
    path.push_str("/>");
    path
}

fn connect(
    plan: &mut Plan,
    from: Card,
    to: Card,
    nodes: &[Node<'_, '_>],
    edits: &mut Edits,
) -> Option<()> {
    let (line, labels) = nodes.split_first()?;
    let w = labels.iter().copied().map(caption_width).fold(0., f32::max);
    let step = labels
        .iter()
        .copied()
        .filter_map(font_size)
        .fold(12., f32::max)
        + 5.;
    let h = labels.len() as f32 * step;
    let route = plan.connect(from, to, Point::from_xy(w, h))?;
    let mut path = arrow(*line, &route);
    if !labels.is_empty() {
        let rect = route.caption;
        write!(
            path,
            r#"<rect x="{}" y="{}" width="{w}" height="{h}" rx="3" fill="white"/>"#,
            rect.x(),
            rect.y()
        )
        .unwrap();
        for (i, &label) in labels.iter().enumerate() {
            attr(edits, label, "x", rect.x() + w / 2.);
            attr(edits, label, "y", rect.y() + step * (i as f32 + 0.5));
        }
    }
    edits.push((line.range(), path));
    Some(())
}

fn is_line(n: &Node<'_, '_>) -> bool {
    n.has_tag_name("line") || n.has_tag_name("path")
}

struct Scene<'a, 'input> {
    plan: Plan,
    nodes: HashMap<&'a str, Card>,
    edges: Vec<Node<'a, 'input>>,
}

fn scene<'a, 'input>(
    doc: &'a roxmltree::Document<'input>,
    tree: &resvg::usvg::Tree,
) -> Option<Scene<'a, 'input>> {
    let root = doc.root_element();
    let mut plan = Plan::default();
    let mut nodes = HashMap::new();
    let mut edges = Vec::new();
    for group in root.children().filter(|g| g.has_tag_name("g")) {
        let Some(first) = group.first_element_child() else {
            continue;
        };
        if first.has_tag_name("rect") {
            boundary(&mut plan, first)?;
        } else if is_line(&first) {
            edges.extend(group.children().filter(|c| c.is_element()));
        } else if let Some(id) = first
            .attribute("id")
            .and_then(|v| v.strip_prefix("merman-"))
        {
            let card = card(tree, first)?;
            plan.obstacles.push(card.bounds.inset(3., 3.)?);
            nodes.insert(id, card);
        }
    }
    Some(Scene { plan, nodes, edges })
}

fn automatic_relations(source: &str) -> Option<Vec<C4Relation>> {
    let Model::C4(model) = source::read(source).ok()? else {
        return None;
    };
    // Bound candidate work. User-specified label offsets take precedence.
    if !(2..=64).contains(&model.rels.len())
        || model.shapes.len() > 64
        || model.boundaries.len() > 64
        || model
            .rels
            .iter()
            .any(|r| r.offset_x.is_some() || r.offset_y.is_some() || r.from_alias == r.to_alias)
    {
        return None;
    }
    Some(model.rels)
}

fn arrange(source: &str, svg: &str) -> Option<Edits> {
    let relations = automatic_relations(source)?;
    let doc = engine_document(svg).ok()?;
    let (tree, _) = parse_svg(svg, default_fonts(), "Noto Sans CJK JP", ImagePolicy::Block).ok()?;
    let Scene {
        mut plan,
        nodes,
        edges,
    } = scene(&doc, &tree)?;
    let mut edits = Vec::new();
    let groups = edges.chunk_by(|_, n| !is_line(n));
    if groups.clone().count() != relations.len() {
        return None;
    }
    let mut jobs = Vec::new();
    for (link, chunk) in relations.iter().zip(groups) {
        let from = *nodes.get(link.from_alias.as_str())?;
        let to = *nodes.get(link.to_alias.as_str())?;
        let length = (to.bounds.x() - from.bounds.x()).hypot(to.side_y - from.side_y);
        jobs.push((length, from, to, chunk));
    }
    // Route long hops first, while both sides of the intervening cards are free.
    jobs.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, from, to, chunk) in jobs {
        connect(&mut plan, from, to, chunk, &mut edits)?;
    }
    Some(edits)
}

pub(super) fn fit(source: &str, svg: &mut String) -> Result<(), String> {
    if let Some(edits) = arrange(source, svg) {
        *svg = little_clip_core::diagram::apply_edits(svg, edits)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn context_reuses_the_authored_markers_and_routes_clear_of_other_people() {
        // Reduced from the banking context in mermaid-js/mermaid, packages/examples/src/examples/c4.ts.
        let source = r#"C4Context
    Enterprise_Boundary(b0, "BankBoundary0") {
        Person(customerA, "Banking Customer A")
        Person(customerB, "Banking Customer B")
        Person_Ext(customerC, "Banking Customer C")
        Person_Ext(customerD, "Banking Customer D")
        System(SystemAA, "Internet Banking System")
        Enterprise_Boundary(b1, "BankBoundary") {
            SystemDb_Ext(SystemE, "Mainframe Banking System")
            System_Ext(SystemC, "E-mail system")
        }
    }
    BiRel(customerA, SystemAA, "Uses")
    BiRel(SystemAA, SystemE, "Uses")
    Rel(SystemAA, SystemC, "Sends e-mails", "SMTP")
    Rel(SystemC, customerA, "Sends e-mails to")"#;
        let raw = super::super::native(source, "C4Context", &mut Vec::new()).unwrap();
        let mut routed = raw.clone();
        fit(source, &mut routed).unwrap();
        assert_ne!(raw, routed);
        let doc = engine_document(&routed).unwrap();
        let edges = doc
            .descendants()
            .filter(|n| n.has_tag_name("path") && n.has_attribute("marker-end"))
            .collect::<Vec<_>>();
        assert_eq!(edges.len(), 4);
        assert_eq!(
            edges
                .iter()
                .filter(|n| n.has_attribute("marker-start"))
                .count(),
            2
        );
        assert!(routed.contains("Sends e-mails to"));
        assert!(routed.contains("[SMTP]"));
        let (tree, _) = parse_svg(
            &raw,
            default_fonts(),
            "Noto Sans CJK JP",
            ImagePolicy::Block,
        )
        .unwrap();
        let raw_doc = engine_document(&raw).unwrap();
        let customer = scene(&raw_doc, &tree).unwrap().nodes["customerC"].bounds;
        let coords = edges[0]
            .attribute("d")
            .unwrap()
            .trim_start_matches('M')
            .split_whitespace()
            .map(|n| n.parse::<f32>().unwrap())
            .collect::<Vec<_>>();
        assert!(coords.len() >= 8);
        let x = coords[2];
        assert!(x < customer.left() || x > customer.right());
    }
}
