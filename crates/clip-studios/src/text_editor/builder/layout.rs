//! Source-based XML plan editors. Geometry lives in the diagram's own world
//! coordinates. A gesture commits the complete set of affected XML ranges.
use super::*;
use canvas::{Pick, Scene, Tip, View};
use clip_diagrams::diagram::drawio_source::{CellStyle, Circuit};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, Pos2};
use kind::Kind;
use link::Link;
use process::Process;
use roxmltree::Node;
use std::collections::HashMap;
use style::{Paint, Panel, Style};
use xml::*;

mod book;
pub(super) use book::{Book, Region};
mod edit;
mod frame;
mod inspector;
mod kind;
mod link;
mod mx;
mod paint;
mod process;
mod route;
mod style;
mod surface;
#[cfg(test)]
mod tests;
mod tools;
mod uml;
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
    frame: Option<frame::Frame>,
    placement: Option<mx::Placement>,
    owner: Option<usize>,
}

impl Shape {
    fn rect(&self) -> Rect {
        self.geo
            .rect
            .translate(self.placement.as_ref().map_or(Vec2::ZERO, |p| p.origin))
    }
    fn name(&self) -> &str {
        if self.caption.value.is_empty() {
            self.kind.title()
        } else {
            &self.caption.value
        }
    }

