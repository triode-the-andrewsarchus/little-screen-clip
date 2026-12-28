//! Keep language-specific spelling and geometry outside the interaction code.
use super::*;
use Format::*;
use egui::Color32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Direction {
    Right,
    Down,
    Left,
    Up,
}
impl Direction {
    pub const ALL: [Self; 4] = [Self::Right, Self::Down, Self::Left, Self::Up];
    pub fn name(self) -> &'static str {
        match self {
            Self::Right => "Right",
            Self::Down => "Down",
            Self::Left => "Left",
            Self::Up => "Up",
        }
    }
    fn dot(self) -> &'static str {
        match self {
            Self::Right => "LR",
            Self::Down => "TB",
            Self::Left => "RL",
            Self::Up => "BT",
        }
    }
    pub fn parse(token: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|d| d.dot().eq_ignore_ascii_case(token) || d.name().eq_ignore_ascii_case(token))
            .unwrap_or(Self::Down)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Arrow {
    #[default]
    Forward,
    Reverse,
    Both,
    Line,
}
impl Arrow {
    pub(super) fn read(s: &str) -> Option<Self> {
        Some(match s {
            "->" => Self::Forward,
            "<-" => Self::Reverse,
            "<->" => Self::Both,
            "--" => Self::Line,
            _ => return None,
        })
    }
    pub(super) fn endpoints<T>(self, a: T, b: T) -> (T, T) {
        if self == Self::Reverse {
            (b, a)
        } else {
            (a, b)
        }
    }
}

impl Arrow {
    pub(super) fn style(self, wire: &mut Wire) {
        use canvas::Tip;
        match self {
            Self::Line => wire.tips = [Tip::Line; 2],
            Self::Both => wire.tips = [Tip::Arrow; 2],
            _ => {}
        }
    }
    pub(super) fn token(self) -> &'static str {
        match self {
            Self::Forward => "->",
            Self::Reverse => "<-",
            Self::Both => "<->",
            Self::Line => "--",
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Forward => "Forward",
            Self::Reverse => "Reverse",
            Self::Both => "Two-way",
            Self::Line => "Line",
        }
    }

    pub(super) fn choose(&mut self, ui: &mut Ui, salt: &str) {
        egui::ComboBox::from_id_salt(salt)
            .width(94.)
            .selected_text(self.name())
            .show_ui(ui, |ui| {
                for mode in [Self::Forward, Self::Reverse, Self::Both, Self::Line] {
                    ui.selectable_value(self, mode, format!("{}    {}", mode.name(), mode.token()));
                }
            });
    }
}

#[derive(Default, Clone)]
pub(super) struct Properties {
    pub label: Option<Range<usize>>,
    pub shape: Option<Range<usize>>,
    pub fill: Option<Range<usize>>,
    pub stroke: Option<Range<usize>>,
    pub style: Option<Range<usize>>,
    pub brackets: bool,
    pub append: Option<usize>,
}

impl Properties {
    pub(super) fn set(
        &self,
        source: &str,
        span: &Option<Range<usize>>,
        key: &str,
        value: &str,
    ) -> Option<String> {
        self.update(source, &[(span, key, value)])
    }
    fn update(
        &self,
        source: &str,
        entries: &[(&Option<Range<usize>>, &str, &str)],
    ) -> Option<String> {
        let mut additions = vec![];
        let mut changes = vec![];
        for &(range, key, value) in entries {
            let token = format!("\"{value}\"");
            if let Some(span) = range {
                changes.push((span.clone(), token));
            } else {
                additions.push(format!("{key}={token}"));
            }
        }
        if !additions.is_empty() {
            let at = self.append?;
            let text = self.attributes(source, at, &additions.join(", "));
            changes.push((at..at, text));
        }
        Some(patches(source, changes))
    }
    fn attributes(&self, source: &str, at: usize, values: &str) -> String {
        let prefix = if self.brackets {
            if source[..at].trim_end().ends_with(['[', ',', ';']) {
                ""
            } else {
                ", "
            }
        } else {
            " ["
        };
        let suffix = if self.brackets { "" } else { "]" };
        format!("{prefix}{values}{suffix}")
    }
    pub(super) fn inherit(mut self, base: &Self) -> Self {
        self.label = self.label.or_else(|| base.label.clone());
        self.shape = self.shape.or_else(|| base.shape.clone());
        self.fill = self.fill.or_else(|| base.fill.clone());
        self.stroke = self.stroke.or_else(|| base.stroke.clone());
        self.style = self.style.or_else(|| base.style.clone());
        self
    }
    pub(super) fn text<'a>(s: &'a str, span: &Option<Range<usize>>) -> &'a str {
        span.as_ref()
            .map_or("", |r| s[r.clone()].trim_matches(['"', '\'']))
    }
    pub fn dashed(&self, s: &str) -> bool {
        Self::text(s, &self.style).contains("dashed")
    }
    pub fn set_stroke(&self, s: &str, color: &str) -> Option<String> {
        self.set(s, &self.stroke, "color", color)
    }
    pub fn set_label(&self, s: &str, value: &str) -> Option<String> {
        self.set(s, &self.label, "label", value)
    }
    pub fn toggle_dash(&self, s: &str) -> Option<String> {
        let style = Self::text(s, &self.style);
        if !matches!(style, "" | "solid" | "dashed") {
            return None;
        }
        self.set(
            s,
            &self.style,
            "style",
            if style == "dashed" { "solid" } else { "dashed" },
        )
    }
}

