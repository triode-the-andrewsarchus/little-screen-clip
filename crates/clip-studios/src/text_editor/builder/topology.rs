//! Mermaid architecture-beta. Service ports and containment are authored
//! constraints, not free coordinates. The working layout makes both editable
//! while the worker's actual projection remains visible beside it.
use super::*;
use canvas::{Pick, Scene, View};
use clip_diagrams::diagram::mermaid_source::{
    Model,
    families::architecture::{ArchitectureDiagramModel, ArchitectureNodeKind},
};
use drawing::{Inspector, Surface};
use egui::{Color32, Pos2};

mod check;
mod edit;
mod layout;
mod paint;
mod panel;
mod source;
#[cfg(test)]
mod tests;
mod workspace;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Topology::read(s)?))
}

const MAX_PARTS: usize = 64;
const MAX_LINKS: usize = 128;
const ICONS: [&str; 5] = ["server", "database", "disk", "internet", "cloud"];

type Span = Range<usize>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Service,
    Group,
    Junction,
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Service => "Service",
            Self::Group => "Group",
            Self::Junction => "Junction",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Badge {
    name: String,
    text: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    kind: Kind,
    id: String,
    badge: Badge,
    title: String,
    parent: Option<usize>,
}

impl Part {
    fn caption(&self) -> &str {
        if self.title.is_empty() {
            &self.id
        } else {
            &self.title
        }
    }
}

struct Statement {
    line: Span,
    // Delete the statement but keep a trailing comment on its original line.
    remove: Span,
}

struct Declaration {
    statement: Statement,
    id: Span,
    badge: Option<Span>,
    title: Option<Span>,
    parent: Option<Span>,
}

struct Node {
    part: Part,
    decl: Declaration,
    refs: Vec<Span>,
    sockets: [Vec<usize>; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Left,
    Top,
    Right,
    Bottom,
}
const SIDES: [Side; 4] = [Side::Left, Side::Top, Side::Right, Side::Bottom];

impl Side {
    fn code(self) -> char {
        ['L', 'T', 'R', 'B'][self as usize]
    }
    fn name(self) -> &'static str {
        ["Left", "Top", "Right", "Bottom"][self as usize]
    }
    fn normal(self) -> Vec2 {
        [-Vec2::X, -Vec2::Y, Vec2::X, Vec2::Y][self as usize]
    }
    fn opposite(self) -> Self {
        SIDES[(self as usize + 2) % 4]
    }
    fn on(self, r: Rect) -> Pos2 {
        r.center() + self.normal() * r.size() * 0.5
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Socket {
    node: usize,
    side: Side,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Connection {
    ends: [Socket; 2],
    arrows: [bool; 2],
    boundary: [bool; 2],
    title: String,
}

struct Link {
    connection: Connection,
    statement: Statement,
    ids: [Span; 2],
    sides: [Span; 2],
    flags: [Span; 2],
    stroke: Span,
    title: Option<Span>,
}

struct Network {
    nodes: Vec<Node>,
    links: Vec<Link>,
    align: Vec<[Socket; 2]>,
    indent: String,
}

impl Network {
    fn find(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|node| node.part.id == id)
    }
    fn sockets(&self, pin: Socket) -> &[usize] {
        &self.nodes[pin.node].sockets[pin.side as usize]
    }
    fn free(&self, pin: Socket, ignore: Option<usize>) -> bool {
        self.sockets(pin).iter().all(|&i| Some(i) == ignore)
    }
    fn inside(&self, owner: Option<usize>, target: usize) -> bool {
        // Source can be cyclic. A valid containment chain cannot be longer
        // than the number of declarations in the entire network.
        std::iter::successors(owner, |&i| self.nodes[i].part.parent)
            .take(self.nodes.len())
            .any(|i| i == target)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drag {
    Join(Socket),
    Reroute(usize, usize),
    Move(usize),
}

enum Selection {
    Node(usize, Part),
    Link(usize, Connection),
}

struct Topology {
    title: drawing::Title,
    net: Network,
    layout: layout::Plan,
    selection: Option<Selection>,
    drag: Option<Drag>,
    armed: Option<Socket>,
    note: Option<&'static str>,
    reveal: bool,
    focus_label: bool,
    output: Option<check::OutputCheck>,
}

impl Topology {
    fn read(s: &str) -> Result<Self, String> {
        let (title, net) = Network::read(s)?;
        let layout = layout::Plan::build(&net);
        let mut editor = Self {
            title,
            net,
            layout,
            selection: None,
            drag: None,
            armed: None,
            note: None,
            reveal: false,
            focus_label: false,
            output: None,
        };
        // Start on the busiest service so its ports and connections are visible.
        if let Some((i, _)) = editor.net.nodes.iter().enumerate().max_by_key(|(i, n)| {
            (
                n.part.kind == Kind::Service,
                n.sockets.iter().flatten().count(),
                std::cmp::Reverse(*i),
            )
        }) {
            editor.select(Some(i.into()));
        }
        Ok(editor)
    }
    fn select(&mut self, pick: Option<Pick>) {
        self.armed = None;
        self.note = None;
        if self.selected() == pick {
            return;
        }
        self.selection = pick.map(|p| match p {
            Pick::Port(port) => Selection::Node(port.node, self.net.nodes[port.node].part.clone()),
            Pick::Link(i) => Selection::Link(i, self.net.links[i].connection.clone()),
        });
    }
    fn restore(&mut self, view: &mut View) {
        let node = view
            .focus
            .take()
            .and_then(|name| self.net.find(&name))
            .map(Pick::from);
        let link = view
            .field_focus
            .take()
            .filter(|p| p.node < self.net.links.len())
            .map(|p| Pick::Link(p.node));
        if let Some(target) = node.or(link) {
            self.select(Some(target));
            self.reveal = view.manual;
        }
    }
    fn container(&self) -> Option<usize> {
        let Pick::Port(port) = self.selected()? else {
            return None;
        };
        let part = &self.net.nodes[port.node].part;
        if part.kind == Kind::Group {
            Some(port.node)
        } else {
            part.parent
        }
    }
}
