//! A BPMN drawing carries two synchronized records. Only offer creation on a
//! flat process whose flow references are maintained by sequenceFlow itself.
use super::*;
pub(super) struct Process {
    model: usize,
    plane: usize,
    bpmn: String,
    layout: String,
    dc: String,
    di: String,
    pub task: bool,
}

fn prefix(node: Node, uri: &str) -> Option<String> {
    if node.default_namespace() == Some(uri) {
        Some(String::new())
    } else {
        node.lookup_prefix(uri).map(|name| format!("{name}:"))
    }
}

fn end(s: &str, node: Node) -> Option<usize> {
    let span = node.range();
    Some(span.start + s[span].rfind("</")?)
}

impl Process {
    pub fn read(s: &str, plane: Node, records: &HashMap<&str, Node>) -> Option<Self> {
        let model = *records.get(plane.attribute("bpmnElement")?)?;
        if !model.has_tag_name("process")
            || model.descendants().any(|n| {
                matches!(
                    n.tag_name().name(),
                    "subProcess" | "laneSet" | "incoming" | "outgoing"
                )
            })
        {
            return None;
        }
        Some(Self {
            model: end(s, model)?,
            plane: end(s, plane)?,
            bpmn: prefix(model, "http://www.omg.org/spec/BPMN/20100524/MODEL")?,
            layout: prefix(plane, "http://www.omg.org/spec/BPMN/20100524/DI")?,
            dc: prefix(plane, "http://www.omg.org/spec/DD/20100524/DC")?,
            di: prefix(plane, "http://www.omg.org/spec/DD/20100524/DI")?,
            task: true,
        })
    }

    pub fn append(&self, s: &str, id: &str, y: f32, pair: Option<(&Shape, &Shape)>) -> String {
        let (m, l, dc, di) = (&self.bpmn, &self.layout, &self.dc, &self.di);
        let (record, graphic) = if let Some((a, b)) = pair {
            let (from, to) = (escape(&a.id), escape(&b.id));
            let origin = a.rect.center();
            let dest = b.rect.center();
            let delta = dest - origin;
            let (start, finish) = if delta.x.abs() >= delta.y.abs() {
                if delta.x >= 0. {
                    (a.rect.right_center(), b.rect.left_center())
                } else {
                    (a.rect.left_center(), b.rect.right_center())
                }
            } else if delta.y >= 0. {
                (a.rect.center_bottom(), b.rect.center_top())
            } else {
                (a.rect.center_top(), b.rect.center_bottom())
            };
            (
                format!(r#"  <{m}sequenceFlow id="{id}" sourceRef="{from}" targetRef="{to}"/>"#),
                format!(
                    r#"  <{l}BPMNEdge id="{id}_edge" bpmnElement="{id}"><{di}waypoint x="{}" y="{}"/><{di}waypoint x="{}" y="{}"/></{l}BPMNEdge>"#,
                    start.x, start.y, finish.x, finish.y
                ),
            )
        } else {
            let (kind, name, w, h) = if self.task {
                ("userTask", "New task", 120, 80)
            } else {
                ("exclusiveGateway", "Decision", 50, 50)
            };
            (
                format!(r#"  <{m}{kind} id="{id}" name="{name}"/>"#),
                format!(
                    r#"  <{l}BPMNShape id="{id}_shape" bpmnElement="{id}"><{dc}Bounds x="40" y="{y}" width="{w}" height="{h}"/></{l}BPMNShape>"#
                ),
            )
        };
        let mut patches = [(self.model, record), (self.plane, graphic)];
        patches.sort_by_key(|(offset, _)| std::cmp::Reverse(*offset));
        patches
            .into_iter()
            .fold(s.to_owned(), |draft, (at, line)| insert(&draft, at, &line))
    }
}
