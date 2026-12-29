//! D2 renders its labels, including Math and Markdown, directly to a raster.
//! For hit testing keep just the engine's outer shapes, paths and cell bounds.
//! This worker-side projection is never painted, exported or trusted as source.
use crate::diagram::{self, retained};
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use roxmltree::Node;
use std::{collections::HashSet, fmt::Write as _};

/// An editor resolves these opaque keys against its own source index.
/// Shape names include their scope. Fields use the visible column name.
pub enum Target<'a> {
    Shape(&'a str),
    Row(&'a str, &'a str),
    Link(&'a str),
}

impl Target<'_> {
    pub fn key(&self) -> String {
        let encoded = |s: &str| URL_SAFE_NO_PAD.encode(s);
        match self {
            Self::Shape(id) => format!("d2-clip-node_{}", encoded(id)),
            Self::Link(id) => format!("d2-clip-edge_{}", encoded(id)),
            Self::Row(id, row) => format!("d2-clip-row_{}.{}", encoded(id), encoded(row)),
        }
    }
}

/// Generate lookup names with the D2 identity rules. Never compile a graph,
/// resolve a reference or lay it out here. Parents must precede children.
#[derive(Default)]
pub struct Names {
    graph: d2_rs_core::Graph,
    nodes: Vec<d2_rs_core::NodeId>,
}

impl Names {
    /// Register one literal object and return its canonical, absolute ID.
    pub fn object(&mut self, key: &str, parent: Option<usize>) -> Option<&str> {
        use d2_rs_core::{Node, Size, ast};
        let part = ast::raw_string_box(key, true);
        let spelling = d2_rs_language::format::format_key_path(&[part]);
        let local = String::from_utf8(spelling).ok()?;
        let (name, owner) = match parent {
            Some(i) => {
                let id = *self.nodes.get(i)?;
                (
                    format!("{}.{local}", self.graph.node(id)?.external_id),
                    Some(id),
                )
            }
            None => (local, None),
        };
        let mut node = Node::new(name, Size::default());
        node.parent = owner;
        let id = self.graph.add_node(node);
        self.nodes.push(id);
        Some(&self.graph.node(id)?.external_id)
    }

    /// Register one segment in authored left-to-right order. The engine
    /// counts reversed duplicates and collapsed field endpoints together.
    pub fn edge(&mut self, left: usize, right: usize, operator: &str) -> Option<String> {
        use d2_rs_core::{Edge, EdgeArrows};
        let id = self.graph.add_edge(Edge {
            source: *self.nodes.get(left)?,
            target: *self.nodes.get(right)?,
        });
        self.graph.set_edge_arrows(
            id,
            EdgeArrows {
                source: operator.starts_with('<'),
                target: operator.ends_with('>'),
            },
        );
        d2_rs_core::edge_abs_id(&self.graph, id)
    }
}

/// Make a bounded, geometry-only tree for the matching native raster.
///
/// # Errors
///
/// Ambiguous groups, invalid viewport data and unsupported exports have no
/// targets. Clients can still paint the raster and use a schematic editor.
pub fn artwork(svg: &str) -> Result<retained::Svg, String> {
    let doc = diagram::svg_document(svg)?;
    let root = doc.root_element();
    let plane = root
        .children()
        .find(|n| n.has_tag_name("svg") && has(*n, "d2-svg"))
        .filter(|_| root.has_tag_name("svg") && root.has_attribute("data-d2-version"))
        .ok_or("Expected native D2 artwork.")?;
    let mut sheet = Sheet::new(root, plane)?;
    for child in plane.children() {
        if child.has_tag_name("g") {
            sheet.group(child)?;
        } else if child.has_tag_name("a") && !child.has_attribute("transform") {
            for group in child.children().filter(|g| g.has_tag_name("g")) {
                sheet.group(group)?;
            }
        }
    }
    sheet.svg.push_str("</svg>");
    retained::prepare_preview(&sheet.svg)
}

fn has(n: Node<'_, '_>, class: &str) -> bool {
    n.attribute("class")
        .is_some_and(|s| s.split_ascii_whitespace().any(|c| c == class))
}

// d2svg puts its escaped, URL-safe absolute ID first, before any user classes.
// Read only that slot. Never copy arbitrary IDs, links, CSS or markup.
fn name(n: Node<'_, '_>) -> Option<String> {
    let attr = n.attribute("class")?.split_ascii_whitespace().next()?;
    if attr.len() > 4096 || n.has_attribute("transform") {
        return None;
    }
    let raw = String::from_utf8(URL_SAFE.decode(attr).ok()?).ok()?;
    let decoded = quick_xml::escape::unescape(&raw).ok()?;
    (!decoded.is_empty()).then(|| decoded.into_owned())
}

