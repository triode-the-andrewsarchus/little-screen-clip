//! A bounded index for native selection and byte-preserving edits. Only
//! the Lini compiler determines whether a proposed document is valid.
use super::{Span, links, tokens::Tokens};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub struct Style {
    /// The braces, or the insertion point after the last class.
    pub span: Span,
    entries: Vec<(Span, Span)>,
}

impl Style {
    fn read(tokens: &Tokens, span: Span) -> Self {
        let mut entries = vec![];
        for part in tokens.split(span.start + 1..span.end - 1, true) {
            if let Some(colon) = tokens.text[part.clone()].find(':') {
                let at = part.start + colon;
                let key = part.start..part.start + tokens.text[part.start..at].trim_end().len();
                if let Some(value) = tokens.trim(at + 1..part.end) {
                    entries.push((key, value));
                }
            }
        }
        Self { span, entries }
    }

    pub fn value(&self, source: &str, name: &str) -> Option<Span> {
        self.declaration(source, name).map(|(_, value)| value)
    }

    pub fn declaration(&self, source: &str, name: &str) -> Option<(Span, Span)> {
        self.entries
            .iter()
            .rev()
            .find(|(key, _)| &source[key.clone()] == name)
            .cloned()
    }
}

#[derive(Clone, Debug)]
pub struct Endpoint {
    pub span: Span,
    pub path: String,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Node {
        path: String,
        shape: Span,
    },
    Link {
        pairs: Vec<[Endpoint; 2]>,
        shared: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Item {
    /// Identity bars, first implicit reference, or the particular operator.
    pub mark: Span,
    pub kind: Kind,
    pub statement: Span,
    pub label: Span,
    pub style: Style,
    pub body: Option<Span>,
    pub parent: Option<usize>,
}

impl Item {
    pub fn address(&self) -> Option<&str> {
        match &self.kind {
            Kind::Node { path, .. } if !path.contains('@') => Some(path),
            _ => None,
        }
    }
    pub fn implicit(&self) -> bool {
        self.statement.is_empty()
    }
    pub fn label_text(&self, source: &str) -> String {
        let raw = &source[self.label.clone()];
        if raw.is_empty() {
            return self
                .address()
                .and_then(|p| p.rsplit('.').next())
                .unwrap_or_default()
                .into();
        }
        serde_json::from_str(raw).unwrap_or_else(|_| raw.trim_matches('"').into())
    }
}

#[derive(Default)]
pub struct Scene {
    pub items: Vec<Item>,
    pub sheet: Style,
    pub omitted: usize,
}

#[derive(Default)]
struct Scope<'a> {
    parent: Option<usize>,
    prefix: &'a str,
}

struct Reader {
    tokens: Tokens,
    scene: Scene,
    links: usize,
    names: BTreeSet<String>,
}

impl Scene {
    pub fn read(s: &str) -> Result<Self, String> {
        if s.len() > 256 * 1024 {
            return Err("Lini editing supports up to 256 KiB.".into());
        }
        let mut reader = Reader {
            tokens: Tokens::read(s).ok_or("Check brackets and string delimiters in Source.")?,
            scene: Self::default(),
            links: 0,
            names: BTreeSet::new(),
        };
        let start = s.len() - s.trim_start_matches('\u{feff}').len();
        reader.scene.sheet.span = start..start;
        reader.scope(start..s.len(), Scope::default())?;
        reader.implicit_nodes()?;
        reader.scene.items.sort_by_key(|p| p.mark.start);
        Ok(reader.scene)
    }
}

impl Reader {
    fn scope(&mut self, span: Span, scope: Scope<'_>) -> Result<(), String> {
        for line in self.tokens.split(span, false) {
            if self.scene.items.len() > 320 || self.links > 256 || self.names.len() > 64 {
                return Err("Design view fits 64 nodes and 256 connections.".into());
            }
            if self.tokens.text[line.clone()].starts_with('{') && scope.parent.is_none() {
                self.scene.sheet =
                    Style::read(&self.tokens, line.start..self.tokens.ends[&line.start]);
                continue;
            }
            if !self.instance(line, &scope)? {
                self.scene.omitted += 1;
            }
        }
        Ok(())
    }

