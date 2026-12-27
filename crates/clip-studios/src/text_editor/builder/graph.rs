use super::*;
mod dot;
mod properties;
mod sequence;
mod surface;
mod syntax;
use canvas::{Board, Card, Gesture, Pick, Shape, Wire};
use properties::{Direction, Properties};

#[derive(Default)]
struct Node {
    inherited: Properties,
    line: Option<Range<usize>>,
    props: Properties,
    kind: String,
    position: Option<(Range<usize>, egui::Pos2)>,
    group: String,
    id: String,
    name: String,
    span: Option<Range<usize>>,
}

#[derive(Default)]
struct Link {
    operator: Option<Range<usize>>,
    activation: Option<char>,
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
    kind: &'static str,
    message: String,
    reply: bool,
    start: Option<usize>,
    selected: Option<usize>,
    rename: String,
}

impl Graph {
    pub fn parse(format: Format, source: &str) -> Result<Self, String> {
        let syntax = syntax::Syntax::new(format, source)?;
        let mut graph = Self {
            format,
            sequence: syntax.sequence,
            lanes: Default::default(),
            board: Default::default(),
            flow: Direction::Right,
            direction: None,
            directed: true,
            selected_node: None,
            note: None,
            end: syntax.end,
            nodes: vec![],
            links: vec![],
            name: String::new(),
            kind: "System",
            message: if syntax.sequence { "Message" } else { "Uses" }.into(),
            reply: false,
            start: None,
            selected: None,
            rename: String::new(),
        };
        if matches!(
            format,
            Format::Graphviz | Format::Blockdiag | Format::Actdiag
        ) {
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
            if self.format == Format::D2
                && matches!(&captures[id], "direction" | "vars" | "classes" | "style")
            {
                continue;
            }
            let i = self.index(&captures[id]);
            if self.format != Format::Nomnoml || self.nodes[i].line.is_none() {
                self.nodes[i].line = Some(range.clone());
            }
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
                props: Default::default(),
                span: label.map(span),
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

    fn matrix(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<(usize, usize)> {
        ui.small("From row → to column     ·     Click an empty cell to link or a dot to inspect");
        let n = self.nodes.len();
        let size = 32.;
        let width = 166.;
        let (rect, response) = ui.allocate_exact_size(
            vec2(width + size * n as f32, size * (n + 1) as f32),
            Sense::click(),
        );
        let accent = crate::hex_to_c32(&p.harmonies.base);
        let paint = ui.painter_at(rect);
        let fg = ui.visuals().text_color();
        let mut occupied = vec![None; n * n];
        for (k, e) in self.links.iter().enumerate() {
            occupied[e.from * n + e.to] = Some(k);
        }
        let mut link = None;
        let mut select = None;
        let hovered = response.hover_pos();
        for (i, node) in self.nodes.iter().enumerate() {
            let y = rect.top() + (i as f32 + 1.5) * size;
            let x = rect.left() + width + (i as f32 + 0.5) * size;
            let active = hovered
                .is_some_and(|pt| (pt.y - y).abs() < size * 0.5 || (pt.x - x).abs() < size * 0.5);
            let ink = if active { accent } else { fg };
            paint.text(
                pos2(x, rect.top() + size / 2.),
                Align2::CENTER_CENTER,
                i + 1,
                FontId::monospace(13.),
                ink,
            );
            paint.text(
                pos2(rect.left() + 4., y),
                Align2::LEFT_CENTER,
                format!("{:02}   {}", i + 1, short(&node.name, 16)),
                FontId::proportional(14.),
                ink,
            );
            for j in 0..n {
                let center = pos2(rect.left() + width + (j as f32 + 0.5) * size, y);
                let cell = Rect::from_center_size(center, vec2(size - 3., size - 3.));
                if !ui.is_rect_visible(cell) {
                    continue;
                }
                let entry = occupied[i * n + j];
                let hover = hovered.is_some_and(|pt| cell.contains(pt));
                draw_cell(
                    &paint,
                    ui.visuals(),
                    cell,
                    hover,
                    i == j,
                    entry.map(|k| self.selected == Some(k)),
                    accent,
                );
                if hover && (i != j || entry.is_some()) {
                    response
                        .clone()
                        .on_hover_text(format!("{} → {}", node.name, self.nodes[j].name));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if response.clicked() {
                        if entry.is_some() {
                            select = entry;
                        } else {
                            link = Some((i, j));
                        }
                    }
                }
            }
        }
        if let Some(k) = select {
            self.select(k);
        }
        link
    }
}

fn draw_cell(
    paint: &egui::Painter,
    visuals: &egui::Visuals,
    cell: Rect,
    hover: bool,
    diagonal: bool,
    entry: Option<bool>,
    accent: egui::Color32,
) {
    let center = cell.center();
    let fg = visuals.text_color();
    let fill = if hover {
        visuals.widgets.hovered.bg_fill
    } else {
        visuals.faint_bg_color
    };
    paint.rect_filled(cell, 4., fill);
    if let Some(selected) = entry {
        paint.circle_filled(center, 6., accent);
        if selected {
            paint.rect_stroke(cell, 4., Stroke::new(2., accent), StrokeKind::Inside);
        }
    } else if diagonal {
        paint.line_segment(
            [center - vec2(4., 4.), center + vec2(4., 4.)],
            Stroke::new(1., fg),
        );
    } else if hover {
        paint.text(
            center,
            Align2::CENTER_CENTER,
            "+",
            FontId::proportional(18.),
            fg,
        );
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
            (Nomnoml, example!("pipeline.nomnoml"), 3),
            (Blockdiag, example!("pipeline.blockdiag"), 4),
            (Actdiag, example!("review.actdiag"), 3),
            (Seqdiag, example!("request.seqdiag"), 3),
            (Plantuml, example!("sequence.puml"), 2),
            (Plantuml, example!("architecture.puml"), 2),
            (Tikz, example!("native-tikz.tikz"), 3),
            (Structurizr, example!("stages.structurizr"), 2),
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
