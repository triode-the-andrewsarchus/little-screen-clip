//! D2 uses paths for both elements and properties. Resolve unquoted
//! ancestors and keys in their authored scope. A label is independent of
//! its key, even when a key occurs in several statements or a chain.
use super::*;
use canvas::{Tip, View};
use clip_diagrams::diagram::d2_source::{self, Part, Statement, Value};

mod edit;
mod members;
#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Tools {
    pub omitted: usize,
    pub arrow: Arrow,
    pub dashed: bool,
    edges: Vec<Edge>,
    pub field_name: String,
    pub field_type: String,
}

struct Edge {
    label_at: usize,
    block: Option<Range<usize>>,
    dashed: Option<Range<usize>>,
    arrow: Arrow,
    shared: bool,
    fixed: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Arrow {
    #[default]
    Forward,
    Reverse,
    Both,
    Line,
}
impl Arrow {
    fn read(s: &str) -> Option<Self> {
        Some(match s {
            "->" => Self::Forward,
            "<-" => Self::Reverse,
            "<->" => Self::Both,
            "--" => Self::Line,
            _ => return None,
        })
    }
    pub(super) fn endpoints<T>(self, a: T, b: T) -> (T, T) {
        if self == Self::Reverse {
            (b, a)
        } else {
            (a, b)
        }
    }
}

pub(super) fn parse(source: &str) -> Result<Graph, String> {
    let doc = d2_source::capture(source)?;
    let mut graph = Graph::blank(Format::D2, false, source.len());
    graph.flow = Direction::Down;
    graph.d2.omitted = doc.omitted;
    for row in &doc.statements {
        graph.d2_row(source, None, row)?;
    }
    graph.fold_members(source)?;
    graph.enforce_limits()?;
    graph.decorate(source)?;
    Ok(graph)
}

fn property(path: &[Part]) -> String {
    path.iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(".")
        .to_ascii_lowercase()
}

fn standalone(s: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let line = drawing::entry_line(s, range.clone())?;
    s[range.end..line.end].trim().is_empty().then_some(line)
}

impl Graph {
    fn resolve(
        &mut self,
        mut parent: Option<usize>,
        path: &[Part],
    ) -> Result<Option<usize>, String> {
        for part in path {
            if part.spelling == "_" {
                parent = self.nodes[parent.ok_or("Cannot go above the root diagram.")?].parent;
                continue;
            }
            let id = match parent {
                Some(i) => format!("{}.{}", self.nodes[i].id, part.spelling),
                None => part.spelling.clone(),
            };
            if let Some(i) = self
                .nodes
                .iter()
                .position(|n| n.parent == parent && n.key.eq_ignore_ascii_case(&part.name))
            {
                parent = Some(i);
            } else {
                self.nodes.push(Node {
                    id,
                    key: part.name.clone(),
                    parent,
                    name: part.name.clone(),
                    ..Default::default()
                });
                if self.nodes.len() > 576 {
                    return Err(
                        "Use Source for D2 diagrams with more than 576 elements and fields.".into(),
                    );
                }
                parent = Some(self.nodes.len() - 1);
            }
        }
        Ok(parent)
    }

    fn d2_row(&mut self, s: &str, scope: Option<usize>, row: &Statement) -> Result<(), String> {
        let split = row
            .path
            .iter()
            .position(|p| p.reserved)
            .unwrap_or(row.path.len());
        let (parts, props) = row.path.split_at(split);
        let owner = self.resolve(scope, parts)?;
        if !props.is_empty() {
            self.d2_property(owner, row, &property(props));
        } else if !row.edges.is_empty() {
            self.d2_chain(s, owner, row)?;
        } else if let Some(i) = owner {
            self.nodes[i].declaration(row);
            for child in &row.children {
                self.d2_row(s, Some(i), child)?;
            }
        }
        Ok(())
    }

    fn d2_property(&mut self, owner: Option<usize>, row: &Statement, key: &str) {
        if matches!(key, "layers" | "scenarios" | "steps") {
            self.d2.omitted += 1;
            return;
        }
        if let Some(i) = owner {
            self.nodes[i].property(key, row);
        } else if key == "direction"
            && let Some(value) = &row.value
        {
            self.flow = Direction::parse(&value.text);
            self.direction = Some(value.range.clone());
        }
    }

    fn d2_chain(&mut self, s: &str, scope: Option<usize>, row: &Statement) -> Result<(), String> {
        let caption = row
            .children
            .iter()
            .find(|r| property(&r.path) == "label")
            .and_then(|r| r.value.as_ref())
            .or(row.value.as_ref());
        for part in &row.edges {
            let Some(arrow) = Arrow::read(&s[part.operator.clone()]) else {
                self.d2.omitted += 1;
                continue;
            };
            let a = self
                .resolve(scope, &part.left)?
                .ok_or("Missing start element.")?;
            let b = self
                .resolve(scope, &part.right)?
                .ok_or("Missing destination.")?;
            let (from, to) = arrow.endpoints(a, b);
            let shared = row.edges.len() > 1;
            self.links.push(Link {
                from,
                to,
                operator: Some(part.operator.clone()),
                props: Properties {
                    stroke: style_span(&row.children, "stroke"),
                    ..Default::default()
                },
                range: row.span.clone(),
                label: caption.map_or("", |v| v.text.as_str()).into(),
                span: caption.map(|v| v.range.clone()),
                line: if shared {
                    None
                } else {
                    standalone(s, &row.span)
                },
                ..Default::default()
            });
            self.d2.edges.push(Edge {
                label_at: row.label_at,
                block: row.block.clone(),
                arrow,
                shared,
                dashed: style_span(&row.children, "stroke-dash"),
                fixed: caption.is_some_and(|v| !v.literal),
            });
            if self.links.len() > 256 {
                return Err("Use Source for D2 diagrams with more than 256 connections.".into());
            }
        }
        Ok(())
    }
}

fn style_span(children: &[Statement], key: &str) -> Option<Range<usize>> {
    children
        .iter()
        .rev()
        .find_map(|child| match property(&child.path).as_str() {
            "style" => style_span(&child.children, key),
            p if p.strip_prefix("style.").unwrap_or(p) == key => {
                child.value.as_ref().map(|v| v.range.clone())
            }
            _ => None,
        })
}

impl Node {
    fn declaration(&mut self, row: &Statement) {
        self.line = Some(row.span.clone());
        if let Some(value) = &row.value {
            self.display(value);
        }
    }
    fn display(&mut self, value: &Value) {
        self.name = value.text.clone();
        self.span = Some(value.range.clone());
        self.fixed_label = !value.literal;
    }
    fn property(&mut self, key: &str, row: &Statement) {
        if key == "style" {
            for child in &row.children {
                self.property(&format!("style.{}", property(&child.path)), child);
            }
        }
        let Some(value) = row.value.as_ref() else {
            return;
        };
        match key {
            "label" => self.display(value),
            "constraint" => self.constraint = value.text.clone(),
            "shape" => self.props.shape = Some(value.range.clone()),
            "style.fill" => self.props.fill = Some(value.range.clone()),
            "style.stroke" => self.props.stroke = Some(value.range.clone()),
            _ => {}
        }
    }
}

impl Tools {
    pub(super) fn wire(&self, s: &str, i: usize, wire: &mut Wire) {
        let edge = &self.edges[i];
        match edge.arrow {
            Arrow::Both => wire.tips = [Tip::Arrow; 2],
            Arrow::Line => wire.tips = [Tip::Line; 2],
            _ => {}
        }
        wire.dashed = edge.dashed(s);
    }
}
