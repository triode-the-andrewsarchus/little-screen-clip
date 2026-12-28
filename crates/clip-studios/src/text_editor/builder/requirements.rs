//! Requirement declarations and trace links share one selection between the
//! network, direct coverage table and inspector. The renderer's parser supplies
//! semantic identities and the original byte spans for every edit.
use super::*;
use canvas::{Board, Card, Gesture, Pick, Port, Tip, View, Wire};
use clip_ui::{buttons::selection_button, icons::Icon, ui_appearance::WorkbenchColors};
use drawing::{Inspector, Surface};

mod coverage;
mod edit;
mod forms;
mod panel;
mod source;
#[cfg(test)]
mod tests;

// Canonical names as exposed by Merman, and the corresponding source keywords.
const TYPES: [(&str, &str); 6] = [
    ("Requirement", "requirement"),
    ("Functional Requirement", "functionalRequirement"),
    ("Performance Requirement", "performanceRequirement"),
    ("Interface Requirement", "interfaceRequirement"),
    ("Physical Requirement", "physicalRequirement"),
    ("Design Constraint", "designConstraint"),
];
const ELEMENT: &str = "Element";
const VERBS: [(&str, &str); 7] = [
    ("verifies", "Provides evidence for the target requirement."),
    (
        "satisfies",
        "Implements or fulfills the target requirement.",
    ),
    ("contains", "Groups the target inside the source."),
    ("derives", "The source is derived from the target."),
    ("refines", "Explains the target in more detail."),
    ("copies", "The source duplicates the target."),
    ("traces", "Records a dependency between the two items."),
];
const REQUIREMENT_FIELDS: [(&str, &str); 4] = [
    ("id", "ID"),
    ("text", "Text"),
    ("risk", "Risk"),
    ("verifyMethod", "Method"),
];
const ELEMENT_FIELDS: [(&str, &str); 2] = [("type", "Type"), ("docRef", "Document")];

#[derive(Clone, PartialEq, Eq)]
struct Record {
    name: String,
    kind: &'static str,
    values: [String; 4],
}

impl Record {
    fn element(&self) -> bool {
        self.kind == ELEMENT
    }

    fn fields(&self) -> &'static [(&'static str, &'static str)] {
        if self.element() {
            &ELEMENT_FIELDS
        } else {
            &REQUIREMENT_FIELDS
        }
    }

    fn keyword(&self) -> &'static str {
        TYPES
            .iter()
            .find(|t| t.0 == self.kind)
            .map_or("element", |t| t.1)
    }
}

type Span = Range<usize>;

#[derive(Default)]
struct Declaration {
    block: Span,
    keyword: Span,
    name: Span,
    values: [Vec<Span>; 4],
    close: usize,
}

struct Node {
    record: Record,
    declaration: Declaration,
    incoming: Vec<usize>,
    outgoing: Vec<usize>,
}

impl Node {
    fn connected(&self) -> impl Iterator<Item = usize> + '_ {
        self.incoming.iter().chain(&self.outgoing).copied()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Relation {
    from: usize,
    to: usize,
    verb: &'static str,
}

struct Link {
    relation: Relation,
    line: Span,
    source: Span,
    target: Span,
    verb: Span,
}

struct Directive {
    line: Span,
    targets: Vec<(String, Span)>,
}

struct Plan {
    nodes: Vec<Node>,
    links: Vec<Link>,
    directives: Vec<Directive>,
    direction: String,
    direction_token: Option<Span>,
    requirements: usize,
}

impl Plan {
    fn coverage(&self, node: usize, verb: &'static str) -> impl Iterator<Item = usize> + '_ {
        self.nodes[node]
            .incoming
            .iter()
            .copied()
            .filter(move |&k| self.links[k].relation.verb == verb)
    }

    fn name(&self, i: usize) -> &str {
        &self.nodes[i].record.name
    }

    fn caption(&self, r: Relation) -> String {
        format!("{}  {}  {}", self.name(r.from), r.verb, self.name(r.to))
    }

    fn board(&self) -> Board {
        let cards = self
            .nodes
            .iter()
            .map(|node| {
                let r = &node.record;
                let mut card = Card::new(&r.name);
                card.detail = r.kind.to_owned();
                card.rows = r
                    .fields()
                    .iter()
                    .zip(&r.values)
                    .enumerate()
                    .map(|(i, ((_, label), value))| {
                        let value = if value.is_empty() {
                            "—".to_owned()
                        } else {
                            value.replace(['\r', '\n'], " ")
                        };
                        if i == 1 && !r.element() {
                            (value, String::new())
                        } else {
                            ((*label).to_string(), value)
                        }
                    })
                    .collect();
                card
            })
            .collect();
        let wires = self
            .links
            .iter()
            .map(|link| {
                let r = link.relation;
                let mut wire = Wire::new(r.from, r.to, r.verb);
                if r.verb == "contains" {
                    wire.tips = [Tip::Diamond(true), Tip::Line];
                } else {
                    wire.dashed = true;
                }
                wire
            })
            .collect();
        let vertical = matches!(self.direction.as_str(), "TB" | "BT");
        let mut board = Board::new(cards, wires, vertical);
        if matches!(self.direction.as_str(), "BT" | "RL") {
            board.mirror(vertical);
        }
        board
    }
}

struct Requirements {
    plan: Plan,
    board: Board,
    form: Option<forms::Form>,
    filter: coverage::Filter,
    search: String,
    focus: bool,
}

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Requirements::read(s)?))
}

impl Requirements {
    fn read(s: &str) -> Result<Self, String> {
        let plan = Plan::read(s)?;
        Ok(Self {
            board: plan.board(),
            plan,
            form: None,
            filter: Default::default(),
            search: String::new(),
            focus: false,
        })
    }
}

impl Surface for Requirements {
    fn selected(&self) -> Option<Pick> {
        self.board.selected
    }

    fn owns_escape(&self) -> bool {
        self.form.is_some() || self.board.connect.is_some()
    }
    fn cancel(&mut self) {
        self.form = None;
        self.board.cancel();
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        let direction = self.toolbar(ui, p, view);
        let top = ui.cursor().min;
        let height = drawing::height(ui, view);
        if view.schematic {
            self.table(ui, p, height);
        } else {
            self.map(ui, p, view, height);
        }
        let area = Rect::from_min_max(top, ui.min_rect().max);
        self.prompt(ui, s, p, view, area)
            .or_else(|| direction.map(|d| self.plan.orient(s, d)))
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        self.details(ui, panel);
        None
    }
}
