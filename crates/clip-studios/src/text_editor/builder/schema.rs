//! An editable drawing of declarations and their relationships. The source
//! model keeps independent spans for each affordance. A derived column can
//! be selected as an endpoint even when editing its definition is unsafe.
use super::*;
use Language::*;
use canvas::{Board, Card, Gesture, Pick, Port, Tip, View, Wire};
use egui::Pos2;
use flags::{Flags, Options};
use regex::Regex;
use std::collections::BTreeMap;

mod classes;
mod columns;
mod data;
mod draft;
mod edits;
mod flags;
mod links;
mod mermaid;
mod signature;
mod surface;

const MAX_CARDS: usize = 64;
const MAX_LINKS: usize = 256;
const LIMIT: &str = "Design view fits 64 cards, 128 rows per card and 256 connections.";
type Patch = (Range<usize>, String);
type Revision = Result<String, &'static str>;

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
            Db => "Drag to another column to link or to a table header to add a foreign key",
            Network => "Drag hosts between networks to share · Drag within one to reorder",
            Entities | Er => {
                "Drag between entities to connect · Drag rows to reorder · Click a link for cardinality"
            }
            _ => "Drag between classes to connect · Drag rows to reorder · Double-click to edit",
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
    references: Vec<Range<usize>>,
    signature: Option<signature::Signature>,
    options: Options,
    flags: Flags,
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
    references: Vec<Range<usize>>,
    alias: Option<Range<usize>>,
    // A contiguous, self-contained declaration. An implicit endpoint, a
    // second definition or a dependent reference may invalidate this.
    declaration: Option<Range<usize>>,
}

#[derive(Default)]
enum Insertion {
    #[default]
    Locked,
    Implicit,
    Block(usize),
    Section(usize),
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
    fn card(&self, layout: &Arrangement) -> Card {
        let mut card = Card::new(&self.name);
        card.position = layout.positions.get(&self.key).copied();
        card.detail = self.description.clone();
        card.rows = self
            .fields
            .iter()
            .map(|field| (field.display_name(), field.kind.clone()))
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
    direction: Option<Range<usize>>,
    vertical: bool,
    reverse: bool,
    network: Option<blocks::Document>,
}
impl Document {
    fn index(&self, key: &str) -> Option<usize> {
        self.groups.iter().position(|g| g.key == key)
    }
    fn check_limits(&self) -> Result<(), String> {
        if self.groups.len() > MAX_CARDS
            || self.links.len() > MAX_LINKS
            || self.groups.iter().any(|g| g.fields.len() > 128)
        {
            return Err(LIMIT.into());
        }
        Ok(())
    }
    fn board(&self, language: Language, layout: &Arrangement) -> Result<Board, String> {
        self.check_limits()?;
        let cards = self.groups.iter().map(|g| g.card(layout)).collect();
        let wires = self.links.iter().map(|e| e.wire(language)).collect();
        let vertical = layout.vertical.unwrap_or(self.vertical);
        let mut board = Board::new(cards, wires, vertical);
        if self.reverse && layout.vertical.is_none() && layout.positions.is_empty() {
            board.mirror(vertical);
        }
        Ok(board)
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
    targets: [Option<Range<usize>>; 2],
    numbers: [Option<Range<usize>>; 2],
    values: [String; 2],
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
            targets: Default::default(),
            numbers: Default::default(),
            values: Default::default(),
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
struct Draft {
    name: String,
    member: String,
    alias: String,
    kind: String,
    method: bool,
    modifier: signature::Modifier,
    flags: Flags,
    column: columns::Values,
    reference: Option<Port>,
    note: String,
    parameters: String,
    visibility: &'static str,
    address: String,
    host_address: String,
    label: String,
    style: String,
    values: [String; 2],
    targets: [Option<Port>; 2],
    group_kind: &'static str,
}

#[derive(Clone, Copy, Default, Eq, PartialEq, Hash, Debug)]
enum Mode {
    #[default]
    Inspect,
    AddCard,
    RemoveCard(usize),
    AddMember(usize),
    AddLink,
    Find,
}
#[derive(Clone, Default)]
struct Arrangement {
    vertical: Option<bool>,
    positions: BTreeMap<String, Pos2>,
    moving: bool,
}
pub(super) struct Schema {
    language: Language,
    document: Document,
    pub(super) board: Board,
    draft: Draft,
    original: Draft,
    mode: Mode,
    query: String,
    focus: bool,
    choosing: Option<usize>,
    drag_style: String,
    notice: Option<String>,
    layout: Arrangement,
}

impl Schema {
    pub fn parse(format: Format, s: &str) -> Result<Self, String> {
        let language = language(format, s).ok_or("Unsupported structure")?;
        let mut document = match language {
            Db => data::database(s)?,
            Entities => data::entities(s)?,
            Network => data::network(s)?,
            Er | Classes => mermaid::read(language, s)?,
            _ => classes::read(language, s)?,
        };
        document.protect_declarations(language, s);
        let layout = Arrangement::default();
        let board = document.board(language, &layout)?;
        let draft = Draft::new(language);
        Ok(Self {
            language,
            board,
            document,
            original: draft.clone(),
            drag_style: draft.style.clone(),
            draft,
            mode: Mode::Inspect,
            query: String::new(),
            focus: false,
            choosing: None,
            notice: None,
            layout,
        })
    }
    pub(super) fn after_edit(&mut self, previous: &Self) {
        if previous.language != self.language {
            return;
        }
        self.drag_style.clone_from(&previous.drag_style);
        if self.document.vertical != previous.document.vertical
            || self.document.reverse != previous.document.reverse
        {
            return;
        }
        self.layout = previous.layout.clone();
        if let Some(Pick::Port(port)) = previous.board.selected {
            let key = &previous.document.groups[port.node].key;
            let next = previous.draft.name.trim();
            if self.document.index(key).is_none()
                && self.document.index(next).is_some()
                && let Some(pos) = self.layout.positions.remove(key)
            {
                self.layout.positions.insert(next.into(), pos);
            }
        }
        self.layout
            .positions
            .retain(|key, _| self.document.index(key).is_some());
        if !self.layout.positions.is_empty() {
            self.clear_overlaps();
        }
        if self.layout.vertical.is_some() || !self.layout.positions.is_empty() {
            self.rebuild();
        }
    }
    fn rebuild(&mut self) {
        if let Ok(mut board) = self.document.board(self.language, &self.layout) {
            board.selected = self.board.selected;
            self.board = board;
        }
    }
    pub(super) fn owns_escape(&self) -> bool {
        self.board.connect.is_some()
            || self.layout.moving
            || self.choosing.is_some()
            || self.mode != Mode::Inspect
            || self.draft != self.original
    }
    pub(super) fn cancel(&mut self) {
        self.board.cancel();
        self.focus = false;
        self.notice = None;
        if self.choosing.take().is_some() {
            return;
        }
        if self.mode == Mode::Inspect && self.draft == self.original {
            self.layout.moving = false;
            return;
        }
        self.mode = Mode::Inspect;
        self.draft.clone_from(&self.original);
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
            None if self.language == Er && group.key.contains(' ') => format!("\"{}\"", group.key),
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
