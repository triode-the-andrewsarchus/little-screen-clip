//! Sequence flows have a semantic record, an edge in the selected plane
//! and sometimes explicit references on the two activities.
use super::*;
mod pools;
mod scope;
use scope::Scope;

pub(super) const MODEL: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
pub(super) const LAYOUT: &str = "http://www.omg.org/spec/BPMN/20100524/DI";
pub(super) const DI: &str = "http://www.omg.org/spec/DD/20100524/DI";
const DC: &str = "http://www.omg.org/spec/DD/20100524/DC";

pub(super) struct Process {
    scopes: Vec<Scope>,
    plane: Container,
    layout: String,
    dc: String,
    di: String,
    collaboration: Option<Collaboration>,
    plane_ref: Attribute,
    first_shape: Option<usize>,
    root_prefix: String,
    insert_process: usize,
}

struct Collaboration {
    prefix: String,
    messages: Container,
    participants: Container,
}

pub(super) fn prefix(node: Node, uri: &str) -> Option<String> {
    if node.default_namespace() == Some(uri) {
        Some(String::new())
    } else {
        node.lookup_prefix(uri).map(|name| format!("{name}:"))
    }
}

impl Process {
    pub fn read(s: &str, plane: Node, records: &HashMap<&str, Node>) -> Option<Self> {
        let model = *records.get(plane.attribute("bpmnElement")?)?;
        let (scopes, collaboration) = Self::owners(s, model, records)?;
        let first_shape = child(plane, "BPMNShape").map(|n| n.range().start);
        let root = plane.document().root_element();
        let diagram = child(root, "BPMNDiagram")?;
        Some(Self {
            scopes,
            collaboration,
            plane: Container::read(s, plane),
            first_shape,
            layout: prefix(plane, LAYOUT)?,
            dc: prefix(plane, DC)?,
            di: prefix(plane, DI)?,
            root_prefix: prefix(root, MODEL)?,
            insert_process: diagram.range().start,
            plane_ref: Attribute::read(s, plane, "bpmnElement"),
        })
    }

    fn owners(
        s: &str,
        model: Node,
        records: &HashMap<&str, Node>,
    ) -> Option<(Vec<Scope>, Option<Collaboration>)> {
        let mut scopes = Vec::new();
        let collaboration = if model.has_tag_name((MODEL, "collaboration")) {
            for party in model
                .children()
                .filter(|n| n.has_tag_name((MODEL, "participant")))
            {
                let Some(id) = party.attribute("processRef") else {
                    continue;
                };
                if scopes.iter().any(|scope: &Scope| scope.id == id) {
                    return None;
                }
                let scope = Scope::read(s, *records.get(id)?, Some(party.attribute("id")?.into()))?;
                scopes.push(scope);
            }
            Some(Collaboration {
                prefix: prefix(model, MODEL)?,
                participants: Container::before(s, model, |tag| {
                    matches!(
                        tag,
                        "messageFlow" | "association" | "group" | "textAnnotation" | "conversation"
                    )
                }),
                messages: Container::before(s, model, |tag| {
                    matches!(
                        tag,
                        "association" | "group" | "textAnnotation" | "conversation"
                    )
                }),
            })
        } else {
            scopes.push(Scope::read(s, model, None)?);
            None
        };
        Some((scopes, collaboration))
    }

    pub fn can_create(&self) -> bool {
        !self.scopes.is_empty()
    }

    fn pair(&self, s: &str, slot: &Container, record: &str, drawing: &str) -> Vec<Patch> {
        vec![
            slot.append(&element(s, slot.span.start, record)),
            self.plane
                .append(&element(s, self.plane.span.start, drawing)),
        ]
    }

