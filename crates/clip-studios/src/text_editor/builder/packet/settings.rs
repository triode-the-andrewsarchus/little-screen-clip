//! The parser identifies each authored setting. Edit a matching scalar or
//! insert into a simple block mapping. Leave indirect values, repeated keys
//! and ambiguous indentation to Source.
use super::*;
use serde_json::Value;

pub(super) const MAX_COLUMNS: usize = 128;
const LOCKED: &str = "Edit this layout setting in Source.";
const KEYS: [&str; 3] = ["bitsPerRow", "bitOrder", "showBits"];

#[derive(Clone, Copy)]
pub(super) enum OptionEdit {
    Columns(usize),
    Reverse,
    Numbers,
}

impl OptionEdit {
    fn index(self) -> usize {
        match self {
            Self::Columns(_) => 0,
            Self::Reverse => 1,
            Self::Numbers => 2,
        }
    }
}

pub(super) struct Layout {
    pub columns: usize,
    pub reverse: bool,
    pub numbers: bool,
    sites: [Option<Site>; 3],
}

impl Layout {
    pub fn editable(&self, setting: OptionEdit) -> bool {
        self.sites[setting.index()].is_some()
    }

    pub fn change(&self, s: &str, setting: OptionEdit) -> Result<String, &'static str> {
        let value = match setting {
            OptionEdit::Columns(n) if (1..=MAX_COLUMNS).contains(&n) => n.to_string(),
            OptionEdit::Columns(_) => return Err("Use between 1 and 128 bits per row."),
            OptionEdit::Reverse if self.reverse => "ascending".into(),
            OptionEdit::Reverse => "descending".into(),
            OptionEdit::Numbers => (!self.numbers).to_string(),
        };
        let site = self.sites[setting.index()].as_ref().ok_or(LOCKED)?;
        let text = format!("{}{}{}", site.prefix, value, site.suffix);
        Ok(replace(s, site.span.clone(), &text))
    }
}

struct Site {
    span: Range<usize>,
    prefix: String,
    suffix: String,
}

#[derive(Default)]
pub(super) struct Locations {
    pub blocked: bool,
    front: Option<(usize, String, bool)>,
    config: Vec<Range<usize>>,
    packet: Vec<Range<usize>>,
    keys: [Vec<Range<usize>>; 3],
}

impl Locations {
    pub fn frontmatter(&mut self, s: &str, end: usize, indent: &str, has_config: bool) {
        let Some(tail) = s.get(end..) else {
            self.blocked = true;
            return;
        };
        let at = end + tail.len() - tail.trim_start_matches(['\r', '\n']).len();
        self.front = Some((at, indent.into(), has_config));
    }

    pub fn key(&mut self, path: &[&str], span: Range<usize>, safe: bool) {
        let collection = match path {
            ["config"] => &mut self.config,
            ["config", "packet"] | ["packet"] => &mut self.packet,
            ["config", "packet", name] | ["packet", name] => {
                let Some(index) = KEYS.iter().position(|k| k == name) else {
                    return;
                };
                &mut self.keys[index]
            }
            _ => return,
        };
        collection.push(span);
        self.blocked |= !safe;
    }

    pub fn layout(self, s: &str, config: &Value) -> Result<Layout, &'static str> {
        let width = config["bitsPerRow"].as_f64().unwrap_or(32.);
        if width.fract() != 0. || !(1.0..=MAX_COLUMNS as f64).contains(&width) {
            return Err("Use a whole number of bits per row between 1 and 128.");
        }
        Ok(Layout {
            columns: width as usize,
            reverse: config["bitOrder"] == "descending",
            numbers: config["showBits"].as_bool().unwrap_or(true),
            sites: std::array::from_fn(|i| self.locate(s, i, &config[KEYS[i]])),
        })
    }

    fn locate(&self, s: &str, index: usize, original: &Value) -> Option<Site> {
        if self.blocked || self.packet.len() > 1 || self.config.len() > 1 {
            return None;
        }
        match self.keys[index].as_slice() {
            [key] => return scalar(s, key.end, original, index),
            [] => (),
            _ => return None,
        }
        let nl = newline(s);
        let (at, prefix, suffix) = if let [packet] = self.packet.as_slice() {
            let (at, indent) = child_indent(s, packet.clone())?;
            (at, indent, nl.to_owned())
        } else if let [config] = self.config.as_slice() {
            let (at, indent) = child_indent(s, config.clone())?;
            (at, format!("{indent}packet:{nl}{indent}  "), nl.to_owned())
        } else if let Some((at, indent, false)) = &self.front {
            if !s.get(*at..)?.trim_start().starts_with("---") {
                return None;
            }
            (
                *at,
                format!("{indent}config:{nl}{indent}  packet:{nl}{indent}    "),
                nl.to_owned(),
            )
        } else if self.front.is_none() {
            let start = s.len() - s.trim_start_matches('\u{feff}').len();
            (
                start,
                format!("---{nl}config:{nl}  packet:{nl}    "),
                format!("{nl}---{nl}"),
            )
        } else {
            return None;
        };
        Some(Site {
            span: at..at,
            prefix: format!("{prefix}{}: ", KEYS[index]),
            suffix,
        })
    }
}

/// A key span excludes quotes. A string value keeps the existing delimiter.
fn scalar(s: &str, end: usize, original: &Value, index: usize) -> Option<Site> {
    let after_key = s.get(end..)?.trim_start_matches(['\'', '"']);
    let after_colon = after_key
        .trim_start()
        .strip_prefix(':')?
        .trim_start_matches([' ', '\t']);
    let token = after_colon.trim_start_matches(['\'', '"']);
    let value = token
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
        .next()?;
    // The native layout ignores quoted numbers and booleans.
    let matched = match (original, index) {
        (Value::String(text), 1) => value == text,
        (Value::Number(n), 0) => value.parse::<f64>().ok() == n.as_f64(),
        (Value::Bool(flag), 2) => value.parse::<bool>().ok() == Some(*flag),
        _ => false,
    };
    if !matched {
        return None;
    }
    let start = s.len() - token.len();
    Some(Site {
        span: start..start + value.len(),
        prefix: String::new(),
        suffix: String::new(),
    })
}

/// Derive insertion depth from an existing child, avoiding guessed spaces
/// on documents whose mappings use four spaces or another local convention.
fn child_indent(s: &str, key: Range<usize>) -> Option<(usize, String)> {
    let line = drawing::entry_line(s, key.clone())?;
    let suffix = s[key.end..line.end].trim().strip_prefix(':')?.trim_start();
    if !suffix.is_empty() && !suffix.starts_with('#') {
        return None;
    }
    let child = s[line.end..]
        .lines()
        .find(|text| !text.trim().is_empty() && !text.trim_start().starts_with('#'))?;
    let indent = &child[..child.len() - child.trim_start().len()];
    (indent.len() > key.start - line.start).then(|| (line.end, indent.into()))
}
