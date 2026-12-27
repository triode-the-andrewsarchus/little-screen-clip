use super::*;
mod block;
mod d2;
mod dot;
mod properties;
mod sequence;
mod surface;
mod syntax;
use canvas::{Board, Card, Gesture, Pick, Port, Shape, Wire};
use properties::{Arrow, Direction, Properties};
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
    d2: d2::Tools,
    regions: Option<Box<block::Regions>>,
    picture: Option<Box<tikz::Picture>>,
    pub(super) sequence: bool,
    lanes: sequence::Lanes,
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
            d2: Default::default(),
            regions: None,
            picture: None,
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
            _ => Self::from_statements(format, source),
        }
    }

    fn from_statements(format: Format, source: &str) -> Result<Self, String> {
        let syntax = syntax::Syntax::new(format, source)?;
        let mut graph = Self::blank(format, syntax.sequence, syntax.end);
        if format == Format::Graphviz {
            graph.dot(syntax.end, source)?;
        } else {
            for (line, start, range) in statements(&source[..syntax.end]) {
                if line.is_empty() || ["//", "%%", "#", "'"].iter().any(|p| line.starts_with(p)) {
                    continue;
                }
                graph.read_line(&syntax, line, start, range);
                graph.enforce_limits()?;
            }
        }
        if graph.sequence {
            graph.lanes = sequence::Lanes::read(&graph, source);
        } else {
            graph.decorate(source)?;
        }
        if graph.sequence
            && format == Format::Plantuml
            && source.lines().any(|l| {
                [
                    "class ",
                    "object ",
                    "component ",
                    "usecase ",
                    "state ",
                    "interface ",
                ]
                .iter()
                .any(|p| l.trim().starts_with(p))
            })
        {
            return Err("This PlantUML drawing uses a different family. The sequence editor works with participants and messages.".into());
        }
        Ok(graph)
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

    fn read_line(
        &mut self,
        syntax: &syntax::Syntax,
        line: &str,
        start: usize,
        range: Range<usize>,
    ) {
        let span = |m: regex::Match<'_>| start + m.start()..start + m.end();
        self.read_nodes(syntax, line, span, range.clone());
        self.read_links(syntax, line, range, span);
    }
    fn read_nodes<'a>(
        &mut self,
        syntax: &syntax::Syntax,
        line: &'a str,
        span: impl Fn(regex::Match<'a>) -> Range<usize>,
        range: Range<usize>,
    ) {
        for captures in syntax.nodes.captures_iter(line).take(65) {
            let (id, label) = if self.format == Format::Plantuml && self.sequence {
                (2, 1)
            } else {
                (1, 2)
            };
            let i = self.index(&captures[id]);
            self.nodes[i].line = Some(range.clone());
            if let Some(m) = captures.get(label) {
                self.nodes[i].name = m.as_str().into();
                self.nodes[i].span = Some(span(m));
            }
        }
    }
    fn read_links<'a>(
        &mut self,
        syntax: &syntax::Syntax,
        line: &'a str,
        range: Range<usize>,
        span: impl Fn(regex::Match<'a>) -> Range<usize>,
    ) {
        if let Some(c) = syntax.link.captures(line) {
            let (mut a, mut b) = (&c[1], &c[if self.sequence { 3 } else { 2 }]);
            if self.sequence && c[2].starts_with('<') {
                std::mem::swap(&mut a, &mut b)
            }
            let from = self.index(a);
            let to = self.index(b);
            let label = c.get(if self.sequence { 4 } else { 3 });
            self.links.push(Link {
                operator: self.sequence.then(|| span(c.get(2).unwrap())),
                activation: if self.sequence {
                    c[2].chars()
                        .last()
                        .filter(|ch| matches!(*ch, '+' | '-') && !c[2].starts_with('<'))
                } else {
                    None
                },
                from,
                to,
                label: label.map_or("", |m| m.as_str()).into(),
                reply: self.sequence && c[2].contains("--"),
                line: Some(range.clone()),
                range,
                span: label.map(span),
                ..Default::default()
            });
        } else if self.sequence {
            if let Some(id) = line
                .strip_prefix("participant ")
                .or_else(|| line.strip_prefix("actor "))
                .filter(|s| identifier(s))
            {
                let i = self.index(id);
                self.nodes[i].line = Some(range);
            }
        } else if line.contains("->") {
            self.chain(line, range);
        }
    }
    fn chain(&mut self, line: &str, range: Range<usize>) {
        let names: Vec<_> = line
            .trim_end_matches(';')
            .split("->")
            .map(|s| {
                s.trim()
                    .trim_matches(['[', ']'])
                    .split('|')
                    .next()
                    .unwrap_or("")
            })
            .take(65)
            .collect();
        if names.iter().all(|n| identifier(n)) {
            for pair in names.windows(2) {
                let from = self.index(pair[0]);
                let to = self.index(pair[1]);
                self.links.push(Link {
                    from,
                    to,
                    label: String::new(),
                    reply: false,
                    line: None,
                    range: range.clone(),
                    ..Default::default()
                });
            }
        }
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
