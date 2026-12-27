//! Recover only structural punctuation from the compiler's lossless highlighter.
//! Mask string contents and comments in place so all offsets remain byte exact.
use super::Span;
use std::collections::BTreeMap;

pub(super) struct Tokens {
    pub text: String,
    pub ends: BTreeMap<usize, usize>,
}

fn chunk<'a>(html: &'a str, open: &str) -> Option<(&'a str, &'a str, &'a str)> {
    if let Some(inner) = html.strip_prefix(open) {
        let (kind, inner) = inner.split_once("\">")?;
        let (token, rest) = inner.split_once("</span>")?;
        return Some((kind, token, rest));
    }
    let (plain, rest) = html.split_at(html.find('<').unwrap_or(html.len()));
    (!plain.is_empty()).then_some(("", plain, rest))
}

fn masked(s: &str) -> Option<String> {
    let html = lini::highlight_html(s);
    let mut rest = html.as_str();
    let mut bytes = s.as_bytes().to_owned();
    let mut at = 0;
    while !rest.is_empty() {
        let (kind, part, next) = chunk(rest, "<span class=\"lini-tok-")?;
        let raw = quick_xml::escape::unescape(part).ok()?;
        let end = at + raw.len();
        if s.get(at..end)? != raw {
            return None;
        }
        match kind {
            "string" if raw.len() >= 2 && raw.ends_with('"') => bytes[at + 1..end - 1].fill(b'x'),
            "comment" => bytes[at..end].fill(b' '),
            _ => {}
        }
        at = end;
        rest = next;
    }
    (at == s.len()).then_some(())?;
    String::from_utf8(bytes).ok()
}

impl Tokens {
    pub fn read(s: &str) -> Option<Self> {
        let text = masked(s)?;
        let mut ends = BTreeMap::new();
        let mut stack = Vec::new();
        for (at, c) in text.match_indices(['{', '[', '}', ']']) {
            if matches!(c, "{" | "[") {
                if stack.len() >= 48 {
                    return None;
                }
                stack.push((at, c));
            } else {
                let (open, left) = stack.pop()?;
                if !matches!((left, c), ("[", "]") | ("{", "}")) {
                    return None;
                }
                ends.insert(open, at + 1);
            }
        }
        stack.is_empty().then_some(Self { text, ends })
    }

    /// Newlines end instances, but not style declarations. Nested scopes
    /// have already been paired, so walking a parent skips each child body.
    pub fn split(&self, span: Span, style: bool) -> Vec<Span> {
        let mut pieces = vec![];
        let mut start = span.start;
        let mut at = start;
        while at < span.end {
            let Some(pos) = self.text[at..span.end].find(['{', '[', ';', '\n']) else {
                break;
            };
            at += pos;
            if let Some(&end) = self.ends.get(&at) {
                at = end;
                if !style {
                    continue;
                }
            } else {
                if style && self.text.as_bytes()[at] == b'\n' {
                    at += 1;
                    continue;
                }
                if let Some(piece) = self.trim(start..at) {
                    pieces.push(piece);
                }
                at += 1;
            }
            start = at;
        }
        pieces.extend(self.trim(start..span.end));
        pieces
    }

    pub fn trim(&self, span: Span) -> Option<Span> {
        let end = span.start + self.text[span.clone()].trim_end().len();
        let start = span.end - self.text[span].trim_start().len();
        (start < end).then_some(start..end)
    }
}
