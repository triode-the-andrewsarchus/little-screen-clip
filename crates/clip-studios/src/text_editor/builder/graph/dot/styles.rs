//! Resolve inheritance once. A graphical override later writes only the
//! local statement, never the default which supplied the displayed value.
use super::*;
use canvas::Tip;
use egui::Color32;

impl Editor {
    pub(super) fn finish(&mut self, s: &str, g: &mut Graph) -> Result<(), String> {
        self.groups(s, g)?;
        let mut rows = 0;
        for node in &mut g.nodes[..self.places.len()] {
            labels::populate(s, node)?;
            rows += node.members.len();
            if rows > 512 {
                return Err("Design supports 512 record and table fields.".into());
            }
        }
        let cards = g
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| card(s, n, i >= self.places.len()))
            .collect();
        let mut wires = Vec::with_capacity(g.links.len());
        for (i, link) in g.links.iter_mut().enumerate() {
            let segment = &self.segments[i];
            let statement = &self.statements[segment.statement];
            link.label = labels::caption(s, &statement.style.props.label);
            link.rows = statement.rows(s, segment, &g.nodes);
            wires.push(wire(s, &statement.style, link, g.directed));
        }
        let parents = g.nodes.iter().map(|n| n.parent).collect::<Vec<_>>();
        let vertical = matches!(g.flow, Direction::Down | Direction::Up);
        g.board = Board::nested(cards, wires, &parents, vertical)?;
        g.board.undirected = !g.directed;
        if matches!(g.flow, Direction::Left | Direction::Up) {
            g.board.mirror(vertical);
        }
        Ok(())
    }

    fn groups(&mut self, s: &str, g: &mut Graph) -> Result<(), String> {
        for i in 1..self.scopes.len() {
            let scope = &self.scopes[i];
            let is_cluster = scope.name.to_ascii_lowercase().starts_with("cluster")
                || matches!(scope.graph.read(s, "cluster"), "true" | "1" | "yes");
            if scope.name.is_empty() && !is_cluster {
                continue;
            }
            if self.scopes[1..i].iter().any(|other| {
                !scope.name.is_empty() && other.name == scope.name && other.parent == scope.parent
            }) {
                return Err("Use Source for subgraphs reopened under the same name.".into());
            }
            let index = g.nodes.len();
            let parent = self.owner(scope.parent);
            let mut name = labels::caption(s, &scope.graph.props.label);
            if name.is_empty() {
                name = scope
                    .name
                    .strip_prefix("cluster_")
                    .unwrap_or(&scope.name)
                    .into();
            }
            g.nodes.push(Node {
                id: format!("#scope{i}"),
                name: if name.is_empty() {
                    format!("Cluster {i}")
                } else {
                    name
                },
                parent,
                key: scope.name.clone(),
                line: Some(scope.span.clone()),
                props: scope.graph.props.clone(),
                fixed_label: scope
                    .graph
                    .props
                    .label
                    .as_ref()
                    .is_some_and(|r| s[r.clone()].starts_with('<')),
                ..Default::default()
            });
            for &child in &scope.members {
                if g.nodes[child].parent != parent {
                    self.places[child].shared = true;
                    continue;
                }
                g.nodes[child].parent = Some(index);
            }
            let scope = &mut self.scopes[i];
            scope.heading = Some(index);
            scope.cluster = is_cluster;
        }
        Ok(())
    }
}

impl Statement {
    pub(super) fn port<'a>(&self, s: &'a str, end: &'a Endpoint, side: usize) -> &'a str {
        let key = ["tailport", "headport"][side];
        if self.attrs.other.contains_key(key) || end.suffix.is_empty() {
            self.style.read(s, key)
        } else {
            &end.suffix
        }
    }

    fn rows(&self, s: &str, segment: &Segment, nodes: &[Node]) -> [Option<usize>; 2] {
        std::array::from_fn(|side| {
            let end = &segment.ends[side];
            let name = self.port(s, end, side).split(':').next()?;
            if name.is_empty() {
                return None;
            }
            nodes[end.node]
                .members
                .iter()
                .position(|field| field.key == name)
        })
    }
}

pub(super) fn has(style: &str, word: &str) -> bool {
    style.split(',').any(|v| v.trim() == word)
}

pub(super) fn paint(s: &str, span: &Option<Span>) -> Option<Color32> {
    let text = Properties::text(s, span);
    let name = text.split([':', ';']).next()?;
    let color = clip_diagrams::diagram::graphviz_color(name)?;
    Some(Color32::from_rgba_unmultiplied(
        color.r, color.g, color.b, color.a,
    ))
}

fn card(s: &str, n: &Node, section: bool) -> Card {
    let mut card = n.card(s);
    let props = n.effective();
    let style = Properties::text(s, &props.style);
    let shape = Properties::text(s, &props.shape);
    card.stroke = paint(s, &props.stroke);
    card.color = if has(style, "filled") || has(style, "radial") {
        paint(s, &props.fill).or(card.stroke)
    } else {
        None
    };
    card.section = section;
    if section {
        card.detail = n.key.clone();
        card.shape = Shape::Box;
    } else if !n.members.is_empty() {
        card.shape = Shape::Box;
        card.rows = n
            .members
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let key = if f.key.is_empty() {
                    format!("{}", i + 1)
                } else {
                    f.key.clone()
                };
                (key, f.name.replace("\\n", " "))
            })
            .collect();
    } else if shape.is_empty() || shape == "doublecircle" {
        card.shape = Shape::Ellipse;
    } else if shape == "component" {
        card.shape = Shape::Component;
    } else if card.shape == Shape::Box && has(style, "rounded") {
        card.shape = Shape::Round;
    }
    card
}

fn wire(s: &str, style: &Attrs, link: &Link, directed: bool) -> Wire {
    let mut wire = Wire::new(link.from, link.to, &link.label);
    [wire.from, wire.to] = link.ports();
    let line = Properties::text(s, &style.props.style);
    wire.stroke = paint(s, &style.props.stroke);
    wire.dashed = has(line, "dashed") || has(line, "dotted");
    let dir = style.read(s, "dir");
    let ends = match dir {
        "both" => [true, true],
        "back" => [true, false],
        "none" => [false, false],
        _ => [false, directed || dir == "forward"],
    };
    wire.tips =
        std::array::from_fn(
            |i| match (ends[i], style.read(s, ["arrowtail", "arrowhead"][i])) {
                (false, _) | (_, "none") => Tip::Line,
                (_, "diamond") => Tip::Diamond(true),
                (_, "odiamond") => Tip::Diamond(false),
                _ => Tip::Arrow,
            },
        );
    wire
}