pub(super) fn shape(kind: &str) -> Shape {
    match kind {
        "diamond" | "minidiamond" => Shape::Diamond,
        "oval" | "ellipse" | "circle" => Shape::Ellipse,
        "cylinder" | "database" | "flowchart.database" => Shape::Storage,
        "note" | "document" | "file" | "page" => Shape::File,
        "roundedbox" | "ovalbox" | "stadium" | "flowchart.terminator" => Shape::Round,
        "person" | "actor" => Shape::Actor,
        "beginpoint" => Shape::Start,
        "endpoint" => Shape::End,
        _ => Shape::Box,
    }
}
impl Node {
    pub(super) fn effective(&self) -> Properties {
        self.props.clone().inherit(&self.inherited)
    }
    pub(super) fn card(&self, s: &str) -> Card {
        let mut card = Card::new(&self.name);
        let style = self.effective();
        card.shape = shape(Properties::text(s, &style.shape));
        card.color = Color32::from_hex(Properties::text(s, &style.fill)).ok();
        card.stroke = Color32::from_hex(Properties::text(s, &style.stroke)).ok();
        card.detail = if !self.id.eq_ignore_ascii_case(&self.name) {
            self.id.clone()
        } else {
            String::new()
        };
        card.rows = self.members.iter().map(Node::row).collect();
        card.position = self.position;
        card
    }
}

