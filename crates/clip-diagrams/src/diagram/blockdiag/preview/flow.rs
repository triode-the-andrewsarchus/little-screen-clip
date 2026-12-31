//! Shared, bounded BlockDiag and ActDiag strip layout. Work in grid
//! coordinates first, then convert the final groups and lanes to pixels.
//! Layout conventions follow the Apache-2.0 engines in vendor/blockdiag-family.
mod attributes;
mod layout;
mod paint;
mod reader;
mod route;
mod shapes;
mod sheet;

use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Group,
    Box,
    Rounded,
    Ellipse,
    Diamond,
    Begin,
    End,
    Note,
    Mail,
    Database,
    Input,
    Text,
    Square,
    Circle,
    Cloud,
    Mini,
    Actor,
    LoopIn,
    LoopOut,
    Terminator,
    Dots,
    Hidden,
}

#[derive(Clone, Copy, PartialEq)]
enum Shadow {
    Soft,
    Solid,
    None,
}

struct Settings<'a> {
    font: i32,
    width: i32,
    height: i32,
    gap_x: i32,
    gap_y: i32,
    shape: Kind,
    fill: &'a str,
    line: &'a str,
    group: &'a str,
    shadow: Shadow,
    flowchart: bool,
    namespace: bool,
    dash: &'a str,
    text: &'a str,
    vertical_text: bool,
}

impl Default for Settings<'_> {
    fn default() -> Self {
        Self {
            font: 11,
            width: 128,
            height: 40,
            gap_x: 64,
            gap_y: 40,
            shape: Kind::Box,
            fill: "white",
            line: "black",
            group: "#f39800",
            shadow: Shadow::Soft,
            flowchart: false,
            namespace: false,
            dash: "none",
            text: "black",
            vertical_text: false,
        }
    }
}

struct Flow<'a> {
    settings: Settings<'a>,
    activity: bool,
    // Slot zero owns the outer diagram. Its children can move to a
    // subgroup or lane without invalidating existing edge endpoints.
    blocks: Vec<Block<'a>>,
    lanes: Vec<Lane<'a>>,
    edges: Vec<Edge<'a>>,
    classes: Vec<(&'a str, &'a Entry)>,
    remaining_links: usize,
}

struct Block<'a> {
    node: Node<'a>,
    kind: Kind,
    parent: usize,
    members: Vec<usize>,
    portrait: bool,
    lane: Option<usize>,
    width: Option<i32>,
    height: Option<i32>,
    outline: &'a str,
    dash: &'a str,
    text: &'a str,
    rotate: i32,
    number: Option<&'a str>,
    stacked: bool,
    border: bool,
    tile: Box2,
    cell: Box2,
    area: Box2,
}

impl<'a> Block<'a> {
    fn new(id: &'a str, parent: usize, settings: &Settings<'a>) -> Self {
        let mut node = Node::new(id);
        node.fill = settings.fill;
        Self {
            node,
            parent,
            kind: settings.shape,
            members: Vec::new(),
            portrait: false,
            lane: None,
            width: None,
            height: None,
            outline: settings.line,
            dash: settings.dash,
            text: settings.text,
            rotate: 0,
            number: None,
            stacked: false,
            border: false,
            tile: Box2 {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            area: Box2::default(),
            cell: Box2::default(),
        }
    }

    fn group(id: &'a str, parent: usize, settings: &Settings<'a>) -> Self {
        let mut block = Self::new(id, parent, settings);
        block.kind = Kind::Group;
        block.node.label = "";
        block.node.fill = settings.group;
        block
    }
}

struct Lane<'a> {
    label: &'a str,
    fill: &'a str,
    area: Box2,
}

impl Box2 {
    fn right(self) -> i32 {
        self.x + self.w
    }
    fn bottom(self) -> i32 {
        self.y + self.h
    }
    fn cx(self) -> i32 {
        self.x + self.w / 2
    }
    fn cy(self) -> i32 {
        self.y + self.h / 2
    }
    fn grow(self, dx: i32, dy: i32) -> Self {
        Self {
            x: self.x - dx,
            y: self.y - dy,
            w: self.w + 2 * dx,
            h: self.h + 2 * dy,
        }
    }
    fn square(self, r: i32) -> Self {
        Self {
            x: self.cx() - r,
            y: self.cy() - r,
            w: 2 * r,
            h: 2 * r,
        }
    }
}

impl Block<'_> {
    fn outline_box(&self) -> Box2 {
        let b = self.area;
        match self.kind {
            Kind::Diamond => b.grow(8, 8),
            Kind::Square | Kind::Circle => b.square(b.w.min(b.h) / 2 + 4),
            Kind::Begin | Kind::End | Kind::Mini => b.square(8),
            _ => b,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tip {
    Arrow,
    Many,
    Generalization,
    Composition,
    Aggregation,
}

struct Edge<'a> {
    a: usize,
    b: usize,
    heads: (bool, bool),
    folded: bool,
    label: &'a str,
    color: &'a str,
    dash: &'a str,
    thick: bool,
    tip: Tip,
    hidden: bool,
}

impl Flow<'_> {
    /// Return the direct child of this group containing a given block.
    fn child_of(&self, parent: usize, mut i: usize) -> Option<usize> {
        while i != 0 {
            let next = self.blocks[i].parent;
            if next == parent {
                return Some(i);
            }
            i = next;
        }
        None
    }
}

pub(super) fn draw(s: &str, doc: &Document) -> Option<String> {
    let mut graph = Flow::read(s, doc)?;
    graph.arrange()?;
    let (width, height) = graph.size()?;
    let mut paper = Paper::new(graph.settings.font)?;
    graph.paint(&mut paper)?;
    paper.finish(width, height)
}
