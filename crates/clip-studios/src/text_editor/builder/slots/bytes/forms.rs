//! Index balanced literal forms, retaining byte offsets. Allow definitions
//! to contain expressions without evaluating Clojure in the editor.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#";[^\r\n]*|"(?:[^"\\]|\\.)*"|#?[\[\(\{]|[\]\)\}]|[^\s,\[\](){}";]+|""#).unwrap()
});

fn closes(token: &str) -> Option<&'static str> {
    match token {
        "[" => Some("]"),
        "(" | "#(" => Some(")"),
        "{" | "#{" => Some("}"),
        _ => None,
    }
}

fn split(s: &str, span: Span) -> Change<Vec<Span>> {
    let mut stack = vec![];
    let mut parts = vec![];
    let mut begin = 0;
    for m in TOKENS.find_iter(&s[span.clone()]) {
        let t = m.as_str();
        if t.starts_with(';') {
            continue;
        }
        if stack.is_empty() {
            begin = span.start + m.start();
        }
        if let Some(end) = closes(t) {
            if stack.len() >= 32 {
                return Err("Use Source for deeply nested Bytefield forms.");
            }
            stack.push(end)
        } else if matches!(t, "]" | ")" | "}") && stack.pop() != Some(t) {
            return Err("Unmatched Bytefield delimiter.");
        } else if t == "\"" {
            return Err("Unterminated Bytefield string.");
        }
        if stack.is_empty() {
            if parts.len() >= 4096 {
                return Err("Too many Bytefield elements.");
            }
            parts.push(begin..span.start + m.end());
        }
    }
    if !stack.is_empty() {
        return Err("Incomplete Bytefield form.");
    }
    Ok(parts)
}

pub(super) fn all(s: &str) -> Change<Vec<Span>> {
    split(s, 0..s.len())
}

pub(super) fn contents(s: &str, r: &Span) -> Change<Vec<Span>> {
    if !s[r.clone()].starts_with(['(', '[', '{']) {
        return Err("Use Source for computed Bytefield data.");
    }
    split(s, r.start + 1..r.end - 1)
}

#[derive(Default, Clone)]
pub(in super::super) struct Attrs {
    pub span: Option<Span>,
    pub fill: Option<Span>,
    pub label_min: Option<Span>,
    pub inherited: String,
    pub spec: Option<Span>,
    pub vertical: bool,
    pub borders: Option<String>,
}

pub(super) type Styles = std::collections::BTreeMap<String, Attrs>;

impl Attrs {
    fn property(&mut self, key: &str, value: Span) {
        match key {
            ":span" => self.span = Some(value),
            ":fill" => self.fill = Some(value),
            ":min-label-columns" => self.label_min = Some(value),
            _ => {}
        }
    }
    fn style(&mut self, s: &str, token: Span, styles: &Styles) -> Change<()> {
        let name = &s[token.clone()];
        self.vertical |= name == ":vertical";
        if matches!(name, ":box-above" | ":box-below" | ":box-middle") {
            self.borders = Some(name.to_string());
        }
        if name.starts_with('{') {
            let pairs = contents(s, &token)?;
            let (entries, rest) = pairs.as_chunks::<2>();
            if !rest.is_empty() {
                return Err("Check the style key and value pairs.");
            }
            for p in entries {
                self.property(&s[p[0].clone()], p[1].clone());
            }
        } else if let Some(style) = styles.get(name) {
            if style.span.is_some() {
                return Err("Use Source for a span inherited from a style.");
            }
            if let Some(fill) = &style.fill {
                self.inherited = blocks::value(s, fill.clone()).into();
                self.fill = None;
            }
        } else if !name.starts_with(':') {
            return Err("Use Source for computed Bytefield styles.");
        }
        Ok(())
    }
    pub fn read(s: &str, spec: Option<&Span>, styles: &Styles) -> Change<Self> {
        let Some(token) = spec else {
            return Ok(Self::default());
        };
        let mut attrs = Self {
            spec: Some(token.clone()),
            ..Self::default()
        };
        if s[token.clone()].starts_with('[') {
            for part in contents(s, token)? {
                attrs.style(s, part, styles)?;
            }
        } else {
            attrs.style(s, token.clone(), styles)?
        }
        Ok(attrs)
    }
    pub fn size(&self, s: &str) -> Change<usize> {
        self.span.as_ref().map_or(Ok(1), |r| count(&s[r.clone()]))
    }
}