impl Graph {
    pub(super) fn decorate(&mut self, s: &str) -> Result<(), String> {
        let cards = self.nodes.iter().map(|n| n.card(s)).collect();
        let wires = self
            .links
            .iter()
            .enumerate()
            .map(|(i, link)| {
                let mut wire = Wire::new(link.from, link.to, &link.label);
                [wire.from, wire.to] = link.ports();
                if self.regions.is_some() {
                    block::style(s, link, &mut wire);
                } else {
                    link.arrow.style(&mut wire);
                }
                if !self.directed {
                    wire.tips[1] = canvas::Tip::Line
                }
                wire.dashed = link.props.dashed(s);
                wire.stroke = Color32::from_hex(Properties::text(s, &link.props.stroke)).ok();
                if self.format == D2 {
                    self.d2.wire(s, i, &mut wire);
                }
                wire
            })
            .collect();
        let vertical = matches!(self.flow, Direction::Down | Direction::Up);
        self.board = if let Some(regions) = &self.regions {
            regions.decorate(s, cards, wires, vertical)?
        } else if self.nodes.iter().any(|n| n.parent.is_some()) {
            let parents: Vec<_> = self.nodes.iter().map(|n| n.parent).collect();
            Board::nested(cards, wires, &parents, vertical)?
        } else {
            Board::new(cards, wires, vertical)
        };
        self.board.undirected = !self.directed;
        if matches!(self.flow, Direction::Left | Direction::Up) {
            self.board.mirror(vertical);
        }
        Ok(())
    }
    pub(super) fn label(&self, s: &str, i: usize, name: &str) -> Option<String> {
        let n = &self.nodes[i];
        if n.props.append.is_some() {
            return n.props.set_label(s, name);
        }
        if self.format == D2 {
            return n.d2_label(s, name);
        }
        if let Some(span) = &n.span {
            return Some(replace(s, span.clone(), name));
        }
        let id = &n.id;
        let statement = match self.format {
            Graphviz | Blockdiag | Actdiag => format!("  {id} [label=\"{name}\"];"),
            _ => return None,
        };
        Some(insert(s, self.end, &statement))
    }
    pub(super) fn shapes(&self) -> &'static [(&'static str, &'static str)] {
        match self.format {
            Graphviz => &[
                ("Box", "box"),
                ("Ellipse", "ellipse"),
                ("Decision", "diamond"),
                ("Storage", "cylinder"),
                ("Circle", "circle"),
                ("End", "doublecircle"),
                ("Note", "note"),
                ("Component", "component"),
                ("Folder", "folder"),
                ("Hexagon", "hexagon"),
                ("Text", "plaintext"),
            ],
            D2 => d2::CHOICES,
            Blockdiag | Actdiag => &[
                ("Box", "box"),
                ("Rounded", "roundedbox"),
                ("Decision", "diamond"),
                ("Storage", "flowchart.database"),
                ("Start", "beginpoint"),
                ("End", "endpoint"),
                ("Input", "flowchart.input"),
                ("Note", "note"),
                ("Actor", "actor"),
                ("Mail", "mail"),
                ("Circle", "circle"),
                ("Ellipse", "ellipse"),
                ("Loop in", "flowchart.loopin"),
                ("Loop out", "flowchart.loopout"),
                ("Terminator", "flowchart.terminator"),
                ("Square", "square"),
            ],
            _ => &[],
        }
    }
    pub(super) fn reshape(&self, s: &str, i: usize, value: &str) -> Option<String> {
        let node = &self.nodes[i];
        if self.format == D2 {
            return Some(if let Some(span) = &node.props.shape {
                replace(s, span.clone(), value)
            } else {
                insert(s, self.end, &format!("{}.shape: {value}", node.id))
            });
        }
        node.props
            .set(s, &node.props.shape, "shape", value)
            .or_else(|| {
                Some(insert(
                    s,
                    self.end,
                    &format!("  {} [shape={value}];", node.id),
                ))
            })
    }
    pub(super) fn redirect(&self, s: &str, flow: Direction) -> Option<String> {
        let (word, stmt) = match self.format {
            Graphviz => {
                let word = flow.dot().to_owned();
                (word.clone(), format!("  rankdir={word};"))
            }
            Blockdiag | Actdiag => {
                let word = if flow == Direction::Down {
                    "portrait"
                } else {
                    "landscape"
                };
                (word.to_owned(), format!("  orientation = {word};"))
            }
            D2 => {
                let word = flow.name().to_ascii_lowercase();
                (word.clone(), format!("direction: {word}"))
            }
            _ => return None,
        };
        Some(if let Some(r) = &self.direction {
            replace(s, r.clone(), &word)
        } else {
            insert(s, self.end, &stmt)
        })
    }
}

impl Graph {
    pub(super) fn border(&self, s: &str, i: usize, color: &str) -> String {
        let node = &self.nodes[i];
        if self.format == D2 {
            return node.d2_color(s, "stroke", &node.props.stroke, color);
        }
        let key = if self.regions.is_some() {
            "linecolor"
        } else {
            "color"
        };
        node.props
            .set(s, &node.props.stroke, key, color)
            .unwrap_or_else(|| insert(s, self.end, &format!("  {} [{key}=\"{color}\"];", node.id)))
    }
    pub(super) fn fill(&self, s: &str, i: usize, color: &str) -> Option<String> {
        let node = &self.nodes[i];
        let props = &node.props;
        let id = &node.id;
        let key = match self.format {
            Graphviz => "fillcolor",
            D2 => return Some(node.d2_color(s, "fill", &props.fill, color)),
            _ => "color",
        };
        let style = Properties::text(s, &node.effective().style);
        let needs_fill =
            self.format == Graphviz && !style.split(',').any(|word| word.trim() == "filled");
        let styles = if style.is_empty() {
            "filled".into()
        } else {
            format!("{style},filled")
        };
        if props.append.is_none() {
            let option = if needs_fill {
                format!(", style=\"{styles}\"")
            } else {
                String::new()
            };
            return Some(insert(
                s,
                self.end,
                &format!("  {id} [{key}=\"{color}\"{option}];"),
            ));
        }
        let mut entries = vec![(&props.fill, key, color)];
        if needs_fill {
            entries.push((&props.style, "style", &styles));
        }
        props.update(s, &entries)
    }
}

impl Arrow {
    // Ports follow the direction of travel even for an authored reverse arrow.
    pub(super) fn connection_mark(self) -> &'static str {
        match self {
            Self::Line => "—",
            Self::Both => "↔",
            _ => "→",
        }
    }
}
