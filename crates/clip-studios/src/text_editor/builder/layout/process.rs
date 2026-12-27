//! A sequence flow has a semantic record, an edge in the selected plane
//! and sometimes explicit references on its two activities.
use super::*;
pub(super) const MODEL: &str = "http://www.omg.org/spec/BPMN/20100524/MODEL";
pub(super) const LAYOUT: &str = "http://www.omg.org/spec/BPMN/20100524/DI";
pub(super) const DI: &str = "http://www.omg.org/spec/DD/20100524/DI";
const DC: &str = "http://www.omg.org/spec/DD/20100524/DC";

pub(super) struct Process {
    model: usize,
    plane: usize,
    bpmn: String,
    layout: String,
    dc: String,
    di: String,
    explicit: bool,
    pub lanes: bool,
    scope: Span,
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
        if !model.has_tag_name((MODEL, "process")) {
            return None;
        }
        let at = model
            .children()
            .find(|n| {
                matches!(
                    n.tag_name().name(),
                    "artifact" | "textAnnotation" | "association" | "group"
                )
            })
            .map(|n| n.range().start);
        Some(Self {
            model: at.or_else(|| end(s, model))?,
            plane: end(s, plane)?,
            bpmn: prefix(model, MODEL)?,
            layout: prefix(plane, LAYOUT)?,
            dc: prefix(plane, DC)?,
            di: prefix(plane, DI)?,
            explicit: model
                .descendants()
                .any(|n| matches!(n.tag_name().name(), "incoming" | "outgoing")),
            lanes: child(model, "laneSet").is_some(),
            scope: model.range(),
        })
    }

    pub fn direct(&self, n: Node) -> bool {
        n.parent()
            .is_some_and(|parent| parent.range() == self.scope)
    }

    fn pair(&self, s: &str, record: String, drawing: String) -> Vec<Patch> {
        let nl = newline(s);
        [(self.model, record), (self.plane, drawing)]
            .map(|(pos, xml)| {
                let prefix = if s[..pos].ends_with('\n') { "" } else { nl };
                (pos..pos, format!("{prefix}{xml}{nl}"))
            })
            .into()
    }

    pub fn shape(&self, s: &str, id: &str, kind: Kind, at: Pos2) -> Option<String> {
        if self.lanes {
            return None;
        }
        let (m, l, dc) = (&self.bpmn, &self.layout, &self.dc);
        let (tag, name) = (kind.tag(), kind.initial());
        let (x, y) = (at.x, at.y);
        let size = kind.size();
        let record = format!(r#"  <{m}{tag} id="{id}" name="{name}"/>"#);
        let drawing = format!(
            r#"  <{l}BPMNShape id="{id}_shape" bpmnElement="{id}"><{dc}Bounds x="{x}" y="{y}" width="{}" height="{}"/></{l}BPMNShape>"#,
            size.x, size.y
        );
        Some(patches(s, self.pair(s, record, drawing)))
    }

    pub fn flow(&self, s: &str, id: &str, a: &Shape, b: &Shape, path: &[Pos2]) -> Option<String> {
        let (m, l, di) = (&self.bpmn, &self.layout, &self.di);
        let (from, to) = (escape(&a.id), escape(&b.id));
        let record =
            format!(r#"  <{m}sequenceFlow id="{id}" sourceRef="{from}" targetRef="{to}"/>"#);
        let points: String = path
            .iter()
            .map(|pt| format!(r#"<{di}waypoint x="{}" y="{}"/>"#, pt.x, pt.y))
            .collect();
        let drawing =
            format!(r#"  <{l}BPMNEdge id="{id}_edge" bpmnElement="{id}">{points}</{l}BPMNEdge>"#);
        let mut changes = self.pair(s, record, drawing);
        if self.explicit {
            changes.push(a.anchors.as_ref()?.reference(id, false));
            changes.push(b.anchors.as_ref()?.reference(id, true));
        }
        Some(patches(s, changes))
    }
}

pub(super) struct Anchors {
    prefix: String,
    incoming: Container,
    outgoing: Container,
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
            incoming: before(true),
            outgoing: before(false),
        })
    }

    fn reference(&self, id: &str, incoming: bool) -> Patch {
        let (tag, slot) = if incoming {
            ("incoming", &self.incoming)
        } else {
            ("outgoing", &self.outgoing)
        };
        let name = format!("{}{tag}", self.prefix);
        slot.append(&format!("<{name}>{id}</{name}>"))
    }
}

/// Include explicit incoming and outgoing records in the removal set before
/// the document-wide external reference check.
pub(super) fn flow_spans(id: &str, n: Node, rec: Node, records: &HashMap<&str, Node>) -> Vec<Span> {
    let mut remove = vec![];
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