    fn instance(&mut self, line: Span, scope: &Scope<'_>) -> Result<bool, String> {
        let text = &self.tokens.text;
        let raw = &text[line.clone()];
        let end = raw.find(['{', '[', '"']).unwrap_or(raw.len());
        let head = &raw[..end];
        let end = head
            .match_indices('.')
            .find(|(i, _)| head[..*i].ends_with(char::is_whitespace))
            .map_or(head.len(), |(i, _)| i);
        let head = head[..end].trim_end();
        if head.is_empty() {
            return Ok(false);
        }
        let mark = line.start..line.start + head.len();
        let tail = self.tokens.tail(mark.end..line.end);
        let parent = scope.parent;
        let item = |kind, mark| Item {
            kind,
            mark,
            statement: line.clone(),
            parent,
            label: tail.0.clone(),
            style: tail.1.clone(),
            body: tail.2.clone(),
        };
        if let Some(content) = head.strip_prefix('|').and_then(|x| x.strip_suffix('|'))
            && !content.contains('|')
        {
            let (name, id) = content.split_once('#').unwrap_or((content, ""));
            let shape = line.start + 1..line.start + 1 + name.len();
            let local = if id.is_empty() {
                format!("@{}", line.start)
            } else {
                id.to_owned()
            };
            let path = format!("{}{local}", scope.prefix);
            if path.len() > 1024 || !self.names.insert(path.clone()) {
                return Err("Use distinct short IDs per Lini group.".into());
            }
            let kind = Kind::Node {
                path: path.clone(),
                shape,
            };
            self.scene.items.push(item(kind, mark));
            if let Some(body) = tail.2 {
                self.scope(
                    body,
                    Scope {
                        parent: Some(line.start),
                        prefix: &format!("{path}."),
                    },
                )?;
            }
            return Ok(true);
        }
        let Some(links) = links::parse(head, mark.start, scope.prefix) else {
            return Ok(false);
        };
        for (op, pairs, shared) in links {
            self.links += pairs.len();
            if self.links > 256 {
                return Err("Design view fits 256 connections.".into());
            }
            self.scene
                .items
                .push(item(Kind::Link { pairs, shared }, op));
        }
        Ok(true)
    }

    fn implicit_nodes(&mut self) -> Result<(), String> {
        let mut inferred = vec![];
        for item in &self.scene.items {
            let Kind::Link { pairs, .. } = &item.kind else {
                continue;
            };
            for end in pairs.iter().flatten() {
                if self.names.insert(end.path.clone()) {
                    let at = end.span.start;
                    inferred.push(Item {
                        statement: at..at,
                        mark: end.span.clone(),
                        kind: Kind::Node {
                            path: end.path.clone(),
                            shape: at..at,
                        },
                        label: at..at,
                        style: Style::default(),
                        body: None,
                        parent: item.parent,
                    });
                }
            }
        }
        if self.names.len() > 64 {
            return Err("Design view fits 64 nodes.".into());
        }
        self.scene.items.extend(inferred);
        Ok(())
    }
}

impl Tokens {
    fn tail(&self, span: Span) -> (Span, Style, Option<Span>) {
        let tail = &self.text[span.clone()];
        let style = tail.find(['{', '[']).map_or(span.end, |i| span.start + i);
        let lead = &self.text[span.start..style];
        let label = lead
            .find('"')
            .zip(lead.rfind('"'))
            .map_or(span.start..span.start, |(a, b)| {
                span.start + a..span.start + b + 1
            });
        let mut at = style;
        let sheet = if self.text[at..].starts_with('{') {
            at = self.ends[&style];
            Style::read(self, style..at)
        } else {
            let insert = span.start + lead.trim_end().len();
            Style {
                span: insert..insert,
                ..Default::default()
            }
        };
        let body = self.text[at..span.end]
            .find('[')
            .map(|i| at + i + 1..self.ends[&(at + i)] - 1);
        (label, sheet, body)
    }
}