    fn diagram_shape(&self, id: &str, bounds: Rect, frame: bool) -> String {
        let (l, dc) = (&self.layout, &self.dc);
        let (x, y) = (bounds.left(), bounds.top());
        let direction = if frame { r#" isHorizontal="true""# } else { "" };
        format!(
            r#"  <{l}BPMNShape id="{id}_shape" bpmnElement="{id}"{direction}><{dc}Bounds x="{x}" y="{y}" width="{}" height="{}"/></{l}BPMNShape>"#,
            bounds.width(),
            bounds.height()
        )
    }

    pub fn shape(
        &self,
        s: &str,
        id: &str,
        kind: Kind,
        at: Pos2,
        shapes: &[Shape],
    ) -> Option<String> {
        let bounds = Rect::from_min_size(at, kind.size());
        let (owner, lane) = self.destination(shapes, bounds)?;
        let scope = &self.scopes[owner];
        let m = &scope.prefix;
        let (tag, name) = (kind.tag(), kind.initial());
        let tail = kind.definition().map_or_else(
            || "/>".to_string(),
            |definition| format!("><{m}{definition}/></{m}{tag}>"),
        );
        let record = format!(r#"  <{m}{tag} id="{id}" name="{name}"{tail}"#);
        let drawing = self.diagram_shape(id, bounds, false);
        let mut changes = self.pair(s, &scope.content, &record, &drawing);
        if let Some(lane) = lane {
            changes.push(lane.attach(s, id));
        }
        Some(patches(s, changes))
    }

    pub(super) fn refers_to_flows(&self, shape: &Shape) -> bool {
        shape.owner.is_some_and(|i| self.scopes[i].explicit)
    }

    pub fn valid_flow(&self, from: &Shape, to: &Shape) -> bool {
        let (Some(a), Some(b)) = (from.owner, to.owner) else {
            return false;
        };
        if a == b {
            if from.kind == Kind::EventBased {
                return matches!(
                    to.kind,
                    Kind::Receive | Kind::MessageCatch | Kind::SignalCatch | Kind::Timer
                );
            }
            !from.kind.ends() && !to.kind.starts()
        } else {
            self.collaboration.is_some()
                && from.kind != Kind::Receive
                && to.kind != Kind::Send
                && (from.kind.task() || matches!(from.kind, Kind::MessageEnd | Kind::MessageThrow))
                && (to.kind.task() || matches!(to.kind, Kind::MessageStart | Kind::MessageCatch))
        }
    }

    pub fn flow(&self, s: &str, id: &str, a: &Shape, b: &Shape, path: &[Pos2]) -> Option<String> {
        let same = a.owner == b.owner;
        let scope = &self.scopes[a.owner?];
        let (m, tag, slot) = if same {
            (&scope.prefix, "sequenceFlow", &scope.content)
        } else {
            let collab = self.collaboration.as_ref()?;
            (&collab.prefix, "messageFlow", &collab.messages)
        };
        let (from, to) = (escape(&a.id), escape(&b.id));
        let record = format!(r#"  <{m}{tag} id="{id}" sourceRef="{from}" targetRef="{to}"/>"#);
        let (l, di) = (&self.layout, &self.di);
        let points: String = path
            .iter()
            .map(|pt| format!(r#"<{di}waypoint x="{}" y="{}"/>"#, pt.x, pt.y))
            .collect();
        let drawing =
            format!(r#"  <{l}BPMNEdge id="{id}_edge" bpmnElement="{id}">{points}</{l}BPMNEdge>"#);
        let mut changes = self.pair(s, slot, &record, &drawing);
        if same && scope.explicit {
            changes.push(a.anchors.as_ref()?.reference(id, false));
            changes.push(b.anchors.as_ref()?.reference(id, true));
        }
        Some(patches(s, changes))
    }
}

/// Only common attributes and incoming/outgoing references can migrate
/// between tasks or gateways. Task-specific XML stays in Source.
fn type_names(s: &str, n: Node) -> Vec<Span> {
    let kind = Kind::bpmn(n);
    let plain = n
        .attributes()
        .all(|a| a.namespace().is_none() && matches!(a.name(), "id" | "name"));
    let portable = n.children().filter(Node::is_element).all(|a| {
        a.tag_name().namespace() == Some(MODEL)
            && matches!(
                a.tag_name().name(),
                "incoming" | "outgoing" | "documentation"
            )
    });
    if !plain || !portable || n.tag_name().name() != kind.tag() {
        return vec![];
    }
    let offset = element_name(s, n).len() - kind.tag().len();
    let name = |at| at + offset..at + offset + kind.tag().len();
    let mut names = vec![name(n.range().start + 1)];
    if let Some(at) = end(s, n) {
        names.push(name(at + 2));
    }
    names
}

pub(super) struct Anchors {
    prefix: String,
    incoming: Container,
    outgoing: Container,
    names: Vec<Span>,
}

impl Anchors {
    pub fn read(s: &str, n: Node) -> Option<Self> {
        let tag = n.tag_name().name();
        if !(tag == "task"
            || tag.ends_with("Task")
            || tag.ends_with("Gateway")
            || tag.ends_with("Event")
            || tag == "callActivity")
        {
            return None;
        }
        let prefix = prefix(n, MODEL)?;
        let before = |incoming: bool| {
            let first = n
                .children()
                .filter(Node::is_element)
                .find(|v| match v.tag_name().name() {
                    "documentation" | "extensionElements" | "auditing" | "monitoring"
                    | "categoryValueRef" | "incoming" => false,
                    "outgoing" => incoming,
                    _ => true,
                });
            match first {
                Some(next) => {
                    let pos = next.range().start;
                    Container {
                        span: pos..pos,
                        suffix: String::new(),
                    }
                }
                None => Container::read(s, n),
            }
        };
        Some(Self {
            prefix,
            names: type_names(s, n),
            incoming: before(true),
            outgoing: before(false),
        })
    }

    pub(super) fn reference(&self, id: &str, incoming: bool) -> Patch {
        let (tag, slot) = if incoming {
            ("incoming", &self.incoming)
        } else {
            ("outgoing", &self.outgoing)
        };
        let name = format!("{}{tag}", self.prefix);
        let id = escape(id);
        slot.append(&format!("<{name}>{id}</{name}>"))
    }
}

impl Layout {
    pub(super) fn change_kind(&self, i: usize, next: Kind) -> Option<Vec<Patch>> {
        let shape = &self.shapes[i];
        let names = &shape.anchors.as_ref()?.names;
        if names.is_empty() || shape.kind == next {
            return None;
        }
        let gateway = |k| matches!(k, Kind::Decision | Kind::Parallel | Kind::Inclusive);
        if shape.kind.task() && next.task() {
            if self.links.iter().any(|line| {
                line.dashed
                    && match next {
                        Kind::Receive => line.from == Some(i),
                        Kind::Send => line.to == Some(i),
                        _ => false,
                    }
            }) {
                return None;
            }
        } else if !gateway(shape.kind) || !gateway(next) {
            return None;
        }
        Some(
            names
                .iter()
                .cloned()
                .map(|span| (span, next.tag().into()))
                .collect(),
        )
    }
}

/// Include explicit incoming and outgoing records in the removal set before
/// the document-wide external reference check.
pub(super) fn flow_spans(id: &str, n: Node, rec: Node, records: &HashMap<&str, Node>) -> Vec<Span> {
    let mut remove = vec![];
    if rec.has_tag_name((MODEL, "messageFlow")) {
        return vec![rec.range(), n.range()];
    }
    if rec.has_tag_name((MODEL, "sequenceFlow")) {
        remove.extend([rec.range(), n.range()]);
        for (key, name) in [("sourceRef", "outgoing"), ("targetRef", "incoming")] {
            if let Some(end) = rec.attribute(key).and_then(|k| records.get(k)) {
                remove.extend(
                    end.children()
                        .filter(|r| {
                            r.has_tag_name((MODEL, name)) && r.text().map(str::trim) == Some(id)
                        })
                        .map(|r| r.range()),
                );
            }
        }
    }
    remove
}
