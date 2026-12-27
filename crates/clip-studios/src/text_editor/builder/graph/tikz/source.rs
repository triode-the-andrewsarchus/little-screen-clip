//! A lexical index, never a macro expander. Expressions, comments inside
//! arguments and unrecognized coordinate systems remain opaque.
use super::*;
mod scan;
use scan::{Token, Tokens};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Command {
    Node,
    Coordinate,
    Connect,
    Line,
    Rectangle,
    Circle,
    Curve,
    Path,
}

impl Command {
    pub fn name(self) -> &'static str {
        match self {
            Self::Node => "Node",
            Self::Coordinate => "Coordinate",
            Self::Connect => "Connection",
            Self::Line => "Line",
            Self::Rectangle => "Rectangle",
            Self::Circle => "Circle",
            Self::Curve => "Bézier curve",
            Self::Path => "Path",
        }
    }
    fn read(cmd: &str, s: &str, parts: &[Token]) -> Self {
        let has = |key: &str| parts.iter().any(|p| &s[p.span.clone()] == key);
        match cmd {
            "node" => Self::Node,
            "coordinate" => Self::Coordinate,
            _ if has("controls") => Self::Curve,
            _ if has("rectangle") => Self::Rectangle,
            _ if has("circle") => Self::Circle,
            _ if has("--") => Self::Line,
            _ => Self::Path,
        }
    }
}

