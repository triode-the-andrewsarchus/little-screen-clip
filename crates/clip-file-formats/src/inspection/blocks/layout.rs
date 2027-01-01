//! Normalize the three connection syntaxes without expanding ID references
//! into a copied tree. Walk "next" iteratively and recurse only into sockets.
use super::*;
use roxmltree::Node;
use serde_json::Map;
use std::collections::HashSet;

type Table = Map<String, Value>;
#[derive(Clone, Copy)]
enum Source<'a> {
    Xml(Node<'a, 'a>),
    Blockly(&'a Value),
    Scratch(&'a Table, &'a str),
}

struct Step<'a> {
    opcode: &'a str,
    fields: String,
    inputs: Vec<(&'a str, Source<'a>)>,
    next: Option<Source<'a>>,
}

impl<'a> Step<'a> {
    fn new(opcode: &'a str) -> Self {
        Self {
            opcode,
            fields: String::new(),
            inputs: vec![],
            next: None,
        }
    }
    fn field(&mut self, name: &str, value: &str) {
        if !self.fields.is_empty() {
            self.fields += " · ";
        }
        self.fields += name;
        self.fields += " = ";
        self.fields += value;
    }

    fn basic(block: &'a Value, key: &str) -> Result<Self, String> {
        let mut step = Self::new(block[key].as_str().ok_or("Missing block type")?);
        for (name, value) in entries(&block["fields"]) {
            let v = value.get(0).or_else(|| value.get("id")).unwrap_or(value);
            step.field(name, &scalar(v));
        }
        Ok(step)
    }

    fn blockly(block: &'a Value) -> Result<Self, String> {
        let socket = |v: &'a Value| {
            v.get("block")
                .filter(|v| v.is_object())
                .or_else(|| v.get("shadow"))
                .map(Source::Blockly)
        };
        let mut step = Self::basic(block, "type")?;
        for (name, input) in entries(&block["inputs"]) {
            if let Some(child) = socket(input) {
                step.inputs.push((name, child));
            }
        }
        // JSON object order is immaterial. Keep loop counts and conditions
        // ahead of their bodies even when DO sorts before TIMES.
        step.inputs
            .sort_by_key(|(key, _)| key.starts_with("DO") || *key == "ELSE");
        step.next = socket(&block["next"]);
        Ok(step)
    }

    fn xml(block: Node<'a, 'a>) -> Result<Self, String> {
        let mut step = Self::new(block.attribute("type").ok_or("Missing XML block type")?);
        for n in block.children().filter(Node::is_element) {
            let name = n.attribute("name").unwrap_or_default();
            let socket = || {
                n.children()
                    .find(|b| b.has_tag_name("block"))
                    .or_else(|| n.children().find(|b| b.has_tag_name("shadow")))
                    .map(Source::Xml)
            };
            match n.tag_name().name() {
                "field" | "comment" => step.field(name, n.text().unwrap_or_default()),
                "next" => step.next = socket(),
                "value" | "statement" => {
                    if let Some(child) = socket() {
                        step.inputs.push((name, child));
                    }
                }
                _ => {}
            }
        }
        Ok(step)
    }

    fn scratch(table: &'a Table, id: &str) -> Result<Self, String> {
        let block = table.get(id).ok_or("Dangling Scratch block")?;
        // Scratch stores standalone variable and list reporters as primitive
        // arrays, with their saved x and y in slots 3 and 4.
        if let Some(tag) = block.get(0).and_then(Value::as_u64) {
            let mut step = Self::new(match tag {
                12 => "data_variable",
                13 => "data_listcontents",
                _ => return Err("Unknown standalone Scratch value".into()),
            });
            step.field("Name", block[1].as_str().unwrap_or_default());
            return Ok(step);
        }
        let mut step = Self::basic(block, "opcode")?;
        if let Some(signature) = block["mutation"]["proccode"].as_str() {
            step.field("Procedure", signature);
        }
        for (name, input) in entries(&block["inputs"]) {
            // A shadow is a fallback. Only show the connected input when
            // both the connection and an obscured shadow were serialized.
            let value = &input[1];
            if let Some(child) = value.as_str() {
                step.inputs.push((name, Source::Scratch(table, child)));
            } else if let Some(literal) = value.get(1) {
                step.field(name, &scalar(literal));
            }
        }
        step.next = block["next"]
            .as_str()
            .map(|child| Source::Scratch(table, child));
        Ok(step)
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(_) | Value::Bool(_) => v.to_string(),
        _ => "…".into(),
    }
}