// Ordinary D2 edges share a page mask. The cutouts cover the captions
// without changing the routed path. Match one unambiguous cutout to the
// displayed text baseline, never an arbitrary child group or supplied ID.
struct Captions {
    mask: String,
    boxes: Vec<resvg::usvg::Rect>,
}

impl Captions {
    fn read(plane: Node<'_, '_>) -> Option<Self> {
        let mask = plane.children().find(|n| n.has_tag_name("mask"))?;
        let id = mask.attribute("id")?;
        if id.len() > 128 || !id.starts_with("d2-") || mask.has_attribute("transform") {
            return None;
        }
        let mut boxes = Vec::new();
        for r in mask
            .children()
            .filter(|n| n.has_tag_name("rect") && n.attribute("fill") == Some("black"))
        {
            if boxes.len() >= 1024 {
                return None;
            }
            boxes.push(rectangle(r)?);
        }
        Some(Self {
            mask: format!("url(#{id})"),
            boxes,
        })
    }

    fn caption(&self, group: Node<'_, '_>, path: Node<'_, '_>) -> Option<resvg::usvg::Rect> {
        if path.attribute("mask")? != self.mask {
            return None;
        }
        let text = group
            .children()
            .find(|n| n.has_tag_name("text") && !n.has_attribute("transform"))?;
        let (x, y) = (number(text, "x")?, number(text, "y")?);
        let mut matching = self.boxes.iter().filter(|r| {
            (x - (r.left() + 0.5 * r.width())).abs() <= 0.75 && (r.top()..=r.bottom()).contains(&y)
        });
        let found = *matching.next()?;
        matching.next().is_none().then_some(found)
    }
}

struct Sheet {
    captions: Option<Captions>,
    ids: HashSet<String>,
    svg: String,
}

