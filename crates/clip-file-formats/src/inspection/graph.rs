//! Passive graph readers. Coordinates come from saved patches or an outline layout.
mod flows;
pub(super) mod godot;
mod max;
mod mind;
mod patch;
use super::*;
pub(super) use flows::{detect, workflow};
pub(super) use max::patcher;
use std::collections::HashMap;

#[derive(Default)]
pub struct Graph {
    /// The number of metadata rows preceding a searchable file inventory.
    pub inventory_start: Option<usize>,
    pub nodes: Vec<Node>,
    pub edges: Vec<(usize, usize)>,
    /// Outlet and inlet numbers for wired diagrams, in edge order.
    pub jacks: Vec<[u16; 2]>,
    pub sheets: Vec<String>,
}
pub struct Node {
    pub ports: [u16; 2],
    pub size: Option<[f32; 2]>,
    pub scene: Option<[f32; 2]>,
    pub target: Option<usize>,
    pub sheet: usize,
    pub parent: Option<usize>,
    pub pos: [f32; 2],
}
impl Graph {
    pub(super) fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<Node>()
            + self.edges.capacity() * size_of::<(usize, usize)>()
            + self.jacks.capacity() * size_of::<[u16; 2]>()
            + self.sheets.iter().map(String::capacity).sum::<usize>()
    }
}
pub(super) struct Diagram {
    report: Report,
    graph: Graph,
    sheet: usize,
    ids: HashMap<String, usize>,
}
impl Diagram {
    pub(super) fn new(name: &str) -> Self {
        Self {
            report: Report::new(name),
            graph: Graph::default(),
            sheet: 0,
            ids: HashMap::new(),
        }
    }
    pub(super) fn sheet(&mut self, title: &str) -> Result<usize, String> {
        let i = self.graph.sheets.len();
        if i >= 256 {
            return Err("Sheet limit reached".into());
        }
        self.sheet = i;
        self.graph.sheets.push(title.chars().take(128).collect());
        Ok(i)
    }
    pub(super) fn node(
        &mut self,
        label: &str,
        kind: &str,
        detail: &str,
        parent: Option<usize>,
        pos: Option<[f32; 2]>,
    ) -> Result<usize, String> {
        if !self.report.row(label, kind, detail) {
            return Err("Diagram exceeds record budget".into());
        }
        let i = self.graph.nodes.len();
        let x = parent.map_or(0., |p| self.graph.nodes[p].pos[0] + 190.);
        let pos = pos.unwrap_or([x, i as f32 * 42.]);
        if pos.iter().any(|v| !v.is_finite() || v.abs() > 1e8) {
            return Err("Invalid diagram coordinate".into());
        }
        self.graph.nodes.push(Node {
            ports: [0, 0],
            size: None,
            scene: None,
            target: None,
            sheet: self.sheet,
            parent,
            pos,
        });
        if let Some(p) = parent {
            self.edge(p, i)?;
        }
        Ok(i)
    }
    pub(super) fn edge(&mut self, a: usize, b: usize) -> Result<(), String> {
        if self.graph.edges.len() >= 50000 {
            return Err("Too many connections".into());
        }
        self.graph.edges.push((a, b));
        Ok(())
    }
    fn cable(&mut self, a: usize, out: usize, b: usize, input: usize) -> Result<(), String> {
        self.wire(a, [out, input], b, [out.to_string(), input.to_string()])
    }

    fn wire(
        &mut self,
        a: usize,
        [out, input]: [usize; 2],
        b: usize,
        [from, to]: [String; 2],
    ) -> Result<(), String> {
        if out >= 4096 || input >= 4096 {
            return Err("Port number exceeds diagram limit".into());
        }
        self.edge(a, b)?;
        self.graph.jacks.push([out as u16, input as u16]);
        let source = &mut self.graph.nodes[a].ports[1];
        *source = (*source).max(out as u16 + 1);
        let destination = &mut self.graph.nodes[b].ports[0];
        *destination = (*destination).max(input as u16 + 1);
        for (node, link) in [
            (a, format!("\nOutlet {from} → #{} inlet {to}", b + 1)),
            (b, format!("\nInlet {to} ← #{} outlet {from}", a + 1)),
        ] {
            let detail = &mut self.report.rows[node].detail;
            if detail.len() < 4096 && self.report.text_bytes + link.len() <= MAX_TEXT {
                self.report.text_bytes += link.len();
                detail.push_str(&link);
            } else {
                self.report.limited = true;
            }
        }
        Ok(())
    }
    pub(super) fn finish(mut self) -> Result<Report, String> {
        if self.graph.nodes.is_empty() {
            return Err("No viewable nodes".into());
        }
        self.report.summary = format!(
            "{} nodes · {} links · {} sheets",
            self.graph.nodes.len(),
            self.graph.edges.len(),
            self.graph.sheets.len()
        );
        self.report.visual = Visual::Graph(Box::new(self.graph));
        Ok(self.report)
    }
}
/// Resolve the patch's own object IDs and wires, including nested canvases.
/// Both native parsers are passive and produce a graph without painting it.
pub fn patch_counts(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<[usize; 3], String> {
    let report = match ext {
        "maxpat" => super::blocks::read(file, ext, cancel)?.report,
        "pd" => read(file, ext)?,
        _ => return Err("Unknown patch".into()),
    };
    let Visual::Graph(graph) = report.visual else {
        return Err("Expected a patch graph".into());
    };
    Ok([graph.nodes.len(), graph.edges.len(), graph.sheets.len()])
}

pub(super) fn read(file: &mut File, ext: &str) -> Result<Report, String> {
    if ext == "xmind" {
        return mind::read(file);
    }
    let input = bytes(file, 8 << 20)?;
    let text = std::str::from_utf8(&input)
        .map_err(|e| e.to_string())?
        .trim_start_matches('\u{feff}');
    match ext {
        "pd" => patch::read(text),
        _ => godot::read(text, ext),
    }
}

pub(super) fn file_tree(report: &mut Report, first: usize) {
    let mut graph = Graph {
        inventory_start: Some(first),
        sheets: vec!["Contents".into()],
        ..Default::default()
    };
    let mut dirs = HashMap::new();
    for (i, row) in report.rows.iter().enumerate() {
        let path = row.name.trim_matches('/');
        let parent = path
            .rsplit_once('/')
            .and_then(|(name, _)| dirs.get(name).copied());
        if i >= first {
            dirs.insert(path, i);
        }
        if let Some(p) = parent {
            graph.edges.push((p, i));
        }
        let depth = if i < first {
            0
        } else {
            path.matches('/').count()
        };
        graph.nodes.push(Node {
            ports: [0, 0],
            size: None,
            scene: None,
            target: None,
            sheet: 0,
            parent,
            pos: [depth.min(32) as f32 * 180., i as f32 * 36.],
        });
    }
    report.visual = Visual::Graph(Box::new(graph));
}
