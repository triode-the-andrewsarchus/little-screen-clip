//! Keep language-specific spelling and geometry outside the interaction code.
use super::*;
use Format::*;
use egui::Color32;
use regex::Regex;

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
    fn set(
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

fn shape(item: &Node, s: &str) -> Shape {
    let shape = Properties::text(s, &item.effective().shape);
    match shape {
        "diamond" => Shape::Diamond,
        "oval" | "ellipse" | "circle" => Shape::Ellipse,
        "cylinder" | "database" => Shape::Storage,
        "roundedbox" | "ovalbox" | "stadium" => Shape::Round,
        "person" => Shape::Actor,
        _ => Shape::Box,
    }
}
impl Node {
    pub(super) fn effective(&self) -> Properties {
        self.props.clone().inherit(&self.inherited)
    }
    fn card(&self, s: &str) -> Card {
        let mut card = Card::new(&self.name);
        card.shape = shape(self, s);
        let style = self.effective();
        card.color = Color32::from_hex(Properties::text(s, &style.fill)).ok();
        card.stroke = Color32::from_hex(Properties::text(s, &style.stroke)).ok();
        card.detail = if !self.id.eq_ignore_ascii_case(&self.name) {
            self.id.clone()
        } else {
            String::new()
        };
        card.rows = self.members.iter().map(Node::row).collect();
        card.position = self.position.as_ref().map(|(_, point)| *point);
        card
    }
}

impl Graph {
    pub(super) fn decorate(&mut self, s: &str) -> Result<(), String> {
        if self.format == Tikz {
            self.tikz(s);
        }

        let cards = self.nodes.iter().map(|n| n.card(s)).collect();
        let wires = self
            .links
            .iter()
            .enumerate()
            .map(|(i, link)| {
                let mut wire = Wire::new(link.from, link.to, &link.label);
                [wire.from, wire.to] = link.ports();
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
        self.board = if self.nodes.iter().any(|n| n.parent.is_some()) {
            let parents: Vec<_> = self.nodes.iter().map(|n| n.parent).collect();
            Board::nested(cards, wires, &parents, vertical)?
        } else {
            Board::new(cards, wires, vertical)
        };
        if matches!(self.flow, Direction::Left | Direction::Up) {
            self.board.mirror(vertical);
        }
        Ok(())
    }
    fn tikz(&mut self, s: &str) {
        let xy = Regex::new(r"\bat\s*\(([-+\d.]+)\s*,\s*([-+\d.]+)\)").unwrap();
        for n in &mut self.nodes {
            let Some(line) = n.line.clone() else {
                continue;
            };
            let Some(c) = xy.captures(&s[line.clone()]) else {
                continue;
            };
            let (Ok(x), Ok(y)) = (c[1].parse::<f32>(), c[2].parse::<f32>()) else {
                continue;
            };
            if x.abs() > 1000. || y.abs() > 1000. {
                continue;
            }
            let range =
                line.start + c.get(1).unwrap().start()..line.start + c.get(2).unwrap().end();
            n.position = Some((range, pos2(x * 68., -y * 68.)));
        }
    }
    pub(super) fn move_node(&self, s: &str, i: usize, delta: Vec2) -> Option<String> {
        let (range, point) = self.nodes[i].position.as_ref()?;
        let xy = *point + delta;
        let unit = |v: f32| (v / 6.8).round() / 10.;
        Some(replace(
            s,
            range.clone(),
            &format!("{},{}", unit(xy.x), unit(-xy.y)),
        ))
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
            ],
            D2 => &[
                ("Box", "rectangle"),
                ("Ellipse", "oval"),
                ("Decision", "diamond"),
                ("Storage", "cylinder"),
                ("Person", "person"),
                ("Table", "sql_table"),
                ("Class", "class"),
            ],
            Blockdiag | Actdiag => &[
                ("Box", "box"),
                ("Round", "roundedbox"),
                ("Decision", "diamond"),
                ("Ellipse", "ellipse"),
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
        node.props
            .set_stroke(s, color)
            .unwrap_or_else(|| insert(s, self.end, &format!("  {} [color=\"{color}\"];", node.id)))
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
