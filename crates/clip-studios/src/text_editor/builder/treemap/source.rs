//! Match typed, flat Mermaid records to their selected source tokens.
//! The synthetic root at index 0 collects all top-level sections and items.
use super::*;
use clip_diagrams::diagram::mermaid_source::{Model, families::treemap::TreemapNode};
use std::collections::BTreeMap;

const AMBIGUOUS: &str = "Use Source for ambiguous entries or multiline treemap labels.";
pub(super) const LIMIT: usize = 512;
pub(super) const DEPTH: usize = 24;

#[derive(Default)]
pub(super) struct Node {
    pub name: String,
    pub indent: String,
    pub line: Range<usize>,
    pub label: Range<usize>,
    pub value: Option<Range<usize>>,
    pub class: Option<Range<usize>>,
    pub parent: usize,
    pub children: Vec<usize>,
    pub end: usize,
    pub depth: usize,
    pub color: usize,
}

impl Node {
    pub fn group(&self) -> bool {
        self.value.is_none()
    }

    pub fn content_end(&self) -> usize {
        self.value.as_ref().unwrap_or(&self.label).end
    }

    fn declaration(s: &str, payload: Range<usize>) -> Result<Self, &'static str> {
        let label = payload.start.checked_sub(1).ok_or(AMBIGUOUS)?..payload.end + 1;
        let quoted = s.get(label.clone()).ok_or(AMBIGUOUS)?;
        if !quoted.starts_with(['"', '\''])
            || quoted.as_bytes().first() != quoted.as_bytes().last()
            || quoted.contains(['\n', '\r'])
        {
            return Err(AMBIGUOUS);
        }
        let line = drawing::entry_line(s, label.clone()).ok_or(AMBIGUOUS)?;
        Ok(Self {
            name: s.get(payload).ok_or(AMBIGUOUS)?.to_owned(),
            indent: s[line.start..label.start].into(),
            line,
            label,
            ..Default::default()
        })
    }

    fn verify(&self, s: &str, item: &TreemapNode) -> Result<u64, &'static str> {
        let class = self.class.as_ref().map(|r| &s[r.clone()]);
        if item.name != self.name
            || class != item.class_selector.as_deref()
            || item.children.is_some() != self.group()
        {
            return Err(AMBIGUOUS);
        }
        match (&self.value, &item.value) {
            (None, None) => Ok(0),
            (Some(range), Some(value)) => {
                let literal = &s[range.clone()];
                let weight = weights::read(literal)?;
                if literal.replace(',', "").parse::<f64>().ok() != value.as_f64() {
                    return Err(AMBIGUOUS);
                }
                Ok(weight)
            }
            _ => Err(AMBIGUOUS),
        }
    }
}

pub(super) struct Document {
    pub source: String,
    pub nodes: Vec<Node>,
    pub classes: BTreeMap<String, Option<Color32>>,
    pub weights: Vec<u64>,
    pub title: Option<String>,
    pub step: String,
}

impl Document {
    pub fn read(s: &str) -> Result<Self, String> {
        let (model, mut facts) = little_clip_core::diagram::mermaid::capture(s, "treemap")?;
        let Model::Treemap(map) = model else {
            return Err(AMBIGUOUS.into());
        };
        if map.nodes.len() > LIMIT {
            return Err(format!("Use Source for treemaps above {LIMIT} entries."));
        }
        facts.symbols.sort_by_key(|f| f.selection.start);
        let spans = facts
            .symbols
            .into_iter()
            .filter_map(|f| Some((f.detail?, f.selection.start..f.selection.end)));
        let mut nodes = declarations(s, spans)?;
        if nodes.len() != map.nodes.len() + 1 {
            return Err(AMBIGUOUS.into());
        }
        let mut weights = vec![0; nodes.len()];
        for (i, item) in std::iter::once(&map.root).chain(&map.nodes).enumerate() {
            if i > 0 {
                weights[i] = nodes[i].verify(s, item)?;
            }
            connect(&mut nodes, i, item.children.as_deref().unwrap_or_default())?;
        }
        let step = index_branches(&mut nodes)?;
        let classes =
            map.classes
                .into_iter()
                .map(|(name, style)| {
                    let fill = style.styles.iter().rev().find_map(|s| {
                        Color32::from_hex(s.trim().strip_prefix("fill:")?.trim()).ok()
                    });
                    (name, fill)
                })
                .collect();
        let mut doc = Self {
            source: s.into(),
            nodes,
            classes,
            weights: Vec::new(),
            title: map.title,
            step,
        };
        doc.total(&mut weights)?;
        doc.weights = weights;
        Ok(doc)
    }

