//! Native, passive previews of the BlockDiag family. Each dialect must
//! account for the entire source. An unknown feature, ambiguous layout or
//! exceeded limit returns control to the isolated reference renderer.
mod flow;
mod network;
mod packet;
mod paper;
mod rack;
mod sequence;

#[cfg(test)]
mod tests;

use crate::diagram::{Format, ImagePolicy, Rendered, rasterize_svg_with_family};
use little_clip_core::diagram::blocks::{Document, Entry, value};
use paper::{Box2, Paper};

enum Statement<'a> {
    Item(&'a Entry),
    Block(usize),
}

/// Layout depends on declaration order, including nested messages between
/// plain statements. The editor keeps the two kinds in separate arrays.
fn statements(doc: &Document, owner: usize) -> Vec<Statement<'_>> {
    let entries = doc
        .entries
        .iter()
        .filter(|e| e.owner == owner)
        .map(|e| (e.span.start, Statement::Item(e)));
    let blocks = doc
        .sections
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(_, g)| g.parent == owner)
        .map(|(i, g)| (g.heading.span.start, Statement::Block(i)));
    let mut ordered = entries.chain(blocks).collect::<Vec<_>>();
    ordered.sort_unstable_by_key(|s| s.0);
    ordered.into_iter().map(|s| s.1).collect()
}

pub(in crate::diagram) fn render(format: Format, source: &str) -> Option<Rendered> {
    let svg = drawing(format, source)?;
    rasterize_svg_with_family(svg, true, ImagePolicy::Block, "Arimo").ok()
}

fn drawing(format: Format, source: &str) -> Option<String> {
    let draw = match format {
        Format::Blockdiag | Format::Actdiag => flow::draw,
        Format::Nwdiag => network::draw,
        Format::Packetdiag => packet::draw,
        Format::Rackdiag => rack::draw,
        Format::Seqdiag => sequence::draw,
        _ => return None,
    };
    if source.len() > 32 * 1024 {
        return None;
    }
    let flavor = format.source_extension()?;
    let source = source.trim_start_matches('\u{feff}').trim_start();
    let headed = normalize_heading(source, flavor);
    let source = headed.as_deref().unwrap_or(source);
    let doc = Document::read(source).ok()?;
    let root = &doc.sections.first()?.heading;
    let named = matches!(format, Format::Blockdiag | Format::Actdiag)
        && root.terms.len() == 2
        && name(source, root, 1).is_some();
    if (!named && root.terms.len() != 1)
        || root.term(source, 0)? != flavor
        || root.append.is_some()
        || doc.entries.len() > 256
        || doc.sections.len() > 33
    {
        return None;
    }
    draw(source, &doc)
}

// Supply missing and generic headings on a preview copy so the scanner
// knows when to keep an unquoted equipment or field name as a phrase.
fn normalize_heading(source: &str, flavor: &str) -> Option<String> {
    if source.starts_with('{') {
        return Some(format!("{flavor} {source}"));
    }
    let body = source.strip_prefix("diagram")?;
    (body.starts_with('{') || body.starts_with(char::is_whitespace))
        .then(|| format!("{flavor}{body}"))
}

fn number(s: &str, low: i32, high: i32) -> Option<i32> {
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok().filter(|v| (low..=high).contains(v))
}

/// The scanner retains authored escapes. Leave unescaping, multiline text
/// and labels needing a different shaping or fallback font to the original.
fn literal(s: &str) -> Option<&str> {
    (s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic() || b == b' ') && !s.contains('\\'))
        .then_some(s)
}

fn name<'a>(s: &'a str, entry: &Entry, index: usize) -> Option<&'a str> {
    let span = entry.terms.get(index)?.clone();
    let text = literal(value(s, span.clone()))?;
    if text.is_empty() {
        return None;
    }
    let plain = text.len() == span.len();
    if plain
        && !text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return None;
    }
    Some(text)
}

struct Node<'a> {
    id: &'a str,
    label: &'a str,
    fill: &'a str,
    ellipse: bool,
}

impl<'a> Node<'a> {
    fn new(id: &'a str) -> Self {
        Self {
            id,
            label: id,
            fill: "white",
            ellipse: false,
        }
    }

    fn set(&mut self, key: &str, text: &'a str) -> Option<()> {
        match key {
            "color" => self.fill = color(text)?,
            "label" => self.label = text,
            "shape" if matches!(text, "ellipse" | "box") => self.ellipse = text == "ellipse",
            _ => return None,
        }
        Some(())
    }

    fn shadow(&self, paper: &mut Paper, area: Box2) -> Option<()> {
        if self.ellipse {
            paper.ellipse(
                Box2 {
                    x: area.x + 3,
                    y: area.y + 6,
                    ..area
                },
                "#999999",
                "none",
            )
        } else {
            paper.shadow(area, 0.7)
        }
    }

