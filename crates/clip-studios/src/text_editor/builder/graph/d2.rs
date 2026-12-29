//! D2 uses paths for both elements and properties. Resolve unquoted
//! ancestors and keys in their authored scope. A label is independent of
//! its key, even when a key occurs in several statements or a chain.
use super::*;
use canvas::View;
use clip_diagrams::diagram::d2_source::{self, Part, Statement, Value};

mod edit;
mod members;
mod native;
pub(super) use native::Native;
mod panel;
mod paths;
mod tools;
use edit::quoted_text;
pub(super) use edit::valid;
pub(super) const CHOICES: &[(&str, &str)] = &[
    ("Box", "rectangle"),
    ("Decision", "diamond"),
    ("Storage", "cylinder"),
    ("Person", "person"),
    ("Group", "package"),
    ("Page", "page"),
    ("Step", "step"),
    ("Hexagon", "hexagon"),
    ("Table", "sql_table"),
    ("Class", "class"),
    ("Ellipse", "oval"),
    ("Input", "parallelogram"),
    ("Circle", "circle"),
    ("Queue", "queue"),
    ("Callout", "callout"),
    ("Report", "document"),
];
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_paths;

#[derive(Default)]
pub(super) struct Tools {
    native: native::Native,
    references: Vec<paths::Usage>,
    indirect: bool,
    computed: std::collections::HashSet<usize>,
    pub fit_inset: f64,
    constraints: std::collections::HashMap<String, Option<Range<usize>>>,
    pub omitted: usize,
    pub groups: Vec<bool>,
    pub member_key: String,
    edges: Vec<Edge>,
    pub field_name: String,
    pub field_type: String,
}

struct Edge {
    ends: paths::Ends,
    label_at: usize,
    block: Option<Range<usize>>,
    dashed: Option<Range<usize>>,
    shared: bool,
    fixed: bool,
}

pub(super) fn parse(source: &str) -> Result<Graph, String> {
    let doc = d2_source::capture(source)?;
    let mut graph = Graph::blank(Format::D2, false, source.len());
    graph.flow = Direction::Down;
    graph.d2.omitted = doc.omitted;
    graph.d2.indirect = source.contains("${");
    graph.d2.inspect_values(&doc.statements);
    if doc.default_margin {
        graph.d2.fit_inset = d2_source::DEFAULT_PAD - 16.;
    }
    for row in &doc.statements {
        graph.d2_row(source, None, row)?;
    }
    // Changing edge identity would invalidate indexed attributes and
    // could redirect styles belonging to a later parallel connection.
    if graph.d2.omitted != 0 {
        for link in &mut graph.links {
            link.line = None;
            link.operator = None;
        }
    }
    graph.fold_members(source)?;
    graph.enforce_limits()?;
    graph.decorate(source)?;
    graph.d2.groups = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            Properties::text(source, &n.props.shape) == "package"
                || graph.nodes.iter().any(|kid| kid.parent == Some(i))
        })
        .collect();
    graph.d2.native = native::Native::index(&graph, source).unwrap_or_default();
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
        let scope = parent;
        for part in path {
            if part.spelling == "_" {
                parent = self.nodes[parent.ok_or("Cannot go above the root diagram.")?].parent;
                continue;
            }
            let id = match parent {
                Some(i) => format!("{}.{}", self.nodes[i].id, part.spelling),
                None => part.spelling.clone(),
            };
            if id.len() > 4096 {
                return Err("Use Source for D2 element paths longer than 4096 bytes.".into());
            }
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
            self.d2.reference(
                parent.unwrap(),
                scope,
                path[0].range.start,
                part.range.clone(),
            );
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
            if key == "constraint" {
                let span = row
                    .value
                    .as_ref()
                    .filter(|v| v.literal)
                    .map(|v| v.range.clone());
                self.d2.constraints.insert(self.nodes[i].id.clone(), span);
            }
            self.d2.indirect |= matches!(key, "near" | "link");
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
            if part.left.iter().chain(&part.right).any(|p| p.reserved) {
                return Err("Quote a reserved word to use it as an endpoint in D2.".into());
            }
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
                arrow,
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
                ends: paths::Ends::read(scope, part)?,
                label_at: row.label_at,
                block: row.block.clone(),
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
            "constraint" => self.constraint = value.text.replace('-', "_"),
            "shape" => self.props.shape = Some(value.range.clone()),
            "style.fill" => self.props.fill = Some(value.range.clone()),
            "style.stroke" => self.props.stroke = Some(value.range.clone()),
            _ => {}
        }
    }
}

impl Tools {
    fn inspect_values(&mut self, rows: &[Statement]) {
        for row in rows {
            if let Some(value) = &row.value
                && !value.literal
            {
                self.computed.insert(value.range.start);
            }
            self.inspect_values(&row.children);
        }
    }

    pub(super) fn locked(&self, field: &Option<Range<usize>>) -> bool {
        field
            .as_ref()
            .is_some_and(|span| self.computed.contains(&span.start))
    }

    pub(super) fn wire(&self, s: &str, i: usize, wire: &mut Wire) {
        let edge = &self.edges[i];
        wire.dashed = edge.dashed(s);
    }
}
