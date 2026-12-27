//! An editable drawing of declarations and their relationships. The source
//! model keeps independent spans for each affordance. A derived column can
//! be selected as an endpoint even when editing its definition is unsafe.
use super::*;
use Language::*;
use canvas::{Board, Card, Gesture, Pick, Port, Tip, View, Wire};
use regex::Regex;

mod classes;
mod data;
mod edits;
mod links;
mod surface;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Language {
    Db,
    Entities,
    Network,
    Er,
    Classes,
    Plant,
    Nomnoml,
}

pub(super) fn language(f: Format, s: &str) -> Option<Language> {
    match f {
        Format::Dbml => Some(Db),
        Format::Erd => Some(Entities),
        Format::Nwdiag => Some(Network),
        Format::Nomnoml => Some(Nomnoml),
        Format::Mermaid => match super::mermaid_family(s) {
            "erDiagram" => Some(Er),
            "classDiagram" | "classDiagram-v2" => Some(Classes),
            _ => None,
        },
        Format::Plantuml if !s.contains("<C4/") && s.lines().take(96).any(classes::declaration) => {
            Some(Plant)
        }
        _ => None,
    }
}

impl Language {
    pub fn title(self) -> &'static str {
        match self {
            Classes | Plant | Nomnoml => "Class editor",
            Db | Entities | Er => "Relationships",
            Network => "Networks",
        }
    }
    fn class(self) -> bool {
        matches!(self, Classes | Plant | Nomnoml)
    }
    fn noun(self) -> &'static str {
        match self {
            Db => "table",
            Entities | Er => "entity",
            Network => "network",
            _ => "class",
        }
    }
    fn field(self) -> &'static str {
        match self {
            Network => "Host",
            Classes | Plant | Nomnoml => "Member",
            _ => "Field",
        }
    }
    fn help(self) -> &'static str {
        match self {
            Db => "Drag from a foreign key to its referenced field · Click a field to inspect",
            Network => "Drag a host to another network to share it · Click to edit an address",
            Entities | Er => {
                "Drag between entities to connect · Select a relationship to set cardinality"
            }
            _ => "Drag between classes to relate them · Select a class to add a property or method",
        }
    }
}

#[derive(Default)]
struct Member {
    name: String,
    kind: String,
    badges: String,
    source: Range<usize>,
    typed: Option<Range<usize>>,
    identifier: Option<Range<usize>>,
    // A removal owns the full declaration and never includes a comment.
    remove: Option<Range<usize>>,
    inherited: bool,
}
#[derive(Default)]
struct Group {
    name: String,
    key: String,
    header: Range<usize>,
    description: String,
    address: Option<Range<usize>>,
    fields: Vec<Member>,
    insertion: Insertion,
}

#[derive(Default)]
enum Insertion {
    #[default]
    Locked,
    Implicit,
    Block(usize),
    Body(usize),
    Bracket(usize),
}

impl Group {
    fn new(name: &str, header: Range<usize>) -> Self {
        Self {
            name: name.into(),
            key: name.into(),
            header,
            ..Default::default()
        }
    }
    fn card(&self) -> Card {
        let mut card = Card::new(&self.name);
        card.detail = self.description.clone();
        card.rows = self
            .fields
            .iter()
            .map(|field| {
                let mut name = field.name.clone();
                if !field.badges.is_empty() {
                    name = format!("{}  {name}", field.badges)
                }
                (name, field.kind.clone())
            })
            .collect();
        card
    }
}

#[derive(Default)]
struct Document {
    groups: Vec<Group>,
    links: Vec<Link>,
    end: usize,
    warning: Option<String>,
}
impl Document {
    fn index(&self, key: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.key == key)
    }
    fn board(&self, language: Language) -> Result<Board, String> {
        if self.groups.len() > 64
            || self.links.len() > 256
            || self.groups.iter().any(|g| g.fields.len() > 128)
        {
            return Err("Design view fits 64 cards, 128 rows per card and 256 connections.".into());
        }
        let cards = self.groups.iter().map(Group::card).collect();
        let wires = self.links.iter().map(|e| e.wire(language)).collect();
        Ok(Board::new(cards, wires, false))
    }
}

struct Link {
    from: Port,
    to: Port,
    source: Range<usize>,
    style: String,
    token: Option<Range<usize>>,
    label: String,
    caption: Option<Range<usize>>,
    remove: Option<Range<usize>>,
}
impl Link {
    fn new(
        from: impl Into<Port>,
        to: impl Into<Port>,
        s: &str,
        span: Range<usize>,
        op: Range<usize>,
    ) -> Self {
        Self {
            from: from.into(),
            to: to.into(),
            source: span,
            style: s[op.clone()].to_owned(),
            token: Some(op),
            label: String::new(),
            caption: None,
            remove: None,
        }
    }
}

#[derive(Default)]
struct Draft {
    name: String,
    member: String,
    rename: String,
    kind: String,
    method: bool,
    primary: bool,
    required: bool,
    visibility: &'static str,
    address: String,
    host_address: String,
    label: String,
    style: &'static str,
    group_kind: &'static str,
}
pub(super) struct Schema {
    language: Language,
    document: Document,
    pub(super) board: Board,
    draft: Draft,
    notice: Option<String>,
}

impl Schema {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let language = language(format, s).ok_or("Unsupported structure")?;
        let document = match language {
            Db => data::database(s)?,
            Entities => data::entities(s)?,
            Network => data::network(s)?,
            _ => classes::read(language, s)?,
        };
        let board = document.board(language)?;
        let draft = Draft {
            style: language.relations()[0].1,
            kind: language.types()[0].into(),
            group_kind: "class",
            visibility: "+",
            ..Default::default()
        };
        Ok(Self {
            language,
            board,
            document,
            draft,
            notice: None,
        })
    }
    fn member(&self, port: Port) -> Option<&Member> {
        self.document.groups.get(port.node)?.fields.get(port.row?)
    }
    fn linked(&self, port: Port) -> bool {
        self.document
            .links
            .iter()
            .any(|e| e.from == port || e.to == port)
    }
    fn endpoint(&self, p: Port) -> String {
        let group = &self.document.groups[p.node];
        match self.member(p) {
            Some(field) => format!("{}.{}", group.key, field.name),
            None => group.key.clone(),
        }
    }
}

// Spans returned by the native parsers can end at a token rather than its
// surrounding statement. Claim the whole line only when it contains no peers.
fn line(s: &str, span: &Range<usize>) -> Range<usize> {
    let start = s[..span.start].rfind('\n').map_or(0, |i| i + 1);
    let end = s[span.end..]
        .find('\n')
        .map_or(s.len(), |i| span.end + i + 1);
    start..end
}
fn owned_line(s: &str, span: &Range<usize>) -> Option<Range<usize>> {
    let full = line(s, span);
    (s[full.clone()].trim() == s[span.clone()].trim()).then_some(full)
}
fn trimmed(s: &str, span: Range<usize>) -> Range<usize> {
    let text = &s[span.clone()];
    let start = span.end - text.trim_start().len();
    start..start + text.trim().len()
}
fn slot(s: &str, at: usize) -> usize {
    let start = s[..at].rfind('\n').map_or(0, |i| i + 1);
    if s[start..at].trim().is_empty() {
        start
    } else {
        at
    }
}
fn row(node: usize, index: usize) -> Port {
    Port {
        node,
        row: Some(index),
    }
}

#[cfg(test)]
mod tests;
