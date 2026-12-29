//! Interpret legacy display syntax in a disposable source copy. The source
//! editor and manufacturing pipeline still use the strict authored model.
use super::{Document, Value, document, reject_tags, settings};
use oneyaml::{DuplicateKeys, NodeKind, NodeRef, PathSegment, ScalarStyle, Span};

pub(super) fn preview_value(source: &str) -> Result<Value, String> {
    let settings = settings(source)?;
    let mut scratch = source.to_owned();
    let mut strict_tree = None;
    // This YAML reader rejects a lone '-' where legacy WireViz accepts a
    // literal flow-list label. Retry only at the offending label position.
    for _ in 0..8 {
        let error = match Document::parse_with(scratch.as_str(), &settings) {
            Ok(tree) => {
                strict_tree = Some(tree);
                break;
            }
            Err(error) => error,
        };
        let Some(at) = lone_dash_label(&error, &scratch) else {
            break;
        };
        scratch.replace_range(at..at + 1, "'-'");
    }

    // LastWins only supplies the source tree. Every non-merge duplicate
    // remains in the scratch source and is checked by the strict reparse.
    let is_strict = strict_tree.is_some();
    let tree = match strict_tree {
        Some(tree) => tree,
        None => Document::parse_with(
            scratch.as_str(),
            &settings.duplicate_keys(DuplicateKeys::LastWins),
        )
        .map_err(|e| e.to_string())?,
    };
    let mut edits = Vec::new();
    part_numbers(&tree, &scratch, &mut edits);
    component_edits(&tree, &scratch, &mut edits)?;
    if edits.is_empty() && is_strict {
        let value = tree.to_value().map_err(|e| e.to_string())?;
        reject_tags(&value)?;
        return Ok(value);
    }
    edits.sort_by_key(|(span, _)| span.start);
    edits.dedup_by(|a, b| a == b);
    let mut boundary = scratch.len();
    for (span, text) in edits.into_iter().rev() {
        if span.end > boundary {
            return Err("Overlapping legacy WireViz YAML declarations".into());
        }
        scratch.replace_range(span.start..span.end, &text);
        boundary = span.start;
    }
    document(&scratch).map(|(_, value)| value)
}

fn lone_dash_label(error: &oneyaml::Error, source: &str) -> Option<usize> {
    let [
        PathSegment::Key(section),
        PathSegment::Key(_),
        PathSegment::Key(list),
        PathSegment::Index(_),
    ] = error.path()?.segments()
    else {
        return None;
    };
    let at = error.span()?.start;
    (section == "connectors"
        && list == "pinlabels"
        && source.as_bytes().get(at) == Some(&b'-')
        && source[..at].trim_end().ends_with(['[', ','])
        && source[at + 1..].trim_start().starts_with([',', ']']))
    .then_some(at)
}

fn component_edits(
    tree: &Document,
    source: &str,
    edits: &mut Vec<(Span, String)>,
) -> Result<(), String> {
    for components in ["connectors", "cables"]
        .into_iter()
        .filter_map(|section| tree.get(section).and_then(NodeRef::as_mapping))
    {
        for (_, component) in components.iter() {
            let Some(attrs) = component.as_mapping() else {
                continue;
            };
            let merges: Vec<_> = attrs
                .iter()
                .filter(|(key, _)| {
                    let span = key.span();
                    source.get(span.start..span.end) == Some("<<")
                })
                .collect();
            if merges.len() > 1 {
                merge_scratch(source, &merges, edits)?;
            }
            if let Some(labels) = component.get("pinlabels").and_then(NodeRef::as_sequence) {
                edits.extend(labels.iter().filter_map(|item| {
                    quote_plain_scalar(item, source, |value| matches!(value, Value::Bool(_)))
                }));
            }
        }
    }
    Ok(())
}

fn quote_plain_scalar(
    node: NodeRef<'_>,
    source: &str,
    matches_type: impl FnOnce(Value) -> bool,
) -> Option<(Span, String)> {
    let scalar = node.as_scalar()?;
    let span = node.span();
    let text = scalar.value();
    (scalar.style() == ScalarStyle::Plain
        && source.get(span.start..span.end) == Some(text.as_ref())
        && scalar.resolved().is_ok_and(matches_type))
    .then(|| (span, format!("'{text}'")))
}

fn part_numbers(tree: &Document, source: &str, edits: &mut Vec<(Span, String)>) {
    let mut pending: Vec<_> = ["connectors", "cables", "templates"]
        .into_iter()
        .filter_map(|key| tree.get(key))
        .collect();
    while let Some(node) = pending.pop() {
        if let Some(mapping) = node.as_mapping() {
            for (key, entry) in mapping.iter() {
                if key
                    .as_scalar()
                    .is_some_and(|key| matches!(key.value().as_ref(), "pn" | "mpn" | "spn"))
                {
                    let quote = |item| {
                        quote_plain_scalar(item, source, |value| matches!(value, Value::Number(_)))
                    };
                    if let Some(items) = entry.as_sequence() {
                        edits.extend(items.iter().filter_map(quote));
                    } else {
                        edits.extend(quote(entry));
                    }
                } else {
                    pending.push(entry);
                }
            }
        } else if let Some(items) = node.as_sequence() {
            pending.extend(items.iter());
        }
    }
}

fn merge_scratch(
    source: &str,
    merges: &[(NodeRef<'_>, NodeRef<'_>)],
    edits: &mut Vec<(Span, String)>,
) -> Result<(), String> {
    let error = "Repeated WireViz merge keys must be block mapping entries with one alias each";
    let mut aliases = Vec::new();
    for &(key, alias) in merges {
        if alias.kind() != NodeKind::Alias
            || !source[..key.span().start]
                .rsplit('\n')
                .next()
                .is_some_and(|prefix| prefix.trim().is_empty())
        {
            return Err(error.into());
        }
        let span = alias.span();
        aliases.push(source.get(span.start..span.end).ok_or(error)?);
    }
    // PyYAML flattens separate merge keys in declaration order. A single
    // YAML merge sequence gives precedence to the first item instead.
    aliases.reverse();
    edits.push((merges[0].1.span(), format!("[{}]", aliases.join(", "))));
    for (key, alias) in &merges[1..] {
        edits.push((Span::new(key.span().start, alias.span().end), String::new()));
    }
    Ok(())
}