    fn umlet(s: &str, n: Node) -> Option<Self> {
        let id = uml::element_id(n)?;
        if id == "Relation" {
            return None;
        }
        let panel = Panel::read(s, n);
        Some(Self {
            id: id.into(),
            kind: match id {
                "Class" | "ActiveClass" => Kind::Class,
                "Actor" => Kind::Actor,
                "UseCase" => Kind::UseCase,
                "Note" => Kind::Note,
                "State" => Kind::State,
                "InitialState" => Kind::Start,
                "FinalState" => Kind::End,
                "Package" => Kind::Package,
                "Systemborder" | "InteractionFrame" => Kind::Group,
                _ => Kind::from_tag(Format::Umlet, id),
            },
            geo: Geometry::read(s, child(n, "coordinates")?, true)?,
            caption: panel.label(s, false),
            paint: Paint::umlet(panel),
            source: n.range(),
            label_box: None,
            anchors: None,
            remove: vec![n.range()],
            frame: None,
            placement: None,
            owner: None,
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
        let owner = model.and_then(|m| m.owner(rec));
        let anchors = owner.and_then(|_| process::Anchors::read(s, rec));
        let simple = anchors.is_some() && !rec.children().any(|v| v.is_element());
        Some(Self {
            id: id.into(),
            kind: Kind::bpmn(rec),
            geo: Geometry::read(s, child(n, "Bounds")?, false)?,
            caption: Text::attribute(s, rec, "name"),
            paint: Paint::bpmn(s, n),
            source: rec.range(),
            label_box: child(n, "BPMNLabel")
                .and_then(|l| child(l, "Bounds"))
                .and_then(|b| Geometry::read(s, b, false)),
            anchors,
            owner,
            remove: if simple {
                let mut remove = vec![rec.range(), n.range()];
                if let (Some(m), Some(i)) = (model, owner) {
                    remove.extend(m.lane_ref(i, id));
                }
                remove
            } else {
                vec![]
            },
            frame: frame::Frame::bpmn(tag, n),
            placement: None,
        })
    }
}

pub(super) struct Layout {
    format: Format,
    shapes: Vec<Shape>,
    links: Vec<Link>,
    add: Option<usize>,
    layer: Option<String>,
    layers: Vec<mx::Layer>,
    process: Option<Process>,
    next_id: String,
    pub selected: Option<Pick>,
    tools: tools::Tools,
    focus: Option<Pick>,
    token: Arc<()>,
}

struct Index<'a, 'i> {
    page: Node<'a, 'i>,
    step: f32,
    records: HashMap<&'a str, Node<'a, 'i>>,
    layers: Vec<mx::Layer>,
    model: Option<Process>,
}

impl<'a, 'i> Index<'a, 'i> {
    fn read(format: Format, s: &str, root: Node<'a, 'i>, at: usize) -> Result<Self, String> {
        let tag = match format {
            Format::Umlet => "diagram",
            Format::Drawio => "root",
            _ => "BPMNPlane",
        };
        let mut pages = root.descendants().filter(|n| match format {
            Format::Umlet => *n == root && (n.has_tag_name(tag) || n.has_tag_name("umlet_diagram")),
            Format::Bpmn => n.has_tag_name((process::LAYOUT, tag)),
            _ => n.has_tag_name(tag),
        });
        let page = pages
            .nth(at)
            .ok_or("Open one uncompressed drawing with explicit layout.")?;
        if format != Format::Bpmn && pages.next().is_some() {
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
        let layers = if format == Format::Drawio {
            mx::layers(s, page)
        } else {
            Vec::new()
        };
        let model = if format == Format::Bpmn {
            Process::read(s, page, &records)
        } else {
            None
        };
        let step = if format == Format::Umlet {
            xml::uml_grid(page)?
        } else {
            10.
        };
        Ok(Self {
            page,
            step,
            records,
            layers,
            model,
        })
    }

    fn items(&self, format: Format) -> impl Iterator<Item = Node<'a, 'i>> {
        self.page.descendants().filter(move |n| {
            if format == Format::Umlet {
                n.has_tag_name("element")
            } else {
                n.parent() == Some(self.page)
            }
        })
    }

    fn shapes(&self, format: Format, s: &str) -> Vec<Shape> {
        self.items(format)
            .filter_map(|n| match format {
                Format::Drawio => self.draw_node(s, n),
                Format::Umlet if n.has_tag_name("element") => Shape::umlet(s, n),
                Format::Bpmn if n.has_tag_name((process::LAYOUT, "BPMNShape")) => {
                    Shape::bpmn(s, n, &self.records, self.model.as_ref())
                }
                _ => None,
            })
            .collect()
    }

    fn links(&self, format: Format, s: &str, shapes: &[Shape]) -> Vec<Link> {
        self.items(format)
            .filter_map(|n| match format {
                Format::Drawio => self.draw_link(s, n, shapes),
                Format::Umlet if uml::element_id(n) == Some("Relation") => {
                    Link::umlet(s, n, shapes, self.step / 10.)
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
        Self::on_plane(format, s, doc.root_element(), 0)
    }

    fn on_plane(format: Format, s: &str, root: Node, at: usize) -> Result<Self, String> {
        let index = Index::read(format, s, root, at)?;
        let mut shapes = index.shapes(format, s);
        if (shapes.is_empty() && index.layers.is_empty() && index.model.is_none())
            || shapes.len() > 128
        {
            return Err("Canvas needs 1 to 128 supported shapes with explicit bounds.".into());
        }
        let mut links = index.links(format, s, &shapes);
        if links.len() > 256 {
            return Err("Use up to 256 connections on the layout canvas.".into());
        }
        for shape in &mut shapes {
            if let Some(placement) = &mut shape.placement {
                placement.artwork = mx::Artwork::prepare(&placement.style, shape.geo.rect.size());
            }
        }
        let next_id = (1u32..)
            .map(|i| format!("clip{i}"))
            .find(|id| {
                !index.records.contains_key(id.as_str())
                    && !index.records.contains_key(format!("{id}_shape").as_str())
                    && ["edge", "lanes", "process", "container"]
                        .iter()
                        .all(|suffix| {
                            !index
                                .records
                                .contains_key(format!("{id}_{suffix}").as_str())
                        })
            })
            .unwrap();
        let layer = index
            .layers
            .iter()
            .find(|l| l.visible)
            .map(|l| l.id.clone());
        if format != Format::Umlet {
            guard_references(root, &mut shapes, &mut links);
        }
        Ok(Self {
            format,
            shapes,
            links,
            add: end(s, index.page),
            layer,
            layers: index.layers,
            process: index.model,
            next_id,
            selected: None,
            focus: None,
            tools: tools::Tools {
                step: index.step,
                ..Default::default()
            },
            token: Arc::new(()),
        })
    }

    pub fn cancel(&mut self) {
        self.tools.prompt = None;
        self.tools.target = None;
        self.tools.notice = None;
        self.tools.place = None;
        self.tools.drag = None;
        self.tools.origin = None;
        self.tools.connect = None;
        if Arc::strong_count(&self.token) > 1 {
            self.token = Arc::new(())
        }
    }
    pub fn restore(&mut self, previous: &Self) {
        self.tools.snap = previous.tools.snap;
        self.tools.group = previous.tools.group;
        self.tools.method = previous.tools.method;
        self.tools.search.clone_from(&previous.tools.search);
        if let Some(layer) = &previous.layer
            && self.layers.iter().any(|l| l.visible && l.id == *layer)
        {
            self.layer = Some(layer.clone());
        }
        self.select(previous.focus.or(previous.selected));
        if let Some(Pick::Link(i)) = self.selected
            && previous.selected == self.selected
            && previous.links[i].base.len() == self.links[i].base.len()
        {
            self.tools.bend = previous.tools.bend;
        }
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