fn entries(v: &Value) -> impl Iterator<Item = (&String, &Value)> {
    v.as_object().into_iter().flatten()
}

#[derive(Default)]
struct Layout<'a> {
    visited: HashSet<&'a str>,
    bottom: f32,
}

impl<'a> Layout<'a> {
    fn step(&mut self, source: Source<'a>) -> Result<Step<'a>, String> {
        match source {
            Source::Xml(n) => Step::xml(n),
            Source::Blockly(v) => Step::blockly(v),
            Source::Scratch(table, id) => {
                if !self.visited.insert(id) {
                    return Err("Repeated Scratch block or cycle".into());
                }
                Step::scratch(table, id)
            }
        }
    }

    fn stack(
        &mut self,
        p: &mut Project,
        root: Source<'a>,
        x: Option<f32>,
        y: Option<f32>,
    ) -> Result<(), String> {
        let origin = [x.unwrap_or_default(), y.unwrap_or(self.bottom)];
        if origin.iter().any(|v| !v.is_finite() || v.abs() > 1e7) {
            return Err("Invalid stack position".into());
        }
        let end = self.chain(p, root, origin, "", 0)?;
        self.bottom = self.bottom.max(end + 20.);
        Ok(())
    }

    fn chain(
        &mut self,
        p: &mut Project,
        first: Source<'a>,
        [x, mut y]: [f32; 2],
        socket: &str,
        depth: u16,
    ) -> Result<f32, String> {
        if depth > 40 {
            return Err("Too many nested inputs".into());
        }
        let mut next = Some(first);
        let mut inlet = socket;
        while let Some(source) = next {
            let step = self.step(source)?;
            let index = place(p, &step, [x, y], inlet)?;
            y += 30.;
            for (name, child) in step.inputs {
                y = self.chain(p, child, [x + 24., y + 3.], name, depth + 1)?;
            }
            if p.blocks.bricks[index].nested {
                y += 13.;
                p.blocks.bricks[index].size[1] = y - p.blocks.bricks[index].pos[1];
            }
            next = step.next;
            inlet = "";
        }
        Ok(y)
    }
}

/// Count reachable nodes and their connections without placing bricks,
/// loading costumes and sounds, or composing the Scratch stage.
pub fn connection_counts(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<[usize; 2], String> {
    if ext == "sb3" {
        return scratch_counts(file, cancel);
    }
    let mut stats = [0, 0];
    let data = bytes(file, 8 << 20)?;
    let text = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    if text.trim_ascii_start().starts_with(b"<") {
        let doc = crate::xml(text)?;
        let root = doc.root_element();
        if !root.has_tag_name("xml") {
            return Err("Expected Blockly XML".into());
        }
        let roots = root
            .children()
            .filter(|n| n.has_tag_name("block"))
            .map(Source::Xml);
        count(roots, cancel, &mut stats)?;
    } else {
        let doc = json(text)?;
        if let Some(roots) = workspace(&doc) {
            count(roots.iter().map(Source::Blockly), cancel, &mut stats)?;
        } else if let Visual::Graph(g) = graph::workflow(&doc, cancel)?.visual {
            return Ok([g.nodes.len(), g.edges.len()]);
        }
    }
    if stats[0] == 0 {
        return Err("No program blocks".into());
    }
    Ok(stats)
}

fn scratch_counts(file: &File, cancel: &AtomicBool) -> Result<[usize; 2], String> {
    let mut stats = [0, 0];
    let (_, doc) = scratch::open(file)?;
    for actor in scratch::actors(&doc)? {
        let table = actor["blocks"]
            .as_object()
            .ok_or("Missing Scratch blocks")?;
        let roots = table
            .iter()
            .filter_map(|(id, block)| origin(block).map(|_| Source::Scratch(table, id)));
        count(roots, cancel, &mut stats)?;
    }
    Ok(stats)
}

fn count<'a>(
    roots: impl Iterator<Item = Source<'a>>,
    cancel: &AtomicBool,
    [nodes, links]: &mut [usize; 2],
) -> Result<(), String> {
    // Scratch IDs are local to each actor. Reuse the layout's cycle and
    // shadow handling, with an explicit stack for deeply nested XML.
    let mut layout = Layout::default();
    let mut stack = Vec::new();
    for root in roots {
        stack.push(root);
        while let Some(source) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Program inventory cancelled".into());
            }
            if *nodes >= 100_000 {
                return Err("Program exceeds block budget".into());
            }
            let step = layout.step(source)?;
            *nodes += 1;
            *links += step.inputs.len() + usize::from(step.next.is_some());
            stack.extend(step.next);
            stack.extend(step.inputs.into_iter().map(|(_, child)| child));
        }
    }
    Ok(())
}

