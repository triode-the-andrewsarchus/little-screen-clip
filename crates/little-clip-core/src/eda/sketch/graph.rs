//! Common GH_IO object layout. Only identity, labels, bounds and links are retained.
use super::{CANCELLED, Drawing, check_cancelled};
use roxmltree::{Document, Node, ParsingOptions};
use std::{collections::HashMap, sync::atomic::AtomicBool};
use uuid::Uuid;

pub(super) type Bounds = [f64; 4];
type Point = [f64; 2];

#[derive(Default)]
pub(super) struct Chunk<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub id: Option<Uuid>,
    pub sources: Vec<Uuid>,
    pub bounds: Option<Bounds>,
    pub children: Vec<Chunk<'a>>,
}

impl<'a> Chunk<'a> {
    fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|item| item.kind == name)
    }

    fn frame(&self) -> Option<Bounds> {
        let bounds = self.child("Attributes")?.bounds?;
        (bounds.iter().all(|v| v.abs() < 1e8) && bounds[2] > 0. && bounds[3] > 0.).then_some(bounds)
    }

    pub(super) fn guid(&mut self, name: &str, id: Uuid) {
        match name {
            "InstanceGuid" => self.id = Some(id),
            "Source" => self.sources.push(id),
            _ => {}
        }
    }

    pub(super) fn draw(&self, drawing: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
        let objects = self
            .child("Definition")
            .and_then(|root| root.child("DefinitionObjects"))
            .ok_or("No Grasshopper definition objects")?;
        let mut network = Links::default();
        let mut count = 0;
        for obj in objects.children.iter().filter(|n| n.kind == "Object") {
            check_cancelled(cancel, CANCELLED)?;
            let Some(component) = obj.child("Container") else {
                continue;
            };
            let Some([x, y, w, h]) = component.frame() else {
                continue;
            };
            let title = if obj.name.is_empty() {
                component.name
            } else {
                obj.name
            };
            drawing.rect("Components", [x, -y], [x + w, -y - h]);
            drawing.label("Names", [x + w / 2., -y - h / 2.], title);
            network.add(component, [x, -y - h / 2.], [x + w, -y - h / 2.]);
            count += 1;
        }
        drawing
            .details
            .push(("Placed objects".into(), count.to_string()));
        network.render(drawing);
        drawing.notes.push("Saved component bounds and resolvable wires. Group decorations and objects without bounds are omitted. No components or scripts run.".into());
        Ok(())
    }
}

#[derive(Default)]
struct Links {
    outputs: HashMap<Uuid, Point>,
    inputs: Vec<(Uuid, Point)>,
}

impl Links {
    fn add(&mut self, part: &Chunk<'_>, start: Point, end: Point) {
        let source = part
            .frame()
            .map(|[x, y, w, h]| [x + w, -y - h / 2.])
            .unwrap_or(end);
        if let Some(id) = part.id {
            self.outputs.insert(id, source);
        }
        let sink = part
            .frame()
            .map(|[x, y, _, h]| [x, -y - h / 2.])
            .unwrap_or(start);
        for id in &part.sources {
            self.inputs.push((*id, sink));
        }
        for child in &part.children {
            if matches!(
                child.kind,
                "param_input" | "param_output" | "ParameterData" | "InputParam" | "OutputParam"
            ) {
                self.add(child, start, end);
            }
        }
    }

    fn render(&self, drawing: &mut Drawing) {
        let mut count = 0;
        for (id, finish) in &self.inputs {
            if let Some(start) = self.outputs.get(id) {
                let x = (start[0] + finish[0]) / 2.;
                let path = [*start, [x, start[1]], [x, finish[1]], *finish];
                for pair in path.windows(2) {
                    if pair[0] != pair[1] {
                        drawing.line("Wires", pair[0], pair[1], 1.);
                    }
                }
                count += 1;
            }
        }
        drawing.details.push((
            "Resolved wires".into(),
            format!("{count} of {}", self.inputs.len()),
        ));
    }
}

pub(super) fn xml(bytes: &[u8], drawing: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Expected UTF-8 Grasshopper XML")?;
    let doc = Document::parse_with_options(
        text,
        ParsingOptions {
            nodes_limit: 300_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    let root = doc.root_element();
    if !root.has_tag_name("Archive") || root.attribute("name") != Some("Root") {
        return Err("Expected Grasshopper archive".into());
    }
    xml_chunk(root, 0, cancel)?.draw(drawing, cancel)
}

fn xml_chunk<'a>(
    entry: Node<'a, '_>,
    depth: usize,
    cancel: &AtomicBool,
) -> Result<Chunk<'a>, String> {
    if depth >= 48 {
        return Err("Grasshopper chunk nesting limit exceeded".into());
    }
    check_cancelled(cancel, CANCELLED)?;
    let mut out = Chunk {
        kind: entry.attribute("name").unwrap_or_default(),
        ..Default::default()
    };
    for node in entry
        .children()
        .filter(Node::is_element)
        .flat_map(|block| block.children())
        .filter(Node::is_element)
    {
        if node.has_tag_name("chunk") {
            out.children.push(xml_chunk(node, depth + 1, cancel)?);
        } else if node.has_tag_name("item") {
            let Some(key) = node.attribute("name") else {
                continue;
            };
            let value = node.text().unwrap_or_default();
            match key {
                "Name" => out.name = value,
                "Bounds" => out.bounds = bounds(node),
                "InstanceGuid" | "Source" => {
                    if let Ok(id) = Uuid::try_parse(value.trim()) {
                        out.guid(key, id);
                    }
                }
                _ => {}
            }
        }
    }
    Ok(out)
}

fn bounds(node: Node<'_, '_>) -> Option<Bounds> {
    let field = |tag: &str| {
        node.children()
            .find(|n| n.has_tag_name(tag))?
            .text()?
            .parse()
            .ok()
    };
    Some([field("X")?, field("Y")?, field("W")?, field("H")?])
}
