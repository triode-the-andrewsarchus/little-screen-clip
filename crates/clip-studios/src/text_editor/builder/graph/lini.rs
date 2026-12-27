//! Edit the rendered Lini document in place. The same object index powers
//! the layer outline, pointer hits and connection matrix.
use super::*;
use canvas::View;
use clip_diagrams::diagram::lini::{Item, Kind, Scene, Style};
use drawing::plane::{Element, Interaction, Plane, Sheet};
use egui::{Color32, Pos2};

mod edit;
mod panel;
mod paper;
#[cfg(test)]
mod tests;

impl Element for Item {
    const UNITS: f32 = 1.;
    const GRID: f32 = 8.;
    fn span(&self) -> &Range<usize> {
        &self.mark
    }
    fn trace(&self) -> bool {
        matches!(self.kind, Kind::Link { .. })
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tool {
    #[default]
    Move,
    Connect,
    Order,
}

#[derive(Default)]
pub(super) struct Editor {
    scene: Scene,
    nodes: Vec<usize>,
    links: Vec<(usize, usize)>,
    next_id: String,
    selected: Option<usize>,
    pub(super) input: Interaction<Tool, paper::Drag>,
    name: String,
    label: String,
    shape: usize,
    operator: usize,
}

pub(super) fn parse(s: &str) -> Result<Graph, String> {
    let mut g = Graph::blank(Format::Lini, false, s.len());
    let mut editor = Editor {
        scene: Scene::read(s)?,
        next_id: g.next_id(s),
        ..Default::default()
    };
    let items = &editor.scene.items;
    for (i, item) in items.iter().enumerate() {
        if let Kind::Node { path, .. } = &item.kind {
            g.nodes.push(Node {
                id: path.clone(),
                name: item.label_text(s),
                line: (!item.implicit()).then(|| item.statement.clone()),
                ..Default::default()
            });
            editor.nodes.push(i);
        }
    }
    for (i, item) in items.iter().enumerate() {
        let Kind::Link { pairs, shared } = &item.kind else {
            continue;
        };
        for (pair, [a, b]) in pairs.iter().enumerate() {
            let from = g.index(&a.path);
            let to = g.index(&b.path);
            let line = (!shared).then(|| edit::whole_line(s, item));
            g.links.push(Link {
                from,
                to,
                label: item.label_text(s),
                line,
                range: item.statement.clone(),
                operator: Some(item.mark.clone()),
                ..Default::default()
            });
            editor.links.push((i, pair));
        }
    }
    g.enforce_limits()?;
    g.decorate(s)?;
    g.scene = Some(Box::new(editor));
    Ok(g)
}

impl Editor {
    fn select(&mut self, s: &str, index: Option<usize>) {
        self.selected = index;
        self.label = index
            .map(|j| self.scene.items[j].label_text(s))
            .unwrap_or_default();
        self.input.note = None;
    }
    fn pick(&self) -> Option<Pick> {
        let index = self.selected?;
        self.nodes
            .iter()
            .position(|&j| j == index)
            .map(Pick::from)
            .or_else(|| {
                self.links
                    .iter()
                    .position(|&(j, _)| j == index)
                    .map(Pick::Link)
            })
    }
    fn restore(&mut self, s: &str, view: &mut View) {
        if let Some(key) = view.focus.take() {
            let index = key
                .parse()
                .ok()
                .filter(|&i| i < self.scene.items.len())
                .or_else(|| {
                    self.scene
                        .items
                        .iter()
                        .position(|x| x.address() == Some(&key))
                });
            self.select(s, index);
        }
    }
    fn scope(&self, item: &Item) -> Option<&Item> {
        let start = item.parent?;
        self.scene.items.iter().find(|x| x.mark.start == start)
    }
}
