use super::{MAX_RESOURCES, Script, Value};
use regex::Regex;
use std::{
    ops::Range,
    path::{Component, Path},
    sync::LazyLock,
};

static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)//[^\n]*|/\*.*?(?:\*/|\z)|"(?:\\.|[^"\\])*(?:"|\z)|[a-zA-Z_$][a-zA-Z_$0-9]*|(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?|\S"#).unwrap()
});
static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)//[^\n]*|/\*.*?(?:\*/|\z)|"(?:\\.|[^"\\])*(?:"|\z)|\b(?:use|include)\s*<([^>\n]+)>|\b(?:import|surface)\s*\(\s*(?:file\s*=\s*)?"([^"\n]+)""#).unwrap()
});

/// Byte ranges into the immutable source are shared by the outline and highlighter.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TokenKind {
    Keyword,
    Call,
    Literal,
    Comment,
    Plain,
}

#[derive(Debug)]
pub struct Symbol {
    pub signature: String,
    pub line: usize,
    pub depth: usize,
    pub function: bool,
}
impl Symbol {
    pub(super) fn retained_bytes(&self) -> usize {
        size_of::<Self>() + self.signature.capacity()
    }
}

#[derive(Debug)]
pub struct Parameter {
    pub name: String,
    pub group: String,
    pub help: String,
    pub default: Value,
    pub range: Option<[f64; 3]>,
    pub choices: Vec<(String, Value)>,
    span: Range<usize>,
}
impl Parameter {
    pub(super) fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            + self.name.capacity()
            + self.group.capacity()
            + self.help.capacity()
            + self.span.len()
            + self
                .choices
                .iter()
                .map(|(s, _)| size_of::<(String, Value)>() + 2 * s.capacity())
                .sum::<usize>()
    }
}

pub(super) fn references(text: &str, dir: &Path) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    for captures in REFERENCE.captures_iter(text) {
        let Some(name) = captures.get(1).or_else(|| captures.get(2)) else {
            continue;
        };
        let path = dir.join(name.as_str().trim());
        let name = path.to_str().ok_or("Invalid reference")?;
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(
            ext.as_str(),
            "scad" | "stl" | "off" | "amf" | "3mf" | "dxf" | "svg" | "png" | "dat"
        ) || name.len() > 512
            || name.contains('\\')
            || name.ends_with(".preview.scad")
            || path
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err(format!(
                "Unavailable external OpenSCAD reference {}",
                name.chars().take(120).collect::<String>()
            ));
        }
        if files.len() >= MAX_RESOURCES {
            return Err("Too many OpenSCAD references".into());
        }
        files.push(
            path.components()
                .collect::<std::path::PathBuf>()
                .to_string_lossy()
                .into_owned(),
        );
    }
    Ok(files)
}

fn number(value: &str) -> Option<f64> {
    value
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1e12)
}
fn slider(spec: &str) -> Option<[f64; 3]> {
    let parts = spec.split(':').map(number).collect::<Option<Vec<_>>>()?;
    let (lo, step, hi) = match *parts.as_slice() {
        [hi] => (0., 1., hi),
        [lo, hi] => (lo, 1., hi),
        [lo, step, hi] => (lo, step, hi),
        _ => return None,
    };
    (lo < hi && step > 0.).then_some([lo, step, hi])
}
fn choices(spec: &str, default: &Value) -> Vec<(String, Value)> {
    if spec.is_empty() {
        return Vec::new();
    }
    spec.split(',')
        .take(64)
        .filter_map(|item| {
            let (value, label) = item.trim().split_once(':').unwrap_or((item, item));
            let value = if default.is_string() {
                Value::String(value.trim().trim_matches('"').into())
            } else {
                Value::from(number(value)?)
            };
            Some((label.trim().to_owned(), value))
        })
        .collect()
}

fn literal(raw: &str) -> Option<Value> {
    if let Some(n) = number(raw) {
        return Some(Value::from(n));
    }
    match serde_json::from_str(raw).ok()? {
        v @ (Value::Bool(_) | Value::String(_)) => Some(v),
        Value::Array(v) if (1..=4).contains(&v.len()) && v.iter().all(Value::is_number) => {
            Some(Value::Array(v))
        }
        _ => None,
    }
}
fn control(text: &str, span: Range<usize>, group: &str) -> Option<Parameter> {
    let raw = text.get(span.clone())?;
    if raw.len() > 2048 || group.eq_ignore_ascii_case("hidden") {
        return None;
    }
    let (name, value) = raw.split_once('=')?;
    let name = name.trim();
    if name.is_empty()
        || !name.as_bytes()[0].is_ascii_alphabetic() && !name.starts_with('_')
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return None;
    }
    let default = literal(value.trim())?;
    let suffix = &text[span.end + 1..];
    let hint = suffix
        .get(..suffix.floor_char_boundary(suffix.len().min(1024)))
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default()
        .trim();
    let spec = hint
        .strip_prefix("//")
        .and_then(|s| s.trim().strip_prefix('['))
        .and_then(|s| s.split_once(']'))
        .map_or("", |(s, _)| s);
    let range = if default.is_number() || default.is_array() {
        slider(spec)
    } else {
        None
    };
    let choices = if range.is_none() && !default.is_array() {
        choices(spec, &default)
    } else {
        Vec::new()
    };
    let help = text[..span.start]
        .rsplit_once('\n')
        .filter(|(_, indent)| indent.trim().is_empty())
        .and_then(|(before, _)| before.rsplit('\n').next())
        .and_then(|line| line.trim().strip_prefix("//"))
        .unwrap_or_default()
        .trim()
        .chars()
        .take(256)
        .collect();
    Some(Parameter {
        name: name.to_string(),
        group: group.to_owned(),
        help,
        default,
        range,
        choices,
        span: (span.end - value.len())..span.end,
    })
}

