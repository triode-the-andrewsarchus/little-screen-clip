//! Index assignment trees in declaration order. A drawn connection is a new
//! operand (or a replaced terminal), never a link to a transient screen ID.
use super::syntax::{self, Edits, Syntax};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

const MAX_NODES: usize = 128;
pub const GATES: &[(&str, &str)] = &[
    ("&", "AND"),
    ("|", "OR"),
    ("^", "XOR"),
    ("~", "NOT"),
    ("~&", "NAND"),
    ("~|", "NOR"),
    ("~^", "XNOR"),
    ("buf1", "Buffer"),
    ("+", "Add"),
    ("-", "Subtract"),
    ("*", "Multiply"),
    ("/", "Divide"),
    ("%", "Remainder"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Input,
    Gate,
    Output,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub role: Role,
    pub span: Range<usize>,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    name_span: Range<usize>,
    path: Vec<usize>,
}

pub struct Circuit {
    pub nodes: Vec<Node>,
    pub inputs: BTreeSet<String>,
    outputs: BTreeMap<String, usize>,
    source: String,
    syntax: Syntax,
}

#[derive(Debug)]
pub enum Edit {
    Rename(String),
    /// Insert a gate in front of the current branch.
    Wrap(String, String),
    AddInput(String),
    AddOutput(String, String),
    /// Copy a subtree to an existing terminal, or append it to a gate.
    Connect(usize),
    /// Bypass a gate by selecting the child to retain.
    Keep(usize),
    MoveTo(usize),
    Remove,
}

pub fn unary(gate: &str) -> bool {
    matches!(gate, "~" | "buf1" | "INV" | "BUF")
}

fn configured(text: &str) -> Result<(), String> {
    if text.trim().is_empty() || text.len() > 4096 {
        return Err("Choose a nonempty signal or gate name up to 4096 bytes.".into());
    }
    Ok(())
}

impl Circuit {
    pub(super) fn read(source: &str, value: &Value, syntax: Syntax) -> Result<Self, String> {
        let mut doc = Self {
            nodes: vec![],
            inputs: BTreeSet::new(),
            outputs: BTreeMap::new(),
            source: source.into(),
            syntax,
        };
        let trees = value["assign"]
            .as_array()
            .ok_or("Missing logic assignments")?;
        for (index, tree) in trees.iter().enumerate() {
            let root = doc.branch(tree, None, &mut vec![index])?;
            let name = doc.nodes[root].name.clone();
            if doc.outputs.insert(name, root).is_some() {
                return Err("Resolve duplicate output names in Source.".into());
            }
        }
        for node in &doc.nodes {
            if node.role == Role::Input
                && !doc.outputs.contains_key(&node.name)
                && !matches!(node.name.as_str(), "0" | "1")
            {
                doc.inputs.insert(node.name.clone());
            }
        }
        Ok(doc)
    }

    fn branch(
        &mut self,
        value: &Value,
        parent: Option<usize>,
        path: &mut Vec<usize>,
    ) -> Result<usize, String> {
        if self.nodes.len() >= MAX_NODES {
            return Err("Use Source for logic trees above 128 nodes.".into());
        }
        let syntax = self.syntax.fields["assign"].at(path);
        let (node, start) = Node::read(value, syntax, parent, path)?;
        let index = self.nodes.len();
        self.nodes.push(node);
        if let Some(items) = value.as_array() {
            for (slot, item) in items.iter().enumerate().skip(start) {
                path.push(slot);
                let child = self.branch(item, Some(index), path)?;
                self.nodes[index].children.push(child);
                path.pop();
            }
        }
        Ok(index)
    }

    fn node(&self, index: usize) -> Result<&Node, String> {
        self.nodes
            .get(index)
            .ok_or_else(|| "Select an existing circuit node.".into())
    }

    fn append(&self, node: &Node, operand: String, edits: &mut Edits) -> Result<(), String> {
        if node.role != Role::Gate || unary(&node.name) {
            return Err("Choose a gate that accepts another input.".into());
        }
        self.syntax.fields["assign"]
            .at(&node.path)
            .append(edits, operand);
        Ok(())
    }

    /// Build one source transaction from a graphical logic operation.
    ///
    /// # Errors
    /// Rejects stale source, inconsistent arity, and changes which could
    /// silently remove an unrelated branch or overwrite formatted terminals.
    pub fn edit(&self, source: &str, index: usize, change: Edit) -> Result<String, String> {
        syntax::check(&self.source, source)?;
        let node = self.node(index)?;
        let mut edits = vec![];
        match change {
            Edit::Rename(name) => self.rename(node, &name, &mut edits),
            Edit::Wrap(gate, input) => node.wrap(&gate, &input, &mut edits),
            Edit::AddInput(name) => self.add(node, None, &name, &mut edits),
            Edit::AddOutput(name, input) => self.add(node, Some(&name), &input, &mut edits),
            Edit::Connect(other) => self.connect(node, self.node(other)?, &mut edits),
            Edit::Keep(child) => self.bypass(node, child, &mut edits),
            Edit::MoveTo(other) => self.swap(node, self.node(other)?, &mut edits),
            Edit::Remove => self.remove(node, &mut edits),
        }?;
        syntax::apply(source, edits)
    }

    fn bypass(&self, node: &Node, child: usize, edits: &mut Edits) -> Result<(), String> {
        if node.role != Role::Gate || !node.children.contains(&child) {
            return Err("Select a direct gate input to keep.".into());
        }
        let span = &self.nodes[child].span;
        edits.push((node.span.start..span.start, String::new()));
        edits.push((span.end..node.span.end, String::new()));
        Ok(())
    }

    fn add(
        &self,
        node: &Node,
        output: Option<&str>,
        input: &str,
        edits: &mut Edits,
    ) -> Result<(), String> {
        configured(input)?;
        if let Some(name) = output {
            configured(name)?;
            if self.outputs.contains_key(name) || input == name || self.inputs.contains(name) {
                return Err("Choose a distinct output name.".into());
            }
            let tree = serde_json::json!([name, input]);
            self.syntax.fields["assign"].append(edits, tree.to_string());
        } else {
            self.append(node, syntax::quote("", input), edits)?;
        }
        Ok(())
    }

    fn rename(&self, node: &Node, name: &str, edits: &mut Edits) -> Result<(), String> {
        configured(name)?;
        if node.role == Role::Gate && unary(name) && node.children.len() != 1 {
            return Err("A unary gate needs exactly one input.".into());
        }
        if node.role == Role::Output
            && name != node.name
            && (self.outputs.contains_key(name) || self.inputs.contains(name))
        {
            return Err("That name is already in use by another signal.".into());
        }
        let mut rename = |entry: &Node| {
            let span = entry.name_span.clone();
            edits.push((span.clone(), syntax::quote(&self.source[span], name)));
        };
        rename(node);
        if node.role == Role::Output {
            for reference in self
                .nodes
                .iter()
                .filter(|n| n.role == Role::Input && n.name == node.name)
            {
                rename(reference);
            }
        }
        Ok(())
    }

    fn connect(&self, source: &Node, destination: &Node, edits: &mut Edits) -> Result<(), String> {
        if destination.path.starts_with(&source.path) {
            return Err("Choose a destination outside the source branch.".into());
        }
        let operand = if source.role == Role::Output {
            syntax::quote("", &source.name)
        } else {
            self.source[source.span.clone()].to_owned()
        };
        match destination.role {
            Role::Input if destination.span == destination.name_span => {
                edits.push((destination.span.clone(), operand))
            }
            Role::Gate => self.append(destination, operand, edits)?,
            _ => {
                return Err("Drop on a simple input or a gate with room for another input.".into());
            }
        }
        Ok(())
    }

    fn swap(&self, a: &Node, b: &Node, edits: &mut Edits) -> Result<(), String> {
        if a.parent != b.parent {
            return Err("Swap inputs of the same gate.".into());
        }
        let spans = vec![a.span.clone(), b.span.clone()];
        syntax::rotate(&self.source, edits, spans, true);
        Ok(())
    }

    fn remove(&self, node: &Node, edits: &mut Edits) -> Result<(), String> {
        let (&slot, parent) = node.path.split_last().ok_or("Missing assignment path")?;
        if let Some(parent) = node.parent {
            let gate = &self.nodes[parent];
            if gate.role != Role::Gate || gate.children.len() <= 2 {
                return Err("Keep two inputs or bypass the gate.".into());
            }
        } else if self.outputs.len() <= 1
            || self
                .nodes
                .iter()
                .any(|n| n.role == Role::Input && n.name == node.name)
        {
            return Err("Keep one output and remove signal references first.".into());
        }
        self.syntax.fields["assign"]
            .at(parent)
            .remove(edits, slot..slot + 1);
        Ok(())
    }
}

impl Node {
    fn read(
        value: &Value,
        syntax: &Syntax,
        parent: Option<usize>,
        path: &[usize],
    ) -> Result<(Self, usize), String> {
        let (name, role, name_span, start) = if let Some(items) = value.as_array() {
            let start = 1 + usize::from(items.get(1).is_some_and(Value::is_object));
            let equals = items.first().and_then(Value::as_str) == Some("=");
            let label = if equals { start } else { 0 };
            let name = items
                .get(label)
                .and_then(Value::as_str)
                .ok_or("Use Source for complex assignment labels.")?;
            let role = if parent.is_none() {
                Role::Output
            } else if items.len() == start {
                Role::Input
            } else {
                Role::Gate
            };
            if equals && (parent.is_some() || items.len() != start + 2) {
                return Err("Use Source for nested named assignments.".into());
            }
            (
                name,
                role,
                syntax.items[label].span.clone(),
                start + usize::from(equals),
            )
        } else {
            if parent.is_none() {
                return Err("Each output needs an assignment tree.".into());
            }
            let name = value
                .as_str()
                .ok_or("Use Source for a non-string logic input.")?;
            (name, Role::Input, syntax.span.clone(), 0)
        };
        Ok((
            Self {
                name: name.into(),
                role,
                span: syntax.span.clone(),
                parent,
                children: vec![],
                name_span,
                path: path.to_vec(),
            },
            start,
        ))
    }

    fn wrap(&self, gate: &str, input: &str, edits: &mut Edits) -> Result<(), String> {
        if self.role == Role::Output || !GATES.iter().any(|(id, _)| *id == gate) {
            return Err("Select an input or gate to wrap.".into());
        }
        let end = if unary(gate) {
            "]".into()
        } else {
            configured(input)?;
            format!(", {}]", syntax::quote("", input))
        };
        let span = &self.span;
        edits.push((span.start..span.start, format!("[\"{gate}\", ")));
        edits.push((span.end..span.end, end));
        Ok(())
    }
}

impl Circuit {
    /// A local, single-bit probe. Unrecognized operations and feedback
    /// propagate an unknown value. Probing never changes the source.
    pub fn probe(&self, high: &BTreeSet<String>) -> Vec<Option<bool>> {
        let mut result = vec![None; self.nodes.len()];
        let mut visited = vec![false; self.nodes.len()];
        for index in 0..self.nodes.len() {
            self.visit(index, high, &mut result, &mut visited);
        }
        result
    }

    fn visit(
        &self,
        index: usize,
        high: &BTreeSet<String>,
        result: &mut [Option<bool>],
        visited: &mut [bool],
    ) -> Option<bool> {
        if visited[index] {
            return result[index];
        }
        visited[index] = true;
        let node = &self.nodes[index];
        let value = match node.role {
            Role::Input => match node.name.as_str() {
                "0" => Some(false),
                "1" => Some(true),
                _ => {
                    if let Some(&root) = self.outputs.get(&node.name) {
                        self.visit(root, high, result, visited)
                    } else {
                        Some(high.contains(&node.name))
                    }
                }
            },
            _ => {
                let values = node
                    .children
                    .iter()
                    .map(|&child| self.visit(child, high, result, visited))
                    .collect::<Option<Vec<_>>>()?;
                if node.role == Role::Output {
                    if values.len() == 1 {
                        Some(values[0])
                    } else {
                        None
                    }
                } else {
                    gate(&node.name, &values)
                }
            }
        };
        result[index] = value;
        value
    }
}

fn gate(name: &str, values: &[bool]) -> Option<bool> {
    let &first = values.first()?;
    let all = values.iter().all(|v| *v);
    let any = values.iter().any(|v| *v);
    let parity = values.iter().fold(false, |a, &b| a ^ b);
    match name {
        "&" | "and" | "AND" => Some(all),
        "|" | "or" | "OR" => Some(any),
        "^" | "xor" | "XOR" => Some(parity),
        "~&" | "NAND" => Some(!all),
        "~|" | "NOR" => Some(!any),
        "~^" | "XNOR" => Some(!parity),
        "~" | "INV" if values.len() == 1 => Some(!first),
        "buf1" | "BUF" if values.len() == 1 => Some(first),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Figure, for_edit};
    use super::*;

    fn read(source: &str) -> Circuit {
        let Figure::Logic(logic) = for_edit(source).unwrap() else {
            panic!()
        };
        logic
    }

    #[test]
    fn nested_assignment_links_preserve_attributes_comments_and_shared_output_names() {
        let source =
            "{assign:[['=', 'done', [ '&', {width:1}, 'a', /* signal */ 'b']],['q','done']]}";
        let doc = read(source);
        assert_eq!(doc.nodes[1].children, [2, 3]);
        let renamed = doc.edit(source, 0, Edit::Rename("enable".into())).unwrap();
        assert_eq!(renamed, source.replace("done", "enable"));
        let linked = doc.edit(source, 2, Edit::Connect(3)).unwrap();
        assert_eq!(linked, source.replace("'b'", "'a'"));
        let extra = doc.edit(source, 1, Edit::AddInput("mask".into())).unwrap();
        let extended = read(&extra);
        assert_eq!(extended.nodes[1].children.len(), 3);
        assert!(extra.contains("/* signal */"));
        let removed = extended.edit(&extra, 4, Edit::Remove).unwrap();
        assert_eq!(read(&removed).nodes[1].children.len(), 2);
        assert!(doc.edit(source, 1, Edit::Connect(2)).is_err());
        assert!(doc.edit(source, 0, Edit::Remove).is_err());
        assert!(doc.edit(&renamed, 1, Edit::Remove).is_err());
    }

    #[test]
    fn probing_a_branch_is_local_and_boolean_gates_propagate_through_named_references() {
        let source = "{assign:[['z',['&','a',['~','b']]],['q',['|','z','c']]]}";
        let doc = read(source);
        for mask in 0..8 {
            let mut high = BTreeSet::new();
            for (index, name) in ["a", "b", "c"].into_iter().enumerate() {
                if mask & (1 << index) != 0 {
                    high.insert(name.to_owned());
                }
            }
            let values = doc.probe(&high);
            assert_eq!(values[0], Some(mask & 3 == 1));
            assert_eq!(values[5], Some(mask & 3 == 1 || mask & 4 != 0));
        }
        let feedback = read("{assign:[['a','b'],['b','a']]}");
        assert_eq!(feedback.probe(&BTreeSet::new()), vec![None; 4]);
        assert!(doc.edit(source, 1, Edit::Rename("~".into())).is_err());
        let wrapped = doc
            .edit(source, 2, Edit::Wrap("^".into(), "invert".into()))
            .unwrap();
        let wrapped_doc = read(&wrapped);
        assert_eq!(wrapped_doc.nodes[2].name, "^");
        let plain = wrapped_doc.edit(&wrapped, 2, Edit::Keep(3)).unwrap();
        assert_eq!(plain, source);
    }
}
