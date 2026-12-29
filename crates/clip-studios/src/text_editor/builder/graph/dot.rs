//! Graphviz DOT has lexical scope and shared statements. Both the native
//! artwork and the row/port canvas address this same source index.
use super::*;
use std::collections::BTreeMap;

mod connection;
mod edit;
mod panel;
mod tools;
use canvas::View;
#[cfg(test)]
mod examples;
mod labels;
mod source;
mod styles;
mod tokens;

type Span = Range<usize>;

pub(super) const SHAPES: &[tools::Choice] = &[
    ("Node", ""),
    ("Record", "record"),
    ("Box", "box"),
    ("Decision", "diamond"),
    ("Ellipse", "ellipse"),
    ("Storage", "cylinder"),
    ("Circle", "circle"),
    ("End", "doublecircle"),
    ("Note", "note"),
    ("Component", "component"),
    ("Folder", "folder"),
    ("Hexagon", "hexagon"),
    ("Input", "parallelogram"),
    ("Square", "square"),
    ("Triangle", "triangle"),
    ("Text", "plaintext"),
];

#[derive(Default, Clone)]
struct Attrs {
    props: Properties,
    other: BTreeMap<String, Span>,
}

impl Attrs {
    fn put(&mut self, key: &str, value: Span) {
        let target = match key {
            "label" => &mut self.props.label,
            "shape" => &mut self.props.shape,
            "color" => &mut self.props.stroke,
            "fillcolor" => &mut self.props.fill,
            "style" => &mut self.props.style,
            "rankdir" | "cluster" | "dir" | "headport" | "tailport" | "penwidth" | "arrowhead"
            | "arrowtail" | "key" | "lhead" | "ltail" | "splines" => {
                self.other.insert(key.into(), value);
                return;
            }
            _ => return,
        };
        *target = Some(value);
    }

    fn over(mut self, base: &Self) -> Self {
        self.props = self.props.inherit(&base.props);
        for (key, value) in &base.other {
            self.other
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        self
    }

    fn read<'a>(&self, s: &'a str, key: &str) -> &'a str {
        Properties::text(s, &self.other.get(key).cloned())
    }
}

#[derive(Default)]
struct Scope {
    name: String,
    parent: usize,
    span: Span,
    close: usize,
    graph: Attrs,
    node: Attrs,
    edge: Attrs,
    members: Vec<usize>,
    // Set in source order after parsing. Only named groups and clusters
    // need visible headings. Rank lists still contribute membership.
    heading: Option<usize>,
    cluster: bool,
    compound: bool,
}

#[derive(Default)]
struct Place {
    first: Span,
    // A declaration can be moved only if nothing else pins this node in
    // the same region, such as a chain or rank block.
    declarations: Vec<(usize, Span)>,
    references: Vec<usize>,
    shared: bool,
}

#[derive(Clone, Default)]
struct Endpoint {
    node: usize,
    span: Span,
    suffix: String,
    name_len: usize,
}

struct Statement {
    attrs: Attrs,
    style: Attrs,
    count: usize,
    // Nonempty for a chain of individual nodes, including ports.
    chain: Vec<Span>,
    scope: usize,
}

struct Segment {
    statement: usize,
    ends: [Endpoint; 2],
}

#[derive(Default)]
pub(super) struct Editor {
    filter: String,
    shape: &'static str,
    strict: bool,
    custom_ids: bool,
    scopes: Vec<Scope>,
    places: Vec<Place>,
    statements: Vec<Statement>,
    segments: Vec<Segment>,
}

fn body(s: &str, span: &Span) -> Span {
    if s[span.clone()].starts_with('"') {
        span.start + 1..span.end - 1
    } else {
        span.clone()
    }
}

impl Editor {
    pub(super) fn group(&self, name: &str) -> Option<Pick> {
        let key = name.strip_prefix("graph-0-")?;
        if let Some(value) = key.strip_prefix("clust") {
            let i: usize = value.parse().ok()?;
            let scope = self.scopes.get(i)?;
            return scope.heading.filter(|_| scope.cluster).map(Pick::from);
        }
        let number = |suffix: &str| suffix.parse::<usize>().ok()?.checked_sub(1);
        if let Some(value) = key.strip_prefix("node") {
            let i = number(value)?;
            return (i < self.places.len()).then_some(Pick::from(i));
        }
        let i = number(key.strip_prefix("edge")?)?;
        (i < self.segments.len()).then_some(Pick::Link(i))
    }

    fn owner(&self, mut i: usize) -> Option<usize> {
        while i > 0 {
            let scope = &self.scopes[i];
            if scope.heading.is_some() {
                return scope.heading;
            }
            i = scope.parent;
        }
        None
    }
    fn scope(&self, heading: Option<usize>) -> usize {
        heading
            .and_then(|h| self.scopes.iter().position(|r| r.heading == Some(h)))
            .unwrap_or(0)
    }
}

fn report(g: &mut Graph, draft: edit::Draft) -> Option<String> {
    match draft {
        Ok(text) => Some(text),
        Err(reason) => {
            g.note = Some(reason.into());
            None
        }
    }
}

