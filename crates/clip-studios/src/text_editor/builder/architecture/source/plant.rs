use super::super::plant::Decoration;
use super::*;
static STYLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<<[^>]*>>|#[\w-]+").unwrap());

pub(super) const NODE: &str = r#"^(?:(?<kind>actor|person|component|usecase/?|database|queue|cloud|package|rectangle|node|artifact|storage|folder|frame|interface|file|agent|card)\s+|\(\)\s*)?(?<value>\[[^\]]+\]|\([^)]+\)|:[^:]+:|"[^"]+"|[\w.-]+)(?:\s+as\s+(?<alias>[\w.-]+|"[^"]+"))?(?<decor>(?:\s+(?:<<[^>]*>>|#[\w-]+))*)$"#;
pub(super) const EDGE: &str = r#"^(?<a>\[[^\]]+\]|\([^)]+\)|:[^:]+:|"[^"]+"|[\w.-]+?)\s*(?<op>(?:<\|?)?[-.]+(?:(?:up|down|left|right|u|d|l|r)[-.]+)?(?:\|?>)?)\s*(?<b>\[[^\]]+\]|\([^)]+\)|:[^:]+:|"[^"]+"|[\w.-]+)(?:\s*:\s*(?<label>.*))?$"#;

fn shorthand(token: &str) -> Option<&'static str> {
    match token.as_bytes().first()? {
        b'[' => Some("component"),
        b'(' => Some("usecase"),
        b':' => Some("actor"),
        _ => None,
    }
}

pub(super) fn is_declaration(text: &str, m: &Captures<'_>) -> bool {
    m.name("kind").is_some() || text.starts_with("()") || shorthand(&m["value"]).is_some()
}

fn interior(token: &str) -> &str {
    if shorthand(token).is_some() || token.starts_with('"') {
        &token[1..token.len() - 1]
    } else {
        token
    }
}

pub(super) fn implicit(id: &str, header: Range<usize>) -> Element {
    Element {
        id: Some(id.into()),
        kind: shorthand(id).unwrap_or("component").into(),
        name: interior(id).into(),
        header,
        label: None,
        parent: None,
        body: None,
        fields: Fields::default(),
    }
}

fn decoration(row: &Statement, m: &Captures<'_>) -> Option<Decoration> {
    let value = m.name("value")?;
    let at = row.head.start;
    let mut style = Decoration::default();
    let shorthand = shorthand(value.as_str()).is_some();
    // With a quoted display name after "as", the shorthand token itself
    // is still the ID. A role conversion would break every reference to it.
    let explicit_id = m
        .name("alias")
        .is_some_and(|v| !v.as_str().starts_with('"'));
    if shorthand && explicit_id {
        style.shorthand = true;
        style.role = Some(at..at + value.end());
    } else if !shorthand {
        style.role = m.name("kind").map(|k| span(k, at));
    }
    let suffix = m.name("decor")?;
    for token in STYLE.find_iter(suffix.as_str()) {
        let field = if token.as_str().starts_with('#') {
            &mut style.color
        } else {
            &mut style.stereotype
        };
        if field.replace(span(token, at + suffix.start())).is_some() {
            return None;
        }
    }
    Some(style)
}

pub(super) fn element(row: &Statement, m: &Captures<'_>) -> Element {
    let value = m.name("value").unwrap();
    let alias = m.name("alias");
    let (display, id) = match alias {
        Some(name) if name.as_str().starts_with('"') => (name, value),
        _ => (value, alias.unwrap_or(value)),
    };
    let name = interior(display.as_str());
    let kind = m
        .name("kind")
        .map(|t| t.as_str())
        .or_else(|| shorthand(value.as_str()))
        .unwrap_or("interface");
    let start = row.head.start + display.start();
    let pad = usize::from(display.as_str() != name);
    let label = ((alias.is_some() && pad != 0) || (alias.is_none() && pad == 0))
        .then_some(start + pad..start + pad + name.len());
    Element {
        name: name.into(),
        id: Some(id.as_str().into()),
        kind: kind.into(),
        label,
        header: row.head.clone(),
        body: row.body.clone(),
        parent: None,
        fields: Fields {
            decoration: decoration(row, m),
            ..Fields::default()
        },
    }
}

fn block_end(t: &str) -> Option<&'static str> {
    if t.starts_with("/'") && !t.ends_with("'/") {
        Some("'/")
    } else if t.starts_with("note ") && !t.contains(':') {
        Some("end note")
    } else if t == "legend" || t.starts_with("legend ") {
        Some("endlegend")
    } else {
        None
    }
}

fn content(s: &str) -> impl Iterator<Item = (&str, usize, Range<usize>)> {
    let mut skip = None;
    statements(s).filter(move |(t, _, _)| {
        if let Some(end) = skip {
            if t.ends_with(end) {
                skip = None;
            }
            return false;
        }
        skip = block_end(t);
        skip.is_none() && !t.is_empty() && !t.starts_with(['\'', '!']) && !t.starts_with("/'")
    })
}

pub(super) fn rows(s: &str) -> Result<Model, String> {
    let mut start = None;
    let mut end = None;
    let mut rows = Vec::new();
    for (t, at, line) in content(s) {
        if t.starts_with("@startuml") {
            if start.replace(line.end).is_some() {
                return Err("Use Source for multiple PlantUML blocks.".into());
            }
        } else if t.starts_with("@enduml") {
            end = Some(line.start);
        } else if start.is_some() && end.is_none() {
            rows.push((t, at));
        }
    }
    let body = start
        .zip(end)
        .filter(|(a, b)| a <= b)
        .map(|(a, b)| a..b)
        .ok_or("Use one complete @startuml block for a diagram.")?;
    Ok(Model {
        body,
        rows: scopes(rows)?,
    })
}

fn scopes(lines: Vec<(&str, usize)>) -> Result<Vec<Statement>, String> {
    let mut rows: Vec<Statement> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (t, at) in lines {
        if t == "}" {
            let i = stack.pop().ok_or("Unexpected closing brace.")?;
            rows[i].body.as_mut().unwrap().end = at;
            continue;
        }
        let open = t.ends_with('{');
        let head = t.strip_suffix('{').unwrap_or(t).trim_end();
        if open {
            if stack.len() >= 32 || head.is_empty() {
                return Err("Keep the opening brace on its declaration line and use up to 32 nested groups.".into());
            }
            stack.push(rows.len());
        }
        let end = at + t.len();
        rows.push(Statement {
            head: at..at + head.len(),
            body: open.then_some(end..end),
        });
    }
    if !stack.is_empty() {
        return Err("Check for an unclosed group or a shared closing line.".into());
    }
    Ok(rows)
}
