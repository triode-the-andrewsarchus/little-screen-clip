//! Source-based XML plan editors. Geometry lives in the diagram's own world
//! coordinates. A gesture commits the complete set of affected XML ranges.
use super::*;
use canvas::{Pick, Scene, Tip, View};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, Pos2};
use kind::Kind;
use link::Link;
use process::Process;
use roxmltree::Node;
use std::collections::{HashMap, HashSet};
use style::{Paint, Panel, Style};
use xml::*;

mod book;
pub(super) use book::{Book, Region};
mod edit;
mod inspector;
mod kind;
mod link;
mod paint;
mod process;
mod route;
mod style;
mod surface;
#[cfg(test)]
mod tests;
mod tools;
mod xml;

struct Shape {
    id: String,
    kind: Kind,
    geo: Geometry,
    caption: Text,
    paint: Paint,
    source: Span,
    label_box: Option<Geometry>,
    anchors: Option<process::Anchors>,
    remove: Vec<Span>,
    container: bool,
}

impl Shape {
    fn rect(&self) -> Rect {
        self.geo.rect
    }
    fn name(&self) -> &str {
        if self.caption.value.is_empty() {
            self.kind.title()
        } else {
            &self.caption.value
        }
    }

    fn mx(s: &str, n: Node, layers: &HashSet<&str>) -> Option<Self> {
        if n.attribute("vertex") != Some("1") || !layers.contains(n.attribute("parent")?) {
            return None;
        }
        let geo = child(n, "mxGeometry")?;
        if geo.attribute("relative") == Some("1") {
            return None;
        }
        let style = n.attribute("style").unwrap_or_default();
        let container = style.contains("swimlane") || style.starts_with("group;");
        Some(Self {
            id: n.attribute("id")?.into(),
            kind: Kind::from_mx(style),
            geo: Geometry::read(s, geo, false)?,
            caption: Text::attribute(s, n, "value"),
            paint: Paint::drawio(s, n),
            source: n.range(),
            label_box: None,
            anchors: None,
            remove: vec![n.range()],
            container,
        })
    }

    fn umlet(s: &str, n: Node) -> Option<Self> {
        let id = child(n, "id")?.text()?;
        if id == "Relation" {
            return None;
        }
        let panel = Panel::read(s, n);
        Some(Self {
            id: id.into(),
            kind: Kind::from_tag(Format::Umlet, id),
            geo: Geometry::read(s, child(n, "coordinates")?, true)?,
            caption: panel.label(s, false),
            paint: Paint::umlet(panel),
            source: n.range(),
            label_box: None,
            anchors: None,
            remove: vec![n.range()],
            container: false,
        })
    }

    fn bpmn(
        s: &str,
        n: Node,
        records: &HashMap<&str, Node>,
        model: Option<&Process>,
    ) -> Option<Self> {
        let id = n.attribute("bpmnElement")?;
        let rec = *records.get(id)?;
        let tag = rec.tag_name().name();
        let direct = model.is_some_and(|m| m.direct(rec));
        let anchors = direct.then(|| process::Anchors::read(s, rec)).flatten();
        let simple = anchors.is_some() && !rec.children().any(|v| v.is_element());
        let container = matches!(tag, "lane" | "participant" | "subProcess" | "group");
        Some(Self {
            id: id.into(),
            kind: Kind::from_tag(Format::Bpmn, tag),
            geo: Geometry::read(s, child(n, "Bounds")?, false)?,
            caption: Text::attribute(s, rec, "name"),
            paint: Paint::bpmn(s, n),
            source: rec.range(),
            label_box: child(n, "BPMNLabel")
                .and_then(|l| child(l, "Bounds"))
                .and_then(|b| Geometry::read(s, b, false)),
            anchors,
            remove: if simple {
                vec![rec.range(), n.range()]
            } else {
                vec![]
            },
            container,
        })
    }
}

pub(super) struct Layout {
    format: Format,
    shapes: Vec<Shape>,
    links: Vec<Link>,
    add: Option<usize>,
    layer: Option<String>,
    process: Option<Process>,
    next_id: String,
    pub selected: Option<Pick>,
    tools: tools::Tools,
    focus: Option<Pick>,
    token: Arc<()>,
}

struct Index<'a, 'i> {
    page: Node<'a, 'i>,
    records: HashMap<&'a str, Node<'a, 'i>>,
    layers: HashSet<&'a str>,
    model: Option<Process>,
}

impl<'a, 'i> Index<'a, 'i> {
    fn read(format: Format, s: &str, root: Node<'a, 'i>) -> Result<Self, String> {
        let tag = match format {
            Format::Umlet => "diagram",
            Format::Drawio => "root",
            _ => "BPMNPlane",
        };
        let mut pages = root.descendants().filter(|n| n.has_tag_name(tag));
        let page = pages
            .next()
            .ok_or("Open one uncompressed drawing with explicit layout.")?;
        if pages.next().is_some() {
            return Err("Use Source for multi-page documents.".into());
        }
        let mut records = HashMap::new();
        for n in root.descendants().filter(Node::is_element) {
            if let Some(id) = n.attribute("id")
                && records.insert(id, n).is_some()
            {
                return Err(format!("Duplicate XML identifier “{}”.", short(id, 32)));
            }
        }
        let layers = page
            .children()
            .filter(|n| n.has_tag_name("mxCell") && n.attribute("parent") == Some("0"))
            .filter_map(|n| n.attribute("id"))
            .collect();
        let model = if format == Format::Bpmn {
            Process::read(s, page, &records)
        } else {
            None
        };
        Ok(Self {
            page,
            records,
            layers,
            model,
        })
    }

