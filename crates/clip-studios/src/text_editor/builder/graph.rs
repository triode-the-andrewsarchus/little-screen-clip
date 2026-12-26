use super::*;
mod syntax;

struct Node {
    id: String,
    name: String,
    span: Option<Range<usize>>,
}

struct Link {
    from: usize,
    to: usize,
    label: String,
    reply: bool,
    line: Option<Range<usize>>,
    span: Option<Range<usize>>,
}

pub(super) struct Graph {
    format: Format,
    sequence: bool,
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
        for (line, start, range) in statements(&source[..syntax.end]) {
            if line.is_empty() || ["//", "%%", "#", "'"].iter().any(|p| line.starts_with(p)) {
                continue;
            }
            graph.read_line(&syntax, line, start, range);
            if graph.nodes.len() > 64 || graph.links.len() > 256 {
                return Err("Design view fits 64 nodes and 256 connections.".into());
            }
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

    fn index(&mut self, id: &str) -> usize {
        if let Some(i) = self.nodes.iter().position(|n| n.id == id) {
            return i;
        }
        self.nodes.push(Node {
            id: id.into(),
            name: id.into(),
            span: None,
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
        self.read_nodes(syntax, line, span);
        self.read_links(syntax, line, range, span);
    }
    fn read_nodes<'a>(
        &mut self,
        syntax: &syntax::Syntax,
        line: &'a str,
        span: impl Fn(regex::Match<'a>) -> Range<usize>,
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
                from,
                to,
                label: label.map_or("", |m| m.as_str()).into(),
                reply: self.sequence && c[2].contains("--"),
                line: Some(range),
                span: label.map(span),
            });
        } else if self.sequence {
            if let Some(id) = line
                .strip_prefix("participant ")
                .or_else(|| line.strip_prefix("actor "))
                .filter(|s| identifier(s))
            {
                self.index(id);
            }
        } else if line.contains("->") {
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
                        span: None,
                    });
                }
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
    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let (mut edit, labeled) = self.toolbar(ui, s, p);
        let link = egui::ScrollArea::horizontal()
            .id_salt("links")
            .show(ui, |ui| {
                if self.nodes.is_empty() {
                    ui.label("Add a node to begin.");
                    None
                } else if self.sequence {
                    self.timeline(ui, p)
                } else {
                    self.matrix(ui, p)
                }
            })
            .inner;
        if let Some((a, b)) = link
            && (!labeled || plain(&self.message))
            && self.links.len() < 256
        {
            edit = Some(self.connect(s, a, b));
        }
        ui.separator();
        self.inspector(ui, s, p).or(edit)
    }
    fn toolbar(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> (Option<String>, bool) {
        let mut edit = None;
        let c4 = self.format == Format::Plantuml && !self.sequence;
        ui.horizontal_wrapped(|ui| {
            if c4 {
                for kind in ["Person", "System"] {
                    ui.selectable_value(&mut self.kind, kind, kind);
                }
            }
            let noun = if self.sequence { "Participant" } else { "Node" };
            field(ui, &mut self.name, noun, 154.);
            let valid = plain(&self.name)
                && (self.format != Format::Nomnoml || identifier(self.name.trim()));
            if action(
                ui,
                p,
                &format!("Add {}", noun.to_lowercase()),
                valid && self.nodes.len() < 64,
            ) {
                let at = if self.sequence {
                    self.links
                        .first()
                        .and_then(|l| l.line.as_ref())
                        .map_or(self.end, |r| r.start)
                } else {
                    self.end
                };
                edit = Some(insert(s, at, &self.statement(s)));
            }
        });
        let labeled = self.sequence || c4 || self.format == Format::Structurizr;
        if labeled {
            ui.horizontal_wrapped(|ui| {
                field(ui, &mut self.message, "Connection label", 185.);
                if self.sequence {
                    ui.selectable_value(&mut self.reply, false, "Request");
                    ui.selectable_value(&mut self.reply, true, "Reply");
                }
                if !plain(&self.message) {
                    ui.small("Use a plain text label.");
                }
            });
        }
        ui.separator();
        (edit, labeled)
    }
    fn inspector(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        if let Some(i) = self.selected {
            let link = &self.links[i];
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} → {}",
                    self.nodes[link.from].name, self.nodes[link.to].name
                ));
                if let Some(span) = &link.span {
                    field(ui, &mut self.rename, "Label", 140.);
                    if action(ui, p, "Apply", plain(&self.rename)) {
                        edit = Some(replace(s, span.clone(), &self.rename));
                    }
                }
                if self.sequence {
                    for (caption, step) in [("Earlier", -1), ("Later", 1)] {
                        if let Some(swapped) = Self::adjacent(&self.links, i, step)
                            && ui
                                .add(ButtonRole::Secondary.button(caption, p).compact())
                                .clicked()
                        {
                            edit = Some(swap(s, swapped));
                        }
                    }
                }
                if let Some(range) = &link.line {
                    if ui
                        .add(ButtonRole::Destructive.button("Remove link", p).compact())
                        .clicked()
                    {
                        edit = Some(replace(s, range.clone(), ""));
                    }
                } else {
                    ui.small("Part of a chain. Edit in Source.");
                }
            });
        }
        ui.collapsing(
            if self.sequence {
                "Participant labels"
            } else {
                "Node labels"
            },
            |ui| {
                for node in &mut self.nodes {
                    ui.horizontal_wrapped(|ui| {
                        ui.monospace(&node.id);
                        if let Some(range) = &node.span {
                            field(ui, &mut node.name, "Label", 165.);
                            if action(
                                ui,
                                p,
                                "Apply",
                                plain(&node.name) && s[range.clone()] != node.name,
                            ) {
                                edit = Some(replace(s, range.clone(), &node.name));
                            }
                        }
                    });
                }
            },
        );
        ui.small("Only recognized declarations and links appear here. Preview includes the full document.");
        edit
    }

    fn select(&mut self, i: usize) {
        self.rename = self.links[i].label.clone();
        self.selected = Some(i);
    }

    // Don't reorder across activation, grouping or comment boundaries.
    fn adjacent(links: &[Link], i: usize, step: isize) -> Option<[Range<usize>; 2]> {
        let j = i.checked_add_signed(step)?;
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

    fn timeline(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<(usize, usize)> {
        ui.small("Click sender then receiver to append a message. Select a message to edit.");
        let accent = crate::hex_to_c32(&p.harmonies.base);
        let step = 146.;
        let width = (self.nodes.len() as f32 * step).max(280.);
        let (r, response) = ui.allocate_exact_size(
            vec2(width, 58. + self.links.len() as f32 * 52.),
            Sense::click(),
        );
        let paint = ui.painter_at(r);
        let fg = ui.visuals().text_color();
        let x = |i: usize| r.left() + step * (i as f32 + 0.5);
        let mut link = None;
        for (i, node) in self.nodes.iter().enumerate() {
            let center = pos2(x(i), r.top() + 20.);
            let header = Rect::from_center_size(center, vec2(step - 10., 36.));
            let hover = response.hover_pos().is_some_and(|pt| header.contains(pt));
            let selected = self.start == Some(i);
            let style = &ui.visuals().widgets;
            paint.line_segment(
                [center, pos2(x(i), r.bottom())],
                style.noninteractive.bg_stroke,
            );
            paint.rect_filled(
                header,
                6.,
                if hover || selected {
                    ui.visuals().selection.bg_fill
                } else {
                    style.inactive.bg_fill
                },
            );
            paint.rect_stroke(
                header,
                6.,
                Stroke::new(
                    1.5,
                    if selected {
                        accent
                    } else {
                        style.inactive.bg_stroke.color
                    },
                ),
                StrokeKind::Inside,
            );
            paint.text(
                center,
                Align2::CENTER_CENTER,
                short(&node.name, 16),
                FontId::proportional(14.),
                fg,
            );
            if hover {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                if response.clicked() {
                    if let Some(from) = self.start.take() {
                        if from != i {
                            link = Some((from, i));
                        }
                    } else {
                        self.start = Some(i);
                    }
                }
            }
        }
        let mut select = None;
        for (k, e) in self.links.iter().enumerate() {
            let y = r.top() + 80. + k as f32 * 52.;
            let row = Rect::from_min_size(pos2(r.left(), y - 31.), vec2(width, 46.));
            let hover = response.hover_pos().is_some_and(|pt| row.contains(pt));
            if hover || self.selected == Some(k) {
                paint.rect_filled(row, 5., accent.gamma_multiply(0.14));
            }
            e.draw(&paint, pos2(x(e.from), y), pos2(x(e.to), y), accent, fg);
            if hover && response.clicked() {
                select = Some(k);
            }
        }
        if let Some(k) = select {
            self.select(k);
        }
        link
    }
}
impl Link {
    fn draw(
        &self,
        paint: &egui::Painter,
        a: egui::Pos2,
        b: egui::Pos2,
        accent: egui::Color32,
        fg: egui::Color32,
    ) {
        let stroke = Stroke::new(2., accent);
        if a != b {
            let d = (b - a).normalized();
            if self.reply {
                paint.extend(egui::Shape::dashed_line(&[a, b - d * 10.], stroke, 6., 4.));
            } else {
                paint.line_segment([a, b], stroke);
            }
            paint.arrow(b - d * 12., d * 12., stroke);
        }
        paint.text(
            a.lerp(b, 0.5) - vec2(0., 5.),
            Align2::CENTER_BOTTOM,
            short(&self.label, 26),
            FontId::proportional(13.),
            fg,
        );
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
fn short(label: &str, count: usize) -> String {
    let mut chars = label.chars();
    let mut text: String = chars.by_ref().take(count).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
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
        assert!(Graph::parse(Graphviz, "graph {a -- b}").is_err());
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