#[derive(Clone, Debug)]
struct Dimension {
    value: f32,
    number: Range<usize>,
    unit: f32,
}
impl Dimension {
    fn read(s: &str, range: Range<usize>) -> Option<Self> {
        let whole = s.get(range.clone())?;
        let text = whole.trim();
        let start = range.start + (whole.len() - whole.trim_start().len());
        let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        let unit = match &text[digits.len()..] {
            "" | "cm" => 1.,
            "mm" => 0.1,
            "in" => 2.54,
            "pt" => 2.54 / 72.27,
            "bp" => 2.54 / 72.,
            _ => return None,
        };
        let digits = digits.trim_end();
        let value = digits.parse::<f32>().ok()? * unit;
        (value.abs() <= 1000.).then_some(Self {
            value,
            number: start..start + digits.len(),
            unit,
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct Point {
    x: Dimension,
    y: Dimension,
}
impl Point {
    pub fn read(s: &str, range: Range<usize>) -> Option<Self> {
        let comma = s[range.clone()].find(',')? + range.start;
        Some(Self {
            x: Dimension::read(s, range.start..comma)?,
            y: Dimension::read(s, comma + 1..range.end)?,
        })
    }
    pub fn cm(&self) -> Vec2 {
        vec2(self.x.value, self.y.value)
    }
    pub fn changes(&self, next: Vec2, edits: &mut Vec<(Range<usize>, String)>) {
        for (dim, cm) in [(&self.x, next.x), (&self.y, next.y)] {
            if (dim.value - cm).abs() > 0.00001 {
                edits.push((dim.number.clone(), edit::decimal(cm / dim.unit)));
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct Reference {
    pub name: String,
    pub span: Range<usize>,
}
impl Reference {
    fn read(s: &str, range: Range<usize>) -> Option<Self> {
        let text = s[range.clone()].trim();
        let name = text.split('.').next()?;
        if !identifier(name)
            || !text
                .chars()
                .all(|c| c.is_alphanumeric() || "-_. ".contains(c))
        {
            return None;
        }
        Some(Self {
            name: name.into(),
            span: range,
        })
    }
}

#[derive(Debug)]
pub(super) struct Item {
    pub kind: Command,
    pub range: Range<usize>,
    pub label: Option<Range<usize>>,
    pub options: Options,
    pub route: Option<Range<usize>>,
    pub label_at: Option<usize>,
    pub radius: Option<Range<usize>>,
    pub refs: Vec<Reference>,
    pub points: Vec<Point>,
    pub mapping: Option<Mapping>,
    pub pick: Option<Pick>,
}
impl Item {
    fn position(&self) -> Option<Pos2> {
        let mapping = self.mapping?;
        let [point] = self.points.as_slice() else {
            return None;
        };
        let cm = mapping.offset + point.cm() * mapping.scale;
        Some((cm * BOARD_UNITS).to_pos2())
    }
    pub fn name(&self) -> Option<&str> {
        matches!(self.kind, Command::Node | Command::Coordinate)
            .then(|| self.refs.first())
            .flatten()
            .map(|r| r.name.as_str())
    }
    pub fn text<'s>(&self, s: &'s str) -> &'s str {
        self.label.as_ref().map_or("", |r| &s[r.clone()])
    }
    pub fn title(&self, s: &str) -> String {
        if !self.text(s).is_empty() {
            return short(self.text(s), 29);
        }
        if let Some(id) = self.name() {
            return id.to_owned();
        }
        if self.kind == Command::Connect {
            return format!("{} → {}", self.refs[0].name, self.refs[1].name);
        }
        self.kind.name().into()
    }

    fn read(
        s: &str,
        command: Range<usize>,
        tokens: &mut Tokens<'_>,
        parent: Option<Mapping>,
    ) -> Option<Self> {
        let mut parts = Vec::new();
        let end = loop {
            let token = tokens.next()?;
            if s[token.span.clone()] == *";" {
                break token.span.end;
            }
            if token.kind == b'\\'
                && matches!(&s[token.span.clone()], "\\end" | "\\node" | "\\draw")
            {
                return None;
            }
            if parts.len() >= 1024 {
                return None;
            }
            parts.push(token);
        };
        let span = command.start..end;
        let cmd = &s[command.start + 1..command.end];
        let mut kind = Command::read(cmd, s, &parts);
        let options = Options::read(
            s,
            command.end,
            parts.first().filter(|a| a.kind == b'[').map(Token::inner),
        );
        let mapping = parent.and_then(|m| m.apply(s, &options));
        let mut item = Self {
            kind,
            range: span,
            label: None,
            options,
            route: None,
            label_at: None,
            radius: None,
            refs: vec![],
            points: vec![],
            mapping,
            pick: None,
        };
        for (i, part) in parts.iter().enumerate() {
            let prev = i
                .checked_sub(1)
                .and_then(|j| parts.get(j))
                .map_or("", |t| &s[t.span.clone()]);
            item.part(s, prev, part);
        }
        if !matches!(kind, Command::Node | Command::Coordinate)
            && item.refs.len() == 2
            && item.points.is_empty()
        {
            kind = Command::Connect;
            item.kind = kind;
        }
        Some(item)
    }

    fn part(&mut self, s: &str, prev: &str, part: &Token) {
        match part.kind {
            b'(' => {
                if let Some(point) = Point::read(s, part.inner()) {
                    self.points.push(point);
                } else if prev == "circle" && Dimension::read(s, part.inner()).is_some() {
                    self.radius = Some(part.inner());
                } else if let Some(r) = Reference::read(s, part.inner()) {
                    self.refs.push(r);
                } else {
                    self.mapping = None;
                }
                if prev.ends_with('+') {
                    self.mapping = None;
                }
            }
            b'{' if self.label.is_none() => self.label = Some(part.inner()),
            b'[' if matches!(prev, "to" | "edge") => self.options.add_route(s, part.inner()),
            _ => match &s[part.span.clone()] {
                "--" | "to" | "edge" | "-|" | "|-" => {
                    self.route = Some(part.span.clone());
                    self.label_at = Some(part.span.end);
                }
                _ => {}
            },
        }
        if part.kind == b'[' && matches!(prev, "to" | "edge") {
            self.label_at = Some(part.span.end);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Mapping {
    pub scale: Vec2,
    pub offset: Vec2,
}
impl Default for Mapping {
    fn default() -> Self {
        Self {
            scale: Vec2::splat(1.),
            offset: Vec2::ZERO,
        }
    }
}
impl Mapping {
    fn translation(key: &str, value: &str) -> Option<Vec2> {
        let value = value.trim_matches(['{', '}']);
        if key == "shift" {
            let xy = value.strip_prefix('(')?.strip_suffix(')')?;
            return Some(Point::read(xy, 0..xy.len())?.cm());
        }
        let v = Dimension::read(value, 0..value.len())?.value;
        Some(if key == "xshift" {
            vec2(v, 0.)
        } else {
            vec2(0., v)
        })
    }

    fn apply(mut self, s: &str, options: &Options) -> Option<Self> {
        for (key, value) in options.entries(s) {
            match key {
                "scale" => self.scale *= value.parse::<f32>().ok()?,
                "xscale" => self.scale.x *= value.parse::<f32>().ok()?,
                "yscale" => self.scale.y *= value.parse::<f32>().ok()?,
                "shift" | "xshift" | "yshift" => {
                    self.offset += self.scale * Self::translation(key, value)?
                }
                "x" | "y" | "rotate" | "rotate around" | "transform canvas" | "cm" | "xslant"
                | "yslant" | "shift only" => return None,
                _ => {}
            }
        }
        (self.scale.is_finite()
            && self.offset.is_finite()
            && self.scale.abs().min_elem() >= 0.001
            && self.scale.abs().max_elem() <= 1000.)
            .then_some(self)
    }
}

pub(in crate::text_editor::builder::graph) fn parse(s: &str) -> Result<Graph, String> {
    let mut picture = Picture::default();
    let mut tokens = Tokens::new(s);
    let mut scopes = vec![];
    while let Some(t) = tokens.next() {
        if t.kind != b'\\' {
            continue;
        }
        let command = &s[t.span.start + 1..t.span.end];
        match command {
            "begin" | "end" => {
                picture.environment(s, &mut tokens, t, command == "begin", &mut scopes)?
            }
            "definecolor" => {
                if let (Some(key), Some(model), Some(rgb)) =
                    (tokens.group(b'{'), tokens.group(b'{'), tokens.group(b'{'))
                    && let Some(c) = color::define(&s[model], &s[rgb])
                {
                    picture.colors.insert(s[key].into(), c);
                }
            }
            "node" | "path" | "draw" | "filldraw" | "fill" | "coordinate" if !scopes.is_empty() => {
                let parent = *scopes.last().unwrap();
                if let Some(item) = Item::read(s, t.span, &mut tokens, parent) {
                    picture.items.push(item);
                }
                if picture.items.len() > 512 {
                    return Err("Use Source for more than 512 TikZ objects.".into());
                }
            }
            _ => {}
        }
    }
    let mut graph = Graph::blank(Format::Tikz, false, picture.end.unwrap_or(s.len()));
    picture.new_id = graph.next_id(s);
    picture.index(s, &mut graph)?;
    graph.decorate(s)?;
    graph.picture = Some(Box::new(picture));
    Ok(graph)
}

impl Picture {
    fn environment(
        &mut self,
        s: &str,
        tokens: &mut Tokens<'_>,
        token: Token,
        begin: bool,
        scopes: &mut Vec<Option<Mapping>>,
    ) -> Result<(), String> {
        let Some(env) = tokens.group(b'{') else {
            return Ok(());
        };
        let name = &s[env];
        if begin {
            let parent = if name == "tikzpicture" {
                if self.end.is_some() || !scopes.is_empty() {
                    return Err("Open a single TikZ picture to place objects.".into());
                }
                Some(Mapping::default())
            } else if scopes.is_empty() {
                return Ok(());
            } else if name == "scope" {
                *scopes.last().unwrap()
            } else {
                None
            };
            let options = Options::read(s, 0, tokens.group(b'['));
            let mapping = parent.and_then(|m| m.apply(s, &options));
            if name == "tikzpicture" {
                self.mapping = mapping;
            }
            scopes.push(mapping);
        } else if name == "tikzpicture" {
            self.end = Some(token.span.start);
            scopes.clear();
        } else {
            scopes.pop();
        }
        Ok(())
    }

    fn index(&mut self, s: &str, g: &mut Graph) -> Result<(), String> {
        for item in &mut self.items {
            let Some(id) = item.name() else {
                continue;
            };
            if g.nodes.iter().any(|n| n.id == id) {
                return Err(format!(
                    "The name {id} occurs more than once. Use Source to disambiguate it."
                ));
            }
            let text = item.text(s);
            let name = if text.is_empty() { id } else { text };
            let n = Node {
                id: id.to_owned(),
                name: name.to_owned(),
                span: item.label.clone(),
                fixed_label: !plain(name) || item.label.is_none(),
                position: item.position(),
                line: Some(item.range.clone()),
                ..Default::default()
            };
            item.pick = Some(Pick::from(g.nodes.len()));
            g.nodes.push(n);
            g.enforce_limits()?;
        }
        for item in &mut self.items {
            if let Some(mut link) = item.link(s, g) {
                item.pick = Some(Pick::Link(g.links.len()));
                if let Some(line) = drawing::entry_line(s, item.range.clone())
                    && s[item.range.end..line.end].trim().is_empty()
                {
                    link.line = Some(line);
                }
                g.links.push(link);
                g.enforce_limits()?;
            }
        }
        Ok(())
    }
}

impl Item {
    fn link(&self, s: &str, g: &Graph) -> Option<Link> {
        if self.kind != Command::Connect {
            return None;
        }
        let index = |r: &Reference| g.nodes.iter().position(|n| n.id == r.name);
        let arrow = self.options.arrow(s);
        let (from, to) = arrow.endpoints(index(&self.refs[0])?, index(&self.refs[1])?);
        Some(Link {
            arrow,
            from,
            to,
            label: self.text(s).into(),
            span: self.label.clone(),
            range: self.range.clone(),
            ..Default::default()
        })
    }
}
