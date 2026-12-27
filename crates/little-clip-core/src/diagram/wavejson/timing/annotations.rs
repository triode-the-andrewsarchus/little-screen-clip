//! WaveDrom node identifiers are global, including those on spacer lanes.
//! Reserve dangling edge endpoints too, so drawing a new link cannot cause
//! an unrelated, previously invisible connection to spring into existence.
use super::*;
use std::collections::BTreeMap;

/// Shapes implemented by the bundled WaveDrom arc renderer.
pub const SHAPES: &[&str] = &[
    "~>", "->", "-|->", "-|>", "|->", "-~>", "~->", "<->", "<~>", "<-~>", "<-|>", "<-|->", "-",
    "~", "-~", "~-", "-|", "|-", "-|-", "+",
];

#[derive(Clone, Debug, Copy, PartialEq, Eq)]
pub struct Cell {
    pub row: usize,
    pub index: usize,
}

#[derive(Clone, Debug)]
pub enum LinkEdit {
    /// Allocate any missing endpoint markers in the same transaction.
    Connect(Cell, Cell),
    Move(Cell, Cell),
    Marker(Cell, Option<u8>),
    Update(usize, String, String),
    Remove(usize),
}

#[derive(Clone, Debug)]
pub struct Edge {
    pub from: u8,
    pub to: u8,
    pub shape: String,
    pub label: String,
    pub span: Range<usize>,
}

impl Edge {
    fn parse(value: &Value, span: Range<usize>) -> Option<Self> {
        let text = value.as_str()?.trim();
        let token = text.split_whitespace().next()?;
        if token.len() < 3 || !token.is_ascii() {
            return None;
        }
        Some(Self {
            from: token.as_bytes()[0],
            to: token.as_bytes()[token.len() - 1],
            shape: token[1..token.len() - 1].into(),
            label: text[token.len()..].trim_start().into(),
            span,
        })
    }

    fn text(&self) -> String {
        let mut text = format!(
            "{}{}{}",
            char::from(self.from),
            self.shape,
            char::from(self.to)
        );
        if !self.label.is_empty() {
            text.push(' ');
            text.push_str(&self.label);
        }
        text
    }
}

impl Lane {
    pub fn marker(&self, index: usize) -> Option<u8> {
        self.nodes
            .as_bytes()
            .get(index)
            .copied()
            .filter(|&c| c != b'.')
    }
}

impl Document {
    pub(super) fn collect_edges(&mut self, value: Option<&Value>) {
        for (row, lane) in self.lanes.iter().enumerate() {
            for (index, id) in lane.nodes.bytes().enumerate() {
                if id != b'.' && self.locations.insert(id, Cell { row, index }).is_some() {
                    self.hidden.insert(id);
                }
            }
        }
        let Some(value) = value else { return };
        let Some(edges) = value.as_array().filter(|a| a.len() <= 512) else {
            self.plain_edges = false;
            return;
        };
        for (value, item) in edges.iter().zip(&self.syntax.fields["edge"].items) {
            let Some(edge) = Edge::parse(value, item.span.clone()) else {
                self.plain_edges = false;
                break;
            };
            self.reserved.extend([edge.from, edge.to]);
            self.edges.push(edge);
        }
    }

    pub fn location(&self, id: u8) -> Option<Cell> {
        self.locations
            .get(&id)
            .copied()
            .filter(|_| !self.hidden.contains(&id))
    }

    pub(super) fn connected(&self, id: u8) -> bool {
        self.edges
            .iter()
            .any(|edge| edge.from == id || edge.to == id)
    }

    fn endpoint(&self, cell: Cell) -> Result<Option<u8>, String> {
        let lane = self.lane(cell.row)?;
        if cell.index >= lane.samples.len() {
            return Err("Choose an existing source cell.".into());
        }
        let id = lane.marker(cell.index);
        if id.is_some_and(|id| self.location(id) != Some(cell)) {
            return Err("Resolve duplicate marker names in Source before linking.".into());
        }
        Ok(id)
    }

    fn edge(&self, index: usize) -> Result<&Edge, String> {
        self.edges
            .get(index)
            .ok_or_else(|| "Choose a connection.".into())
    }

