//! Declaration spans in one immutable HDL document. Only an exact name,
//! role and direction match in the renderer can supply a pointer target.
use super::*;
use regex::Regex;
use std::{collections::BTreeSet, sync::Arc};
mod declarations;
mod width;
pub(super) use width::Width;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    #[default]
    Input,
    Output,
    Io,
}
impl Direction {
    pub const ALL: [Self; 3] = [Self::Input, Self::Output, Self::Io];

    pub fn label(self) -> &'static str {
        match self {
            Self::Input => "Input",
            Self::Output => "Output",
            Self::Io => "Bidirectional",
        }
    }
    pub fn code(self, vhdl: bool) -> &'static str {
        match (self, vhdl) {
            (Self::Input, false) => "input",
            (Self::Input, true) => "in",
            (Self::Output, false) => "output",
            (Self::Output, true) => "out",
            (Self::Io, _) => "inout",
        }
    }
    pub fn right(self) -> bool {
        self != Self::Input
    }
}

pub(super) struct Page {
    pub vhdl: bool,
    pub name: String,
    pub title: Span,
    pub body: Span,
    pub ports: Vec<Port>,
    pub groups: Vec<Declaration>,
    pub sections: Vec<Section>,
    pub params: Vec<Parameter>,
    pub prefix: String,
    used: Arc<BTreeSet<String>>,
}

pub(super) struct Parameter {
    pub name: String,
    pub value: Option<Span>,
    pub line: Span,
    pub id: String,
}

pub(super) struct Port {
    pub name: String,
    pub span: Span,
    pub group: usize,
    pub id: String,
    pub referenced: bool,
}

pub(super) struct Declaration {
    pub span: Span,
    pub mode: Span,
    pub dir: Direction,
    pub ty: Span,
    pub names: Vec<Span>,
    pub section: usize,
    pub separator: Option<usize>,
    pub comments: bool,
}

#[derive(Default)]
pub(super) struct Section {
    pub heading: Option<Span>,
    pub class: Span,
    pub title: Span,
    pub first: usize,
}

fn key(s: &str, vhdl: bool) -> String {
    if vhdl {
        s.to_ascii_lowercase()
    } else {
        s.to_owned()
    }
}

fn marker(prefix: &str, role: &str, dir: Direction, name: &str) -> String {
    use std::fmt::Write;
    let side = match dir {
        Direction::Input => "l",
        Direction::Output => "r",
        Direction::Io => "io",
    };
    let mut id = format!("{prefix}{role}-{side}-");
    for byte in name.as_bytes() {
        let _ = write!(id, "{byte:02x}");
    }
    id
}

/// Quoted and commented delimiters are inert. Preserve their byte count
/// so ranges into this mask also slice the original UTF-8 source.
struct Document<'a> {
    source: &'a str,
    clean: String,
    sections: Vec<Span>,
    vhdl: bool,
}

