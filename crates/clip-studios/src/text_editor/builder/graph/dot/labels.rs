//! Keep rich labels opaque to plain-text edits. A named record field is a
//! real port. Editing its caption leaves the name, braces and wiring intact.
use super::*;

pub(super) fn caption(s: &str, span: &Option<Span>) -> String {
    let Some(span) = span else {
        return String::new();
    };
    let text = &s[body(s, span)];
    if text.starts_with('<') && s[span.clone()].starts_with('<') {
        return html(text).map_or_else(|| "HTML label".into(), |(title, _)| title);
    }
    text.replace("\\\"", "\"").replace("\\\n", "")
}

pub(super) fn populate(s: &str, node: &mut Node) -> Result<(), String> {
    let style = node.effective();
    let Some(label) = &style.label else {
        node.name = node.key.clone();
        return Ok(());
    };
    let token = &s[label.clone()];
    let own = node.props.label.is_some();
    if token.starts_with('<') {
        node.fixed_label = true;
        if let Some((title, rows)) = html(token) {
            node.name = title;
            for (port, text) in rows {
                field(node, &port, &text, None);
            }
        }
    } else if matches!(Properties::text(s, &style.shape), "record" | "Mrecord") {
        node.fixed_label = true;
        record(s, node, body(s, label), own && token.starts_with('"'))?;
    } else {
        node.name = caption(s, &style.label);
        node.span = node.props.label.as_ref().map(|r| body(s, r));
    }
    if node.name.is_empty() || node.name == "\\N" {
        node.name = node.key.clone();
    }
    Ok(())
}

fn html(token: &str) -> Option<(String, Vec<(String, String)>)> {
    let markup = token.strip_prefix('<')?.strip_suffix('>')?;
    let options = roxmltree::ParsingOptions {
        nodes_limit: 4096,
        ..Default::default()
    };
    let xml = roxmltree::Document::parse_with_options(markup, options).ok()?;
    let mut title = String::new();
    let mut ports = vec![];
    for element in xml.descendants().filter(|n| n.is_element()) {
        let port = element
            .attributes()
            .find(|a| a.name().eq_ignore_ascii_case("port"));
        if port.is_none() && !element.tag_name().name().eq_ignore_ascii_case("td") {
            continue;
        }
        let text = cell(element);
        if let Some(port) = port {
            if ports.len() == 64 {
                return None;
            }
            ports.push((port.value().into(), text));
        } else if title.is_empty() {
            title = text;
        }
    }
    if ports.is_empty() && title.is_empty() {
        title = cell(xml.root_element());
    }
    Some((title, ports))
}

fn cell(element: roxmltree::Node<'_, '_>) -> String {
    element
        .descendants()
        .filter(|n| n.is_text())
        .filter_map(|n| n.text())
        .flat_map(str::split_whitespace)
        .take(12)
        .collect::<Vec<_>>()
        .join(" ")
}

fn field(node: &mut Node, port: &str, caption: &str, span: Option<Span>) {
    let caption = caption.trim().replace("\\\"", "\"");
    let id = if port.is_empty() {
        node.id.clone()
    } else {
        format!("{}:{}", node.id, quoted(port))
    };
    node.members.push(Node {
        key: port.into(),
        id,
        name: caption,
        fixed_label: span.is_none(),
        span,
        ..Default::default()
    });
}

// Quoting keywords is necessary even when they look like ordinary names.
pub(super) fn quoted(name: &str) -> String {
    if simple_identifier(name)
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "graph" | "digraph" | "subgraph" | "strict" | "node" | "edge"
        )
    {
        name.into()
    } else {
        format!("\"{}\"", name.replace('"', "\\\""))
    }
}

fn record(s: &str, node: &mut Node, span: Span, own: bool) -> Result<(), String> {
    let mut start = span.start;
    let mut i = start;
    while i < span.end {
        match s.as_bytes()[i] {
            b'\\' => i += 1,
            b'|' | b'{' | b'}' => {
                record_cell(s, node, start..i, own)?;
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    record_cell(s, node, start..span.end, own)
}

fn record_cell(s: &str, node: &mut Node, span: Span, own: bool) -> Result<(), String> {
    let text = s[span.clone()].trim();
    if text.is_empty() {
        return Ok(());
    }
    let (port, caption) = text
        .strip_prefix('<')
        .and_then(|t| t.split_once('>'))
        .unwrap_or(("", text));
    let stop = span.start + s[span].trim_end().len();
    let range = stop - caption.trim().len()..stop;
    if port.is_empty() && node.name.is_empty() && node.members.is_empty() {
        node.name = caption.trim().replace("\\\"", "\"");
        node.span = own.then_some(range);
        return Ok(());
    }
    if node.members.len() == 64 {
        return Err("Design supports 64 fields per record.".into());
    }
    field(node, port.trim(), caption, own.then_some(range));
    Ok(())
}