    fn patch_edge(&self, edits: &mut Edits, edge: Edge) {
        let original = &self.source[edge.span.clone()];
        edits.push((edge.span.clone(), syntax::quote(original, &edge.text())));
    }

    pub(super) fn link(&self, change: LinkEdit, edits: &mut Edits) -> Result<(), String> {
        if !self.plain_edges {
            return Err("Use Source for custom or exceptionally large marker sets.".into());
        }
        match change {
            LinkEdit::Connect(a, b) => self.connect(a, b, edits)?,
            LinkEdit::Move(a, b) => {
                let marker = self.endpoint(a)?.ok_or("Select a marker to move.")?;
                if self.endpoint(b)?.is_some() {
                    return Err("That cell already has a marker.".into());
                }
                self.place(edits, &[(a, b'.'), (b, marker)]);
            }
            LinkEdit::Marker(at, name) => self.marker(at, name, edits)?,
            LinkEdit::Update(index, shape, label) => {
                if !SHAPES.contains(&shape.as_str()) {
                    return Err("Unknown connection style.".into());
                }
                let mut edge = self.edge(index)?.clone();
                edge.shape = shape;
                edge.label = label;
                self.patch_edge(edits, edge);
            }
            LinkEdit::Remove(index) => {
                self.edge(index)?;
                self.syntax.fields["edge"].remove(edits, index..index + 1);
            }
        }
        Ok(())
    }

    fn marker(&self, at: Cell, name: Option<u8>, edits: &mut Edits) -> Result<(), String> {
        let old = self.endpoint(at)?;
        if name == old {
            return Ok(());
        }
        if let Some(name) = name
            && (!name.is_ascii_alphanumeric() || self.reserved.contains(&name))
        {
            return Err("Use a unique single letter or digit for this marker.".into());
        }
        if let Some(old) = old
            && self.connected(old)
        {
            let name = name.ok_or("Remove or move connections before deleting this marker.")?;
            for edge in self.edges.iter().filter(|e| e.from == old || e.to == old) {
                let mut edge = edge.clone();
                if edge.from == old {
                    edge.from = name;
                }
                if edge.to == old {
                    edge.to = name;
                }
                self.patch_edge(edits, edge);
            }
        }
        self.place(edits, &[(at, name.unwrap_or(b'.'))]);
        Ok(())
    }

    fn connect(&self, a: Cell, b: Cell, edits: &mut Edits) -> Result<(), String> {
        if a == b {
            return Err("Drag to a different cell to create a connection.".into());
        }
        let mut unused = (b'a'..=b'z')
            .chain(b'A'..=b'Z')
            .chain(b'0'..=b'9')
            .filter(|c| !self.reserved.contains(c));
        let mut next = |cell| {
            self.endpoint(cell)?
                .or_else(|| unused.next())
                .ok_or_else(|| "No unused marker identifiers remain.".to_string())
        };
        let from = next(a)?;
        let to = next(b)?;
        if self.edges.iter().any(|e| e.from == from && e.to == to) {
            return Err("These markers are already connected.".into());
        }
        self.place(edits, &[(a, from), (b, to)]);
        let token = format!("\"{}~>{}\"", char::from(from), char::from(to));
        if let Some(array) = self.syntax.fields.get("edge") {
            array.append(edits, token);
        } else {
            self.syntax.set(edits, "edge", format!("[{token}]"));
        }
        Ok(())
    }

    fn place(&self, edits: &mut Edits, changes: &[(Cell, u8)]) {
        let mut nodes = BTreeMap::new();
        for &(at, id) in changes {
            let lane = &self.lanes[at.row];
            if lane.marker(at.index) == Some(id) {
                continue;
            }
            let text = nodes.entry(at.row).or_insert_with(|| lane.nodes.clone());
            if at.index >= text.len() {
                text.push_str(&".".repeat(at.index + 1 - text.len()));
            }
            text.replace_range(at.index..=at.index, &char::from(id).to_string());
        }
        for (row, text) in nodes {
            self.object(&self.lanes[row])
                .set_string(edits, &self.source, "node", &text);
        }
    }
}