impl<'a> Document<'a> {
    fn read(s: &'a str) -> Result<Self, String> {
        if s.len() > 256 * 1024 {
            return Err("HDL editing supports up to 256 KiB.".into());
        }
        let comments =
            Regex::new(r#"(?s:/\*.*?\*/)|(?://|--)[^\n]*|"(?:\\.|""|[^"\\])*"|'[^'\n]'"#).unwrap();
        let mut bytes = s.as_bytes().to_vec();
        let mut sections = vec![];
        for m in comments.find_iter(s) {
            if m.as_str().starts_with("//#") || m.as_str().starts_with("--#") {
                sections.push(m.range());
            }
            let mask = if m.as_str().starts_with(['"', '\'']) {
                b'x'
            } else {
                b' '
            };
            bytes[m.range()].fill(mask);
        }
        let clean = String::from_utf8(bytes).map_err(|_| "Invalid HDL text")?;
        let vhdl = !Regex::new(r"\bmodule\s+\w+").unwrap().is_match(&clean);
        Ok(Self {
            source: s,
            clean,
            sections,
            vhdl,
        })
    }

    fn interfaces(self) -> Result<Vec<Page>, String> {
        let (start, stop) = if self.vhdl {
            (
                r"(?i)\b(?:entity|component)\s+(\w+)(?:\s+is\b)?",
                r"(?i)\bend(?:\s+(?:entity|component))?(?:\s+\w+)?\s*;",
            )
        } else {
            (r"\bmodule\s+(\w+)", r"\bendmodule\b")
        };
        let head = Regex::new(start).unwrap();
        let end = Regex::new(stop).unwrap();
        let mut at = 0;
        let mut pages = vec![];
        while let Some(c) = head.captures_at(&self.clean, at) {
            if pages.len() == 16 {
                return Err("At most 16 interfaces can be edited together.".into());
            }
            let header = c.get(0).unwrap();
            let name = c.get(1).unwrap();
            let stop = end
                .find_at(&self.clean, header.end())
                .ok_or("Missing interface end.")?;
            let mut page = self.page(header.end()..stop.start(), name.range(), pages.len())?;
            self.declarations(&mut page)?;
            pages.push(page);
            at = stop.end();
        }
        if pages.is_empty() {
            return Err("Open a Verilog module or VHDL entity or component.".into());
        }
        self.check_uses(&mut pages);
        Ok(pages)
    }

    /// Repeated declarations on separate pages are independent. Retain a
    /// conservative lock when a name also occurs outside the pin lists.
    fn check_uses(self, pages: &mut [Page]) {
        let mut text = self.clean.into_bytes();
        for port in pages.iter().flat_map(|p| &p.ports) {
            text[port.span.clone()].fill(b' ');
        }
        let text = String::from_utf8(text).expect("identifier masks are ASCII");
        let names: Arc<BTreeSet<_>> = Arc::new(
            Regex::new("[a-zA-Z_][a-zA-Z_0-9]*")
                .unwrap()
                .find_iter(&text)
                .map(|w| key(w.as_str(), self.vhdl))
                .collect(),
        );
        for page in pages {
            for port in &mut page.ports {
                port.referenced = names.contains(&key(&port.name, self.vhdl));
            }
            page.used = Arc::clone(&names);
        }
    }

    fn page(&self, span: Span, title: Span, number: usize) -> Result<Page, String> {
        let mut cursor = span.start;
        let tail = &self.clean[span.clone()];
        let params = if self.vhdl {
            Regex::new(r"(?i)\bgeneric\s*\(")
                .unwrap()
                .find(tail)
                .map(|m| span.start + m.end() - 1)
        } else if tail.trim_start().starts_with('#') {
            tail.find('(').map(|i| span.start + i)
        } else {
            None
        };
        let mut page = Page {
            vhdl: self.vhdl,
            name: self.source[title.clone()].into(),
            title,
            body: 0..0,
            ports: vec![],
            params: vec![],
            groups: vec![],
            sections: vec![],
            used: Arc::default(),
            prefix: format!("graph-{number}-clip-hdl-"),
        };
        if let Some(open) = params {
            let range = self.between(open, span.end)?;
            cursor = range.end + 1;
            self.parameters(range, &mut page);
        }
        let content = &self.clean[cursor..span.end];
        let open = if self.vhdl {
            Regex::new(r"(?i)\bport\s*\(")
                .unwrap()
                .find(content)
                .map(|m| cursor + m.end() - 1)
        } else {
            let at = span.end - content.trim_start().len();
            self.clean[at..].starts_with('(').then_some(at)
        }
        .ok_or("Use an interface with an inline port list.")?;
        page.body = self.between(open, span.end)?;
        Ok(page)
    }

    fn between(&self, open: usize, end: usize) -> Result<Span, String> {
        let mut depth = 0;
        for (i, c) in self.clean[open..end].match_indices(['(', ')']) {
            depth += if c == "(" { 1 } else { -1 };
            if depth == 0 {
                return Ok(open + 1..open + i);
            }
        }
        Err("Check the closing parenthesis of this interface.".into())
    }
    fn parameters(&self, span: Span, page: &mut Page) {
        let assign = if self.vhdl { ":=" } else { "=" };
        let separator = if self.vhdl { ';' } else { ',' };
        let ident = Regex::new("[A-Za-z_][A-Za-z0-9_]*").unwrap();
        for (line, _) in self.items(span, separator) {
            let raw = &self.clean[line.clone()];
            let part = raw.split_once(assign);
            let before = part.map_or(raw, |(key, _)| key);
            let mut names = ident.find_iter(before);
            let name = if self.vhdl {
                names.next()
            } else {
                names.last()
            };
            let Some(name) = name else {
                continue;
            };
            let value =
                part.map(|(_, value)| trimmed(&self.clean, line.end - value.len()..line.end));
            let id = marker(&page.prefix, "generic", Direction::Input, name.as_str());
            page.params.push(Parameter {
                name: name.as_str().into(),
                line,
                value,
                id,
            });
        }
    }
    fn items(&self, span: Span, separator: char) -> Vec<(Span, Option<usize>)> {
        let mut items = vec![];
        let mut depth = 0;
        let mut start = span.start;
        for (off, c) in self.clean[span.clone()].char_indices() {
            let at = span.start + off;
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                c if c == separator && depth == 0 => {
                    items.push((trimmed(&self.clean, start..at), Some(at)));
                    start = at + 1;
                }
                _ => {}
            }
        }
        let last = trimmed(&self.clean, start..span.end);
        if !last.is_empty() {
            items.push((last, None));
        }
        items
    }
}

pub(super) fn parse(s: &str) -> Result<Vec<Page>, String> {
    Document::read(s)?.interfaces()
}