fn place(p: &mut Project, step: &Step, pos: [f32; 2], socket: &str) -> Result<usize, String> {
    let actor = p
        .blocks
        .actors
        .last()
        .map(|a| p.report.rows[a.row].name.as_str())
        .unwrap_or("Workspace");
    let kind = step
        .opcode
        .split_once('_')
        .map_or("block", |(category, _)| category);
    let category: String = kind.chars().take(32).collect();
    let prefix = if socket.is_empty() {
        String::new()
    } else {
        format!("{socket} › ")
    };
    let title = match step.opcode {
        "event_whenflagclicked" => "When green flag clicked".into(),
        "event_whenkeypressed" => "When key pressed".into(),
        "event_whenthisspriteclicked" => "When this sprite clicked".into(),
        "motion_movesteps" => "Move".into(),
        "control_repeat" | "controls_repeat_ext" => "Repeat".into(),
        "control_wait" => "Wait".into(),
        "control_if" | "controls_if" => "If".into(),
        "looks_say" => "Say".into(),
        "text_print" => "Print".into(),
        other => other.replace('_', " "),
    };
    let detail = format!("{actor}\n{prefix}{}\n{}", step.opcode, step.fields);
    let row = p.row(
        &title,
        &format!("{actor} · {} · {}", step.opcode, step.fields),
        &detail,
    )?;
    let text = format!("{prefix}{title}  {}", step.fields);
    let mut label: String = text.chars().take(50).collect();
    if label.len() < text.len() {
        label.push('…');
    }
    let width = (label.chars().count() as f32 * 7.4 + 24.).max(88.);
    let index = p.blocks.bricks.len();
    p.blocks.bricks.push(Brick {
        row,
        pos,
        size: [width, 30.],
        label,
        category,
        nested: !step.inputs.is_empty(),
    });
    Ok(index)
}

fn coord(v: &Value, key: &str) -> Option<f32> {
    v[key].as_f64().map(|v| v as f32)
}

fn origin(block: &Value) -> Option<[Option<f32>; 2]> {
    if block.is_object()
        && block["topLevel"]
            .as_bool()
            .unwrap_or_else(|| block["parent"].is_null())
    {
        return Some(["x", "y"].map(|k| coord(block, k)));
    }
    if matches!(block[0].as_u64(), Some(12 | 13)) {
        return Some([3usize, 4].map(|i| block[i].as_f64().map(|n| n as f32)));
    }
    None
}

pub(super) fn blockly(roots: &[Value], cancel: &AtomicBool) -> Result<Inspection, String> {
    let mut p = Project::new("Blockly", cancel);
    let mut layout = Layout::default();
    for root in roots {
        layout.stack(
            &mut p,
            Source::Blockly(root),
            coord(root, "x"),
            coord(root, "y"),
        )?;
    }
    p.finish()
}

pub(super) fn xml(data: &[u8], cancel: &AtomicBool) -> Result<Inspection, String> {
    let doc = crate::xml(data)?;
    let mut p = Project::new("Blockly", cancel);
    let mut layout = Layout::default();
    let root = doc.root_element();
    if !root.has_tag_name("xml") {
        return Err("Expected Blockly XML".into());
    }
    for b in root.children().filter(|n| n.has_tag_name("block")) {
        let position = |k: &str| b.attribute(k).and_then(|s| s.parse::<f32>().ok());
        layout.stack(&mut p, Source::Xml(b), position("x"), position("y"))?;
    }
    p.finish()
}

pub(super) fn scripts(p: &mut Project, actor: &Value) -> Result<(), String> {
    let table = actor["blocks"]
        .as_object()
        .ok_or("Missing Scratch blocks")?;
    let mut layout = Layout::default();
    for (id, block) in table {
        if let Some([x, y]) = origin(block) {
            layout.stack(p, Source::Scratch(table, id), x, y)?;
        }
    }
    if table.iter().any(|(id, b)| {
        b.is_object() && !layout.visited.contains(id.as_str()) && b["shadow"] != true
    }) {
        p.report.limited = true;
    }
    Ok(())
}