fn token_kind(s: &str, rest: &str) -> TokenKind {
    match s {
        "module" | "function" | "include" | "use" | "if" | "else" | "for" | "let" | "each"
        | "assert" | "echo" => TokenKind::Keyword,
        "true" | "false" | "undef" => TokenKind::Literal,
        _ if s.starts_with("//") || s.starts_with("/*") => TokenKind::Comment,
        _ if s.starts_with('"') || s.as_bytes()[0].is_ascii_digit() => TokenKind::Literal,
        _ if rest.trim_start().starts_with('(') => TokenKind::Call,
        _ => TokenKind::Plain,
    }
}

fn signature(rest: &str) -> String {
    let mut depth = 0usize;
    let mut signature = String::new();
    for token in TOKEN.find_iter(&rest[..rest.floor_char_boundary(rest.len().min(4096))]) {
        let part = token.as_str();
        match part {
            "{" | ";" | "}" => break,
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            _ if part.starts_with("//") || part.starts_with("/*") => continue,
            _ => (),
        }
        if part == "," {
            signature.push_str(", ");
        } else {
            signature.extend(part.chars().take(192));
        }
        if signature.len() >= 192 || (part == ")" && depth == 0) {
            break;
        }
    }
    signature
}

impl Script {
    /// Inspect literal controls and symbols without loading includes or evaluating code.
    ///
    /// # Errors
    /// Returns an error for a script exceeding the source or token limit.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > super::LIMIT {
            return Err("OpenSCAD source exceeds the read limit".into());
        }
        let mut script = Self {
            source: text.to_owned(),
            symbols: vec![],
            parameters: vec![],
            tokens: vec![],
            resources: vec![],
            missing: vec![],
            resource_error: None,
        };
        let (mut depth, mut start, mut group) = (0usize, None, String::new());
        let (mut line, mut prev, mut directive) = (1, 0, false);
        for m in TOKEN.find_iter(text) {
            if script.tokens.len() >= 150_000 {
                return Err("OpenSCAD source has too many tokens".into());
            }
            line += text[prev..m.start()]
                .bytes()
                .filter(|b| *b == b'\n')
                .count();
            prev = m.start();
            let kind = token_kind(m.as_str(), &text[m.end()..]);
            script.tokens.push((m.range(), kind));
            if kind == TokenKind::Comment {
                if depth == 0
                    && let Some(g) = m
                        .as_str()
                        .strip_prefix("/*")
                        .and_then(|s| s.trim().strip_prefix('['))
                        .and_then(|s| s.split_once(']'))
                {
                    group = g.0.trim().chars().take(96).collect();
                }
                continue;
            }
            match m.as_str() {
                "module" | "function" if script.symbols.len() < 256 => {
                    start = None;
                    let signature = signature(&text[m.end()..]);
                    script.symbols.push(Symbol {
                        signature,
                        line,
                        depth,
                        function: m.as_str() == "function",
                    });
                }
                "{" => {
                    start = None;
                    depth += 1;
                }
                "}" => depth = depth.saturating_sub(1),
                ";" => {
                    if let Some(offset) = start.take()
                        && script.parameters.len() < 128
                        && let Some(p) = control(text, offset..m.start(), &group)
                    {
                        script.parameters.push(p);
                    }
                }
                "include" | "use" => {
                    start = None;
                    directive = true;
                }
                ">" if directive => directive = false,
                _ if depth == 0 && !directive => {
                    start.get_or_insert(m.start());
                }
                _ => (),
            }
        }
        Ok(script)
    }

    pub(super) fn variation(&self, values: &[Value]) -> Result<Vec<u8>, String> {
        if values.len() != self.parameters.len() {
            return Err("Parameter count changed".into());
        }
        let mut output = String::with_capacity(self.source.len());
        let mut pos = 0;
        for (p, value) in self.parameters.iter().zip(values) {
            if value == &p.default {
                continue;
            }
            let encoded = value.to_string();
            if encoded.len() > 2048
                || literal(&encoded).is_none()
                || std::mem::discriminant(value) != std::mem::discriminant(&p.default)
            {
                return Err(format!("Invalid literal for {}", p.name));
            }
            output.push_str(&self.source[pos..p.span.start]);
            output.push_str(&encoded);
            pos = p.span.end;
        }
        output.push_str(&self.source[pos..]);
        Ok(output.into_bytes())
    }
}
