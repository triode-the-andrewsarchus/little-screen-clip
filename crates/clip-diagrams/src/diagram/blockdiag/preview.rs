//! Native, passive previews of the BlockDiag family. Each dialect must
//! account for the entire source. An unknown feature, ambiguous layout or
//! exceeded limit returns control to the isolated reference renderer.
mod packet;
mod paper;
mod rack;

#[cfg(test)]
mod tests;

use crate::diagram::{Format, ImagePolicy, Rendered, rasterize_svg_with_family};
use little_clip_core::diagram::blocks::{Document, Entry, value};
use paper::{Box2, Paper};

pub(in crate::diagram) fn render(format: Format, source: &str) -> Option<Rendered> {
    let svg = drawing(format, source)?;
    rasterize_svg_with_family(svg, true, ImagePolicy::Block, "Arimo").ok()
}

fn drawing(format: Format, source: &str) -> Option<String> {
    let draw = match format {
        Format::Packetdiag => packet::draw,
        Format::Rackdiag => rack::draw,
        _ => return None,
    };
    if source.len() > 32 * 1024 {
        return None;
    }
    // All six grammars allow an omitted dialect or a generic "diagram"
    // heading. Supply it on the preview copy so the scanner also knows
    // when to keep an unquoted equipment or field name as a phrase.
    let flavor = format.source_extension()?;
    let source = source.trim_start_matches('\u{feff}').trim_start();
    let headed;
    let source = if let Some(body) = source
        .strip_prefix("diagram")
        .unwrap_or(source)
        .trim_start()
        .strip_prefix('{')
    {
        headed = format!("{flavor} {{{body}");
        &headed
    } else {
        source
    };
    let doc = Document::read(source).ok()?;
    let root = &doc.sections.first()?.heading;
    if root.terms.len() != 1
        || root.term(source, 0)? != flavor
        || root.append.is_some()
        || doc.entries.len() > 256
        || doc.sections.len() > 33
    {
        return None;
    }
    draw(source, &doc)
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

fn options<'a>(s: &'a str, entry: &Entry) -> Option<Vec<(&'a str, Option<&'a str>)>> {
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
            parts = tail;
            Some(literal(value(s, token.clone()))?)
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
