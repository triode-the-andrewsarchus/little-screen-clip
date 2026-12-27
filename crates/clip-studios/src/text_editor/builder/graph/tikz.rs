//! Direct manipulation of the worker's canonical TikZ figure. A statement
//! can have several visible parts. Only the authored tokens are patched.
use super::*;
use crate::diagram_preview::NativeFrame;
use canvas::View;
use clip_diagrams::diagram::tikz::color;
use egui::{Color32, Pos2};
use std::collections::HashMap;

mod edit;
mod options;
mod panel;
mod paper;
mod source;
#[cfg(test)]
mod tests;
use options::Options;
use paper::Drag;
pub(super) use source::parse;
use source::{Command, Item, Mapping, Point};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tool {
    #[default]
    Select,
    Connect,
    Node,
    Line,
    Rectangle,
    Circle,
    Curve,
}

#[derive(Default)]
pub(super) struct Picture {
    items: Vec<Item>,
    end: Option<usize>,
    mapping: Option<Mapping>,
    selected: Option<usize>,
    tool: Tool,
    ink: Color32,
    drag: Option<Drag>,
    start: Option<usize>,
    name: String,
    form: panel::Form,
    note: Option<String>,
    colors: HashMap<String, color::Color>,
    new_id: String,
    new_arrow: Arrow,
    new_route: paper::Route,
    shape: options::Shape,
}

impl Picture {
    pub(super) fn cancel(&mut self) {
        self.start = None;
        self.drag = None;
    }
    fn select(&mut self, s: &str, index: Option<usize>) {
        self.selected = index;
        self.form = panel::Form::default();
        if let Some(i) = index {
            self.form = panel::Form::read(s, &self.items[i]);
        }
        self.start = None;
        self.note = None;
    }
    pub(super) fn pick(&self) -> Option<Pick> {
        self.items.get(self.selected?)?.pick
    }
    fn request(&self, view: &mut View) {
        if let Some(i) = self.selected {
            view.focus = Some(i.to_string());
        }
    }
}

const BOARD_UNITS: Vec2 = vec2(68., -68.);

impl Graph {
    pub(super) fn move_node(&self, s: &str, i: usize, delta: Vec2) -> Option<String> {
        let picture = self.picture.as_ref()?;
        let node = picture
            .items
            .iter()
            .find(|n| n.pick == Some(Pick::from(i)))?;
        self.nodes[i].position?;
        let local = delta / BOARD_UNITS / node.mapping?.scale;
        node.shifted(s, (local * 10.).round() / 10., None)
    }
}
