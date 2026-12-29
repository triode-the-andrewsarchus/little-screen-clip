//! Three ordered Mermaid formats with source-backed sections. A Kanban
//! column, journey phase or period owns its items, even if names repeat.
use super::*;
use canvas::{Pick, Port, View};
use clip_diagrams::diagram::mermaid_source::Model;
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};
use std::collections::BTreeSet;

mod edits;
mod entry;
use entry::{Entry, Form};
mod panel;
mod plot;
mod source;
#[cfg(test)]
mod tests;

pub(super) fn title(s: &str) -> &'static str {
    match mermaid_family(s) {
        "kanban" => "Kanban",
        "journey" => "Journey",
        _ => "Timeline",
    }
}

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Board::read(s)?))
}

const LIMIT: usize = 256;
const PROPS: [&str; 3] = ["assigned", "ticket", "priority"];
const PRIORITIES: [&str; 5] = ["Very Low", "Low", "Medium", "High", "Very High"];

#[derive(PartialEq, Eq, Clone, Copy)]
enum Kind {
    Kanban,
    Journey,
    Timeline,
}

struct Heading {
    label: Label,
    // Unadorned Kanban IDs acquire a separate display label on rename.
    implicit_id: bool,
    line: Range<usize>,
    indent: String,
}
struct Label {
    text: String,
    span: Range<usize>,
}

struct Section {
    heading: Option<Heading>,
    items: Range<usize>,
}
struct Item {
    head: Heading,
    body: Details,
}

enum Details {
    Card(Metadata),
    Step(Feeling),
    Period(Vec<Label>),
}

struct Metadata {
    assigned: String,
    ticket: String,
    priority: String,
    fields: [Option<Range<usize>>; 3],
    append: usize,
    has_braces: bool,
}
struct Feeling {
    score: u8,
    number: Range<usize>,
    actors: Vec<String>,
    people: Range<usize>,
    has_colon: bool,
}

#[derive(Default)]
struct Draft {
    title: String,
    new_item: String,
    new_section: String,
    extra: String,
    assignee: String,
    ticket: String,
    score: u8,
}

struct Board {
    kind: Kind,
    title: Option<drawing::Title>,
    items: Vec<Item>,
    groups: Vec<Section>,
    ids: BTreeSet<String>,
    actors: Vec<String>,
    selected: Pick,
    reveal: bool,
    draft: Draft,
    drag: Option<Drag>,
    form: Option<Form>,
    note: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Item(usize),
    // Preserve the press offset inside the face on a tightly spaced scale.
    Score(usize, u8, f32),
    Event(usize, usize),
    Group(usize),
}

fn event(item: usize, event: usize) -> Pick {
    Pick::Port(Port {
        node: item,
        row: Some(event),
    })
}

impl Board {
    fn empty(&self) -> bool {
        self.groups.len() == 1 && self.groups[0].heading.is_none() && self.items.is_empty()
    }
    fn group(&self, item: usize) -> usize {
        self.groups.partition_point(|g| g.items.end <= item)
    }
    fn current(&self) -> usize {
        match self.selected {
            Pick::Link(i) => i,
            Pick::Port(port) => self.group(port.node),
        }
    }
    fn heading(&self, group: usize) -> &str {
        self.groups[group]
            .heading
            .as_ref()
            .map_or("Start", |h| h.label.text.as_str())
    }
    fn label(&self, pick: Pick) -> Option<&Label> {
        match pick {
            Pick::Link(i) => self.groups.get(i)?.heading.as_ref().map(|h| &h.label),
            Pick::Port(Port { node, row: None }) => Some(&self.items.get(node)?.head.label),
            Pick::Port(Port { node, row: Some(j) }) => match &self.items.get(node)?.body {
                Details::Period(list) => list.get(j),
                _ => None,
            },
        }
    }
    fn select(&mut self, pick: Pick) {
        self.form = None;
        self.selected = pick;
        self.note = None;
        self.draft.title = self.label(pick).map_or(String::new(), |l| l.text.clone());
        self.draft.extra.clear();
        if let Pick::Port(port) = pick
            && let Details::Card(meta) = &self.items[port.node].body
        {
            self.draft.assignee.clone_from(&meta.assigned);
            self.draft.ticket.clone_from(&meta.ticket);
        }
    }
    fn shown_score(&self, i: usize, step: &Feeling) -> u8 {
        match self.drag {
            Some(Drag::Score(j, value, _)) if j == i => value,
            _ => step.score,
        }
    }
    fn restore(&mut self, view: &mut View) {
        if let Some(i) = view.take_index(self.groups.len()) {
            self.select(Pick::Link(i));
            self.reveal = true;
        }
        if let Some(port) = view.field_focus.take() {
            let pick = Pick::Port(port);
            if self.label(pick).is_some() {
                self.select(pick);
                self.reveal = true;
            }
        }
    }
    fn remember(view: &mut View, pick: Pick) {
        match pick {
            Pick::Link(i) => view.focus = Some(i.to_string()),
            Pick::Port(port) => view.field_focus = Some(port),
        }
    }
}