impl Sheet {
    fn new(root: Node<'_, '_>, plane: Node<'_, '_>) -> Result<Self, String> {
        let viewport = diagram::svg_viewbox(plane)?.ok_or("Missing D2 viewport.")?;
        let outer = diagram::svg_viewbox(root)?.ok_or("Missing D2 page.")?;
        if outer.size() != viewport.size() || plane.has_attribute("transform") {
            return Err("D2 page and viewport sizes differ.".into());
        }
        Ok(Self {
            captions: Captions::read(plane),
            ids: HashSet::new(),
            svg: format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{} {} {} {}" fill="none" stroke="black">"#,
                viewport.width(),
                viewport.height(),
                viewport.x(),
                viewport.y(),
                viewport.width(),
                viewport.height()
            ),
        })
    }

    fn start(&mut self, target: Target<'_>) -> Result<(), String> {
        let id = target.key();
        if self.ids.len() >= 1024 || self.svg.len() + id.len() > diagram::MAX_SVG {
            return Err("Too many D2 artwork targets.".into());
        }
        write!(self.svg, r#"<g id="{id}">"#).unwrap();
        if !self.ids.insert(id) {
            return Err("Duplicate D2 artwork target.".into());
        }
        Ok(())
    }

    fn group(&mut self, n: Node<'_, '_>) -> Result<(), String> {
        let Some(id) = name(n) else { return Ok(()) };
        if let Some(shape) = n
            .children()
            .find(|v| v.has_tag_name("g") && has(*v, "shape"))
        {
            if shape.has_attribute("transform") {
                return Ok(());
            }
            self.start(Target::Shape(&id))?;
            let start = self.svg.len();
            for part in shape.children().filter(Node::is_element) {
                self.primitive(part);
            }
            if self.svg.len() != start
                && let Some((x, y, size)) = label_anchor(n)
            {
                // Include the height of titles above packages and labels
                // beneath people. The shape supplies the selectable width.
                write!(
                    self.svg,
                    r#"<rect x="{x}" y="{y}" width="1" height="{size}"/>"#
                )
                .unwrap();
            }
            self.svg.push_str("</g>");
            self.rows(shape, &id)?;
        } else {
            let mut paths = n
                .children()
                .filter(|v| v.has_tag_name("path") && has(*v, "connection"))
                .peekable();
            if let Some(&first) = paths.peek() {
                self.start(Target::Link(&id))?;
                for part in paths {
                    self.primitive(part);
                }
                if let Some(r) = self.captions.as_ref().and_then(|v| v.caption(n, first)) {
                    write!(
                        self.svg,
                        r#"<rect fill="black" stroke="none" x="{}" y="{}" width="{}" height="{}"/>"#,
                        r.left(), r.top(), r.width(), r.height()
                    ).unwrap();
                }
                self.svg.push_str("</g>");
            }
        }
        Ok(())
    }

    fn primitive(&mut self, n: Node<'_, '_>) {
        let tag = n.tag_name().name();
        let attrs: &[&str] = match tag {
            "path" => &["d"],
            "rect" => &["x", "y", "width", "height"],
            "ellipse" => &["cx", "cy", "rx", "ry"],
            "circle" => &["cx", "cy", "r"],
            "polygon" | "polyline" => &["points"],
            _ => return,
        };
        if n.has_attribute("transform") || self.svg.len() >= diagram::MAX_SVG {
            return;
        }
        let start = self.svg.len();
        write!(self.svg, "<{tag}").unwrap();
        for &key in attrs {
            let Some(raw) = n.attribute(key) else {
                continue;
            };
            if !raw
                .bytes()
                .all(|v| v.is_ascii_alphanumeric() || b" .+-,\n\t\r".contains(&v))
            {
                self.svg.truncate(start);
                return;
            }
            write!(self.svg, r#" {key}="{raw}""#).unwrap();
        }
        self.svg.push_str("/>");
    }

    fn rows(&mut self, shape: Node<'_, '_>, id: &str) -> Result<(), String> {
        let Some(table) = Table::read(shape) else {
            return Ok(());
        };
        for (i, name) in table.names.iter().enumerate() {
            self.start(Target::Row(id, name))?;
            let y = table.top + i as f32 * table.step;
            write!(
                self.svg,
                r#"<rect x="{}" y="{y}" width="{}" height="{}"/></g>"#,
                table.left, table.width, table.step
            )
            .unwrap();
        }
        Ok(())
    }
}

fn label_anchor(group: Node<'_, '_>) -> Option<(f32, f32, f32)> {
    let label = group.children().find(|n| n.has_tag_name("text"))?;
    let style = label.attribute("style")?;
    if label.has_attribute("transform") || !style.contains("text-anchor:middle") {
        return None;
    }
    let size = style
        .split(';')
        .find_map(|item| item.strip_prefix("font-size:"))?
        .strip_suffix("px")?
        .parse::<f32>()
        .ok()?;
    if !(1. ..=256.).contains(&size) {
        return None;
    }
    Some((number(label, "x")?, number(label, "y")? - size * 0.82, size))
}

fn number(n: Node<'_, '_>, key: &str) -> Option<f32> {
    n.attribute(key)?
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

fn rectangle(n: Node<'_, '_>) -> Option<resvg::usvg::Rect> {
    if n.has_attribute("transform") {
        return None;
    }
    resvg::usvg::Rect::from_xywh(
        number(n, "x")?,
        number(n, "y")?,
        number(n, "width")?,
        number(n, "height")?,
    )
}

struct Table<'a> {
    names: Vec<&'a str>,
    left: f32,
    width: f32,
    top: f32,
    step: f32,
}

impl<'a> Table<'a> {
    fn read(shape: Node<'a, '_>) -> Option<Self> {
        let mut rects = shape.children().filter(|n| n.has_tag_name("rect"));
        let body = rectangle(rects.next()?)?;
        let header = rectangle(rects.find(|n| has(*n, "class_header"))?)?;
        let top = header.bottom();
        let (names, step) = fields(shape, top, body.bottom())?;
        Some(Self {
            names,
            step,
            top,
            left: body.left(),
            width: body.width(),
        })
    }
}

// D2 always paints class fields before methods, including classes with
// interleaved declarations. SQL puts the name first, a class the visibility.
fn fields<'a>(shape: Node<'a, '_>, top: f32, bottom: f32) -> Option<(Vec<&'a str>, f32)> {
    let mut cells = Vec::new();
    for cell in shape.children().filter(|n| n.has_tag_name("text")) {
        let y = number(cell, "y")?;
        if y > top {
            cells.push((y, cell));
        }
    }
    let rows: Vec<_> = cells.chunk_by(|a, b| a.0 == b.0).collect();
    let step = (bottom - top) / rows.len() as f32;
    if !step.is_finite() || step <= 0. {
        return None;
    }
    let mut names = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let lower = top + step * i as f32;
        let (baseline, first) = row[0];
        if !(lower..=lower + step).contains(&baseline) {
            return None;
        }
        let name = row.get(usize::from(has(first, "text-mono")))?;
        names.push(name.1.text()?);
    }
    Some((names, step))
}