    fn shapes(&self, format: Format, s: &str) -> Vec<Shape> {
        self.page
            .children()
            .filter_map(|n| match format {
                Format::Drawio if n.has_tag_name("mxCell") => Shape::mx(s, n, &self.layers),
                Format::Umlet if n.has_tag_name("element") => Shape::umlet(s, n),
                Format::Bpmn if n.has_tag_name((process::LAYOUT, "BPMNShape")) => {
                    Shape::bpmn(s, n, &self.records, self.model.as_ref())
                }
                _ => None,
            })
            .collect()
    }

    fn links(&self, format: Format, s: &str, shapes: &[Shape]) -> Vec<Link> {
        self.page
            .children()
            .filter_map(|n| match format {
                Format::Drawio if n.attribute("edge") == Some("1") => Link::mx(s, n, shapes),
                Format::Umlet if child(n, "id").and_then(|id| id.text()) == Some("Relation") => {
                    Link::umlet(s, n, shapes)
                }
                Format::Bpmn if n.has_tag_name((process::LAYOUT, "BPMNEdge")) => {
                    Link::bpmn(s, n, &self.records, shapes)
                }
                _ => None,
            })
            .collect()
    }
}

impl Layout {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let doc = document(s)?;
        if format == Format::Umlet
            && doc
                .descendants()
                .filter(|n| n.has_tag_name("coordinates"))
                .any(|n| !uml_bounds(s, n))
        {
            return Err(
                "UMLet needs integer coordinates within ±16384 and sizes from 1 to 8192.".into(),
            );
        }
        let index = Index::read(format, s, doc.root_element())?;
        let mut shapes = index.shapes(format, s);
        if shapes.is_empty() || shapes.len() > 128 {
            return Err("Canvas needs 1 to 128 supported shapes with explicit bounds.".into());
        }
        let mut links = index.links(format, s, &shapes);
        if links.len() > 256 {
            return Err("Use up to 256 connections on the layout canvas.".into());
        }
        let next_id = (1u32..)
            .map(|i| format!("clip{i}"))
            .find(|id| {
                !index.records.contains_key(id.as_str())
                    && !index.records.contains_key(format!("{id}_shape").as_str())
                    && !index.records.contains_key(format!("{id}_edge").as_str())
            })
            .unwrap();
        let layer = ["1"]
            .into_iter()
            .find(|id| index.layers.contains(id))
            .or_else(|| index.layers.iter().copied().min())
            .map(str::to_owned);
        if format != Format::Umlet {
            guard_references(doc.root_element(), &mut shapes, &mut links);
        }
        Ok(Self {
            format,
            shapes,
            links,
            add: end(s, index.page),
            layer,
            process: index.model,
            next_id,
            selected: None,
            focus: None,
            tools: tools::Tools::default(),
            token: Arc::new(()),
        })
    }

    pub fn cancel(&mut self) {
        self.tools.drag = None;
        self.tools.connect = None;
        if Arc::strong_count(&self.token) > 1 {
            self.token = Arc::new(())
        }
    }
    pub fn restore(&mut self, previous: &Self) {
        self.tools.snap = previous.tools.snap;
        self.select(previous.focus.or(previous.selected));
    }
}

/// Never discard a shape or flow with references outside its owned records.
/// Unknown extension references deliberately make removal unavailable.
fn guard_references(root: Node, shapes: &mut [Shape], links: &mut [Link]) {
    let mut refs = HashMap::<&str, Vec<Span>>::new();
    for node in root.descendants().filter(Node::is_element) {
        for attr in node.attributes().filter(|a| a.name() != "id") {
            refs.entry(attr.value()).or_default().push(node.range());
        }
        if let Some(text) = node.text().map(str::trim).filter(|v| !v.is_empty()) {
            refs.entry(text).or_default().push(node.range());
        }
    }
    let guarded = |id: &str, ranges: &[Span]| {
        refs.get(id).is_some_and(|rs| {
            rs.iter()
                .any(|r| !ranges.iter().any(|owned| owned.contains(&r.start)))
        })
    };
    for shape in shapes {
        if guarded(&shape.id, &shape.remove) {
            shape.remove.clear();
        }
    }
    for link in links {
        if guarded(&link.id, &link.remove) {
            link.remove.clear();
        }
    }
}

fn document(s: &str) -> Result<roxmltree::Document<'_>, String> {
    roxmltree::Document::parse_with_options(
        s,
        roxmltree::ParsingOptions {
            nodes_limit: 16384,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}