pub(super) use source::parse;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_keep_comments_quotes_and_neighbours_in_compact_dot() {
        let s = "digraph G { a [color=\"#111222\", label=\"a; → }\"]; b; a->b [label=\"keep\"]; // café\r\n}";
        let graph = Graph::parse(Format::Graphviz, s).unwrap();
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.links.len(), 1);
        assert_eq!(graph.nodes[0].name, "a; → }");
        assert_eq!(
            graph.border(s, 0, "#990066"),
            s.replace("#111222", "#990066")
        );
        assert_eq!(
            graph.links[0].props.set_stroke(s, "#123456").unwrap(),
            s.replace("keep\"]", "keep\", color=\"#123456\"]")
        );
        let next = graph.label(s, 0, "مرحبا").unwrap();
        assert_eq!(next, s.replace("a; → }", "مرحبا"));
        assert_eq!(
            graph.label(s, 1, "Move").unwrap(),
            s.replace(" b;", " b [label=\"Move\"];")
        );
        assert_eq!(
            graph.links[0].props.set_label(s, "Send").unwrap(),
            s.replace("keep", "Send")
        );
        assert_eq!(
            replace(s, graph.links[0].line.clone().unwrap(), ""),
            s.replace(" a->b [label=\"keep\"];", "")
        );
        assert!(Graph::parse(Format::Graphviz, "digraph x {}\ndigraph y {}").is_err());
    }

    #[test]
    fn undirected_graphs_and_labelled_d2_preserve_their_link_operators() {
        let s = "graph G {\n a -- b;\n c;\n}";
        let graph = Graph::parse(Format::Graphviz, s).unwrap();
        assert_eq!(graph.links.len(), 1);
        let new = graph.connect(s, 0, 2);
        assert!(new.contains("a -- c;"));
        super::super::super::tests::render(Format::Graphviz, &new);
        let s = "a: Input\nb: Output\na -> b: Receive";
        let graph = Graph::parse(Format::D2, s).unwrap();
        assert_eq!(graph.links[0].label, "Receive");
        let next = graph.reshape(s, 0, "diamond").unwrap();
        let next = Graph::parse(Format::D2, &next)
            .unwrap()
            .reshape(&next, 0, "cylinder")
            .unwrap();
        assert_eq!(next.matches("a.shape").count(), 1);
        super::super::super::tests::render(Format::D2, &next);
    }

    #[test]
    fn moving_explicit_tikz_node_keeps_user_paths_and_other_nodes() {
        let s = include_str!("../../../../../../docs/examples/diagrams/native-tikz.tikz");
        let graph = Graph::parse(Format::Tikz, s).unwrap();
        let next = graph.move_node(s, 1, vec2(34., 68.)).unwrap();
        assert_eq!(next, s.replace("at (3.5,0)", "at (4,-1)"));
        super::super::super::tests::render(Format::Tikz, &next);
    }

    #[test]
    fn fill_writes_only_local_overrides_and_preserves_defaults() {
        let s = r#"digraph G {
  node [style="rounded",shape=box];
  one [label="One"];
  subgraph cluster { node [style="dashed,filled"]; two; }
  three [color="navy"]; three [label="Three"];
  one -> two -> three;
}"#;
        let graph = Graph::parse(Format::Graphviz, s).unwrap();
        assert_eq!(graph.nodes[2].name, "Three");
        assert_eq!(
            graph.fill(s, 1, "#123456").unwrap(),
            s.replace("two;", "two [fillcolor=\"#123456\"];")
        );
        let chain = graph.links[1].props.set_stroke(s, "#ff7755").unwrap();
        assert_eq!(
            chain,
            s.replace("two -> three;", "two -> three [color=\"#ff7755\"];")
        );
        let edited = Graph::parse(Format::Graphviz, &chain).unwrap();
        for link in edited.links {
            assert!(link.line.is_none());
            assert_eq!(Properties::text(&chain, &link.props.stroke), "#ff7755");
        }
        let next = graph.fill(s, 2, "#111222").unwrap();
        assert_eq!(
            next,
            s.replace(
                r#"label="Three""#,
                r##"label="Three", fillcolor="#111222", style="rounded,filled""##
            )
        );
        let again = Graph::parse(Format::Graphviz, &next)
            .unwrap()
            .fill(&next, 2, "#112233")
            .unwrap();
        assert_eq!(again, next.replace("#111222", "#112233"));
        super::super::super::tests::render(Format::Graphviz, &again);
    }

    #[test]
    fn preserves_the_direction_spelling_and_untouched_statements() {
        for (f, s) in [
            (Format::D2, "direction: left\na -> b"),
            (Format::Graphviz, "digraph { rankdir=\"RL\"; a -> b; }"),
        ] {
            let g = Graph::parse(f, s).unwrap();
            assert_eq!(g.flow, Direction::Left);
            for flow in Direction::ALL {
                let next = g.redirect(s, flow).unwrap();
                let parsed = Graph::parse(f, &next).unwrap();
                assert_eq!(parsed.flow, flow);
                assert_eq!(parsed.redirect(&next, Direction::Left).unwrap(), s);
            }
        }
    }
}
