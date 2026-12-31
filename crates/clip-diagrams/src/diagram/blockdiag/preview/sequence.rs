//! SeqDiag timelines. Expand calls before measuring rows, so returns,
//! separators and nested fragments all refer to the same event order.
mod layout;
mod message;
mod paint;
mod reader;

use super::*;
use std::ops::Range;

struct Sequence<'a> {
    people: Vec<Participant<'a>>,
    events: Vec<Event<'a>>,
    groups: Vec<Group<'a>>,
    fragments: Vec<Fragment<'a>>,
    classes: Vec<(&'a str, &'a Entry)>,
    size: i32,
    spacing: i32,
    activation: bool,
}

struct Participant<'a> {
    node: Node<'a>,
    active: bool,
    size: Option<i32>,
    header: Box2,
}

impl Participant<'_> {
    fn center(&self) -> i32 {
        self.header.x + self.header.w / 2
    }
}

struct Group<'a> {
    members: Range<usize>,
    label: &'a str,
    fill: &'a str,
}

struct Fragment<'a> {
    section: usize,
    kind: &'a str,
    color: &'a str,
    events: Range<usize>,
    left: usize,
    right: usize,
    depth: i32,
}

enum Event<'a> {
    Message(Message<'a>),
    Separator { label: &'a str, delay: bool },
}

#[derive(Clone, Copy)]
struct Message<'a> {
    a: usize,
    b: usize,
    back: bool,
    dashed: bool,
    open: bool,
    label: &'a str,
    reply: &'a str,
    color: &'a str,
    size: Option<i32>,
    activate: bool,
    diagonal: bool,
    failed: bool,
    notes: [&'a str; 2],
}

impl Message<'_> {
    fn left(self) -> usize {
        self.a.min(self.b)
    }
    fn right(self) -> usize {
        self.a.max(self.b)
    }
    fn to_right(self) -> bool {
        self.a != self.b && (self.a < self.b) != self.back
    }
}

#[derive(Default)]
struct Row<'a> {
    top: i32,
    y: i32,
    height: i32,
    indent: i32,
    lines: Vec<&'a str>,
}
struct Layout<'a> {
    rows: Vec<Row<'a>>,
    bars: Vec<Box2>,
    width: i32,
    height: i32,
    lifeline_end: i32,
}

fn text_size(paper: &Paper, text: &str) -> Option<(i32, i32)> {
    let (mut width, mut height) = (0, 0);
    for line in label_lines(text) {
        let (w, h) = paper.measure(line)?;
        width = width.max(w);
        height += h + 2;
    }
    Some((width, height - 2))
}

pub(super) fn draw(s: &str, doc: &Document) -> Option<String> {
    let mut seq = Sequence::read(s, doc)?;
    let mut paper = Paper::new(seq.size)?;
    let layout = seq.layout(&mut paper)?;
    seq.paint(&mut paper, &layout)?;
    paper.finish(layout.width, layout.height)
}