    fn paint(&self, paper: &mut Paper, area: Box2) -> Option<()> {
        if self.ellipse {
            paper.ellipse(area, self.fill, "black")?;
        } else {
            paper.rect(area, self.fill, "black")?;
        }
        paper.text(area, self.label)
    }
}

fn color(s: &str) -> Option<&str> {
    if let Some(hex) = s.strip_prefix('#') {
        return (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(s);
    }
    // Only shared named colors, never SVG paint servers or CSS expressions.
    (s.bytes().all(|b| b.is_ascii_alphabetic())
        && s != "transparent"
        && s.parse::<svgtypes::Color>().is_ok())
    .then_some(s)
}

// ':' separates slots in other dialects, so the editor tokenizes it.
// Rejoin it only for a valid unquoted IP address.
fn address_span(s: &str, tokens: &[std::ops::Range<usize>]) -> Option<usize> {
    let count = tokens
        .iter()
        .take_while(|r| &s[(*r).clone()] != ",")
        .count();
    let raw = &s[tokens.first()?.start..tokens.get(count.checked_sub(1)?)?.end];
    raw.parse::<std::net::IpAddr>().ok()?;
    Some(count)
}

fn options<'a>(s: &'a str, entry: &Entry) -> Option<Vec<(&'a str, Option<&'a str>)>> {
    read_options(s, entry, false)
}

fn label_lines(s: &str) -> impl Iterator<Item = &str> {
    s.split("\\n").flat_map(|v| v.split('\n'))
}

fn text_size(paper: &Paper, text: &str) -> Option<(i32, i32)> {
    let (mut width, mut height) = (0, 0);
    for line in label_lines(text) {
        let (w, h) = paper.measure(line)?;
        width = width.max(w);
        height += h + 2;
    }
    Some((width, height - 2))
}

fn option_text<'a>(k: &str, v: &'a str, multiline: bool) -> Option<&'a str> {
    if multiline
        && matches!(k, "label" | "return" | "note" | "leftnote" | "rightnote")
        && !v.is_empty()
    {
        let valid = v.len() <= 256
            && label_lines(v).all(|line| !line.is_empty() && literal(line).is_some());
        valid.then_some(v)
    } else {
        literal(v)
    }
}

fn read_options<'a>(
    s: &'a str,
    entry: &Entry,
    multiline: bool,
) -> Option<Vec<(&'a str, Option<&'a str>)>> {
    let mut parts = entry.options.as_slice();
    if parts.len() > 64 || (parts.is_empty() && entry.append.is_some()) {
        return None;
    }
    let mut out = Vec::new();
    while let [name, rest @ ..] = parts {
        let key = &s[name.clone()];
        parts = rest;
        let val = if let [eq, token, tail @ ..] = rest
            && &s[eq.clone()] == "="
        {
            if key == "address"
                && let Some(n) = address_span(s, &rest[1..])
            {
                parts = &rest[n + 1..];
                Some(&s[token.start..rest[n].end])
            } else {
                parts = tail;
                Some(option_text(key, value(s, token.clone()), multiline)?)
            }
        } else {
            None
        };
        out.push((key, val));
        if let [comma, rest @ ..] = parts {
            if &s[comma.clone()] != "," || rest.is_empty() {
                return None;
            }
            parts = rest;
        }
    }
    Some(out)
}

fn assignment<'a>(s: &'a str, entry: &Entry) -> Option<(&'a str, &'a str)> {
    let (key, token) = entry.assignment(s)?;
    if entry.append.is_some() {
        return None;
    }
    Some((key, literal(value(s, token))?))
}

/// Rack and packet labels can be unquoted phrases, separated from an index
/// by ':' or introduced by '*' for implicit numbering.
fn slot<'a>(s: &'a str, entry: &Entry) -> Option<(Option<&'a str>, &'a str)> {
    let (index, start) = if matches!(entry.term(s, 0)?, "*" | "-") {
        (None, 1)
    } else {
        let colon = entry.terms.iter().position(|r| &s[r.clone()] == ":")?;
        if colon == 0 {
            return None;
        }
        (
            Some(&s[entry.terms[0].start..entry.terms[colon - 1].end]),
            colon + 1,
        )
    };

    let span = entry.terms.get(start)?.start..entry.terms.last()?.end;
    // The reference tokenizers may treat an inline comment as part of
    // an unquoted equipment or field name. Don't silently shorten it.
    let after = s[span.end..].trim_start_matches([' ', '\t']);
    if ["#", "//", "/*"].iter().any(|p| after.starts_with(p)) {
        return None;
    }
    let text = value(s, span);
    if text.is_empty() || text.contains("/*") || text.contains('#') {
        return None;
    }
    Some((index, literal(text)?))
}