    pub fn class(&self, i: usize) -> Option<&str> {
        self.nodes[i]
            .class
            .as_ref()
            .map(|r| &self.source[r.clone()])
    }

    pub fn descendants(&self, i: usize) -> Range<usize> {
        i..self.nodes[i].end
    }

    pub fn block(&self, i: usize) -> Range<usize> {
        let n = &self.nodes[i];
        n.line.start..self.nodes[n.end - 1].line.end
    }

    pub fn indentation(&self, parent: usize) -> String {
        let n = &self.nodes[parent];
        n.children.first().map_or_else(
            || format!("{}{}", n.indent, self.step),
            |&i| self.nodes[i].indent.clone(),
        )
    }

    pub fn path(&self, mut id: usize) -> Vec<usize> {
        let mut path = vec![id];
        while id != 0 {
            id = self.nodes[id].parent;
            path.push(id);
        }
        path.reverse();
        path
    }
}

fn declarations(
    s: &str,
    spans: impl Iterator<Item = (String, Range<usize>)>,
) -> Result<Vec<Node>, &'static str> {
    let (_, header) = mermaid_header(s).ok_or(AMBIGUOUS)?;
    let mut nodes = vec![Node {
        name: "All".into(),
        line: header,
        ..Default::default()
    }];
    for (detail, value) in spans {
        match detail.as_str() {
            "treemap section" | "treemap leaf" => nodes.push(Node::declaration(s, value)?),
            "treemap class selector" => set_token(s, nodes.last_mut().unwrap(), value, true)?,
            "treemap value" => set_token(s, nodes.last_mut().unwrap(), value, false)?,
            _ => (),
        }
    }
    Ok(nodes)
}

fn set_token(s: &str, n: &mut Node, range: Range<usize>, class: bool) -> Result<(), &'static str> {
    if n.label.is_empty()
        || s.get(range.clone()).is_none()
        || range.start < n.label.end
        || range.end > n.line.end
    {
        return Err(AMBIGUOUS);
    }
    let slot = if class { &mut n.class } else { &mut n.value };
    if slot.replace(range).is_some() {
        return Err(AMBIGUOUS);
    }
    Ok(())
}

fn connect(nodes: &mut [Node], parent: usize, children: &[usize]) -> Result<(), &'static str> {
    let depth = nodes[parent].depth + 1;
    for &raw in children {
        let i = raw + 1;
        let child = nodes.get_mut(i).ok_or(AMBIGUOUS)?;
        if i <= parent || child.depth != 0 {
            return Err(AMBIGUOUS);
        }
        if depth > DEPTH {
            return Err("Use Source for treemaps deeper than 24 levels.");
        }
        child.parent = parent;
        child.depth = depth;
        nodes[parent].children.push(i);
    }
    Ok(())
}

fn index_branches(nodes: &mut [Node]) -> Result<String, &'static str> {
    let mut step = None;
    let mut color = 0;
    for i in 0..nodes.len() {
        let node = &nodes[i];
        if i != 0 && (node.depth == 0 || nodes[i - 1].line.end > node.line.start) {
            return Err(AMBIGUOUS);
        }
        if i != 0 && !node.children.is_empty() && step.is_none() {
            step = nodes[node.children[0]]
                .indent
                .strip_prefix(&node.indent)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        nodes[i].color = if node.parent == 0 || node.group() {
            color += usize::from(i != 0);
            color.saturating_sub(1)
        } else {
            nodes[node.parent].color
        };
    }
    for i in (0..nodes.len()).rev() {
        let mut end = i + 1;
        for &child in &nodes[i].children {
            if child != end {
                return Err(AMBIGUOUS);
            }
            end = nodes[child].end;
        }
        nodes[i].end = end;
    }
    Ok(step.unwrap_or_else(|| "  ".into()))
}
