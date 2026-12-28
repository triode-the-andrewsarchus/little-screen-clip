use super::*;
mod artwork;
mod block;
mod d2;
mod dot;
mod inspector;
mod palette;
mod properties;
mod sequence;
mod surface;
mod syntax;
use canvas::{Board, Card, Gesture, Pick, Port, Shape, Wire};
use properties::{Arrow, Direction, Properties};
mod lini;
mod tikz;

#[derive(Default)]
struct Node {
    parent: Option<usize>,
    members: Vec<Node>,
    constraint: String,
    key: String,
    fixed_label: bool,
    inherited: Properties,
    line: Option<Range<usize>>,
    props: Properties,
    position: Option<egui::Pos2>,
    id: String,
    name: String,
    span: Option<Range<usize>>,
}

#[derive(Default)]
struct Link {
    operator: Option<Range<usize>>,
    arrow: Arrow,
    activation: Option<char>,
    rows: [Option<usize>; 2],
    range: Range<usize>,
    props: Properties,
    from: usize,
    to: usize,
    label: String,
    reply: bool,
    line: Option<Range<usize>>,
    span: Option<Range<usize>>,
}

pub(super) struct Graph {
    format: Format,
    native: artwork::Input,
    create: palette::Create,
    d2: d2::Tools,
    dot: Option<Box<dot::Editor>>,
    regions: Option<Box<block::Regions>>,
    picture: Option<Box<tikz::Picture>>,
    scene: Option<Box<lini::Editor>>,
    pub(super) sequence: bool,
    lanes: Box<sequence::Lanes>,
    pub(super) board: Board,
    flow: Direction,
    directed: bool,
    direction: Option<Range<usize>>,
    selected_node: Option<usize>,
    note: Option<String>,
    end: usize,
    nodes: Vec<Node>,
    links: Vec<Link>,
    name: String,
    filter: String,
    message: String,
    reply: bool,
    start: Option<usize>,
    selected: Option<usize>,
    rename: String,
}

impl Graph {
    fn blank(format: Format, sequence: bool, end: usize) -> Self {
        Self {
            format,
            sequence,
            native: Default::default(),
            create: Default::default(),
            d2: Default::default(),
            dot: None,
            regions: None,
            picture: None,
            scene: None,
            lanes: Default::default(),
            board: Default::default(),
            flow: Direction::Right,
            direction: None,
            directed: true,
            selected_node: None,
            note: None,
            end,
            nodes: vec![],
            links: vec![],
            name: String::new(),
            filter: String::new(),
            message: if sequence { "Message" } else { "" }.into(),
            reply: false,
            start: None,
            selected: None,
            rename: String::new(),
        }
    }

    pub fn parse(format: Format, source: &str) -> Result<Self, String> {
        match format {
            Format::Blockdiag | Format::Actdiag => block::parse(format, source),
            Format::D2 => d2::parse(source),
            Format::Tikz => tikz::parse(source),
            Format::Seqdiag => sequence::seqdiag::parse(source),
            Format::Plantuml | Format::Mermaid if super::sequence(format, source) => {
                sequence::notation::parse(format, source)
            }
            Format::Graphviz => dot::parse(source),
            Format::Lini => lini::parse(source),
            _ => Err("This diagram family uses Source and Rendered.".to_owned()),
        }
    }

    fn enforce_limits(&self) -> Result<(), String> {
        if self.nodes.len() > 64 || self.links.len() > 256 {
            return Err("Design view fits 64 nodes and 256 connections.".into());
        }
        Ok(())
    }
    fn index(&mut self, id: &str) -> usize {
        if let Some(i) = self.nodes.iter().position(|n| n.id == id) {
            return i;
        }
        self.nodes.push(Node {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        });
        self.nodes.len() - 1
    }
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

impl Graph {
    fn endpoint(&self, port: Port) -> &Node {
        let node = &self.nodes[port.node];
        port.row.map_or(node, |i| &node.members[i])
    }

    fn select(&mut self, i: usize) {
        self.rename = self.links[i].label.clone();
        self.selected = Some(i);
    }

    // Don't reorder across activation, grouping or comment boundaries.
    fn adjacent(links: &[Link], i: usize, step: isize) -> Option<[Range<usize>; 2]> {
        let j = i.checked_add_signed(step)?;
        if links[i].activation.is_some() || links.get(j)?.activation.is_some() {
            return None;
        }
        let first = links[i.min(j)].line.clone()?;
        let last = links.get(i.max(j))?.line.clone()?;
        (first.end == last.start).then_some([first, last])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Format::*;
    #[test]
    fn reorder_only_adjacent_messages_without_crossing_control_blocks() {
        let source =
            "sequenceDiagram\r\n  A->>B: Hello\r\n  B-->>A: Ready\r\n  %% keep\r\n  A->>B: Again";
        let g = Graph::parse(Mermaid, source).unwrap();
        assert!(Graph::adjacent(&g.links, 0, -1).is_none());
        assert!(Graph::adjacent(&g.links, 1, 1).is_none());
        assert_eq!(
            swap(source, Graph::adjacent(&g.links, 1, -1).unwrap()),
            "sequenceDiagram\r\n  B-->>A: Ready\r\n  A->>B: Hello\r\n  %% keep\r\n  A->>B: Again"
        );
        assert!(!Graph::parse(Graphviz, "graph {a -- b}").unwrap().directed);
    }

    #[test]
    fn existing_diagrams_keep_authored_data_and_accept_links() {
        macro_rules! example {
            ($f:literal) => {
                include_str!(concat!("../../../../../docs/examples/diagrams/", $f))
            };
        }
        for (format, s, n) in [
            (Graphviz, example!("pipeline.gv"), 3),
            (D2, example!("pipeline.d2"), 4),
            (Lini, example!("pipeline.lini"), 3),
            (Blockdiag, example!("pipeline.blockdiag"), 4),
            (Actdiag, example!("review.actdiag"), 3),
            (Seqdiag, example!("request.seqdiag"), 3),
            (Plantuml, example!("sequence.puml"), 2),
            (Tikz, example!("native-tikz.tikz"), 3),
            (
                Mermaid,
                "sequenceDiagram\r\n  participant Dana\r\n  participant Eli\r\n  Dana->>Eli: Hello\r\n",
                2,
            ),
        ] {
            let mut g = Graph::parse(format, s).unwrap();
            assert_eq!(g.nodes.len(), n, "{format:?}");
            assert!(!g.links.is_empty(), "{format:?}");
            g.name = "Review".into();
            let added = insert(s, g.end, &g.statement(s));
            let edited = Graph::parse(format, &added).unwrap();
            assert_eq!(edited.nodes.len(), n + 1, "{format:?}: {added}");
            let linked = edited.connect(&added, 0, n);
            let result = Graph::parse(format, &linked).unwrap();
            let edge = result.links.last().unwrap();
            assert_eq!(replace(&linked, edge.line.clone().unwrap(), ""), added);
            super::super::tests::render(format, &linked);
        }
    }
}
