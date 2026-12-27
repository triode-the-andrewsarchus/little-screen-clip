use super::*;
use clip_diagrams::diagram::dbml_source;
use little_clip_core::diagram::erd;
use std::collections::HashMap;

pub(super) fn database(s: &str) -> Result<Document, String> {
    let body = s.trim_start_matches('\u{feff}');
    let skip = s.len() - body.len();
    let ast = dbml_source::parse(body)?;
    let mut doc = Document {
        end: s.len(),
        ..Default::default()
    };
    for table in ast.tables() {
        doc.groups.push(table_card(s, table, skip)?);
    }
    for pair in dbml_source::references(&ast)? {
        let link = reference(s, &doc, pair, skip)?;
        doc.links.push(link);
    }
    Ok(doc)
}

fn table_card(s: &str, table: &dbml_source::TableBlock, skip: usize) -> Result<Group, String> {
    let shift = |r: &Range<usize>| r.start + skip..r.end + skip;
    let header = trimmed(s, shift(&table.ident.span_range));
    let mut group = Group::new(&s[header.clone()], header);
    let block = shift(&table.span_range);
    let close = block
        .end
        .checked_sub(1)
        .filter(|&i| s.as_bytes()[i] == b'}')
        .ok_or("Missing table boundary.")?;
    let records = table.records.iter().any(|r| r.columns.is_empty());
    if !records {
        group.insertion = Insertion::Block(slot(s, close));
    }
    for column in &table.cols {
        let source = shift(&column.span_range);
        let inherited = !block.contains(&source.start);
        let settings = column.settings.as_ref();
        let pk = settings.is_some_and(|c| c.is_pk);
        let fk = settings.is_some_and(|c| !c.refs.is_empty());
        let locked = inherited || !table.records.is_empty();
        let field = Member {
            name: column.name.raw.clone(),
            identifier: None,
            kind: column.r#type.raw.clone(),
            badges: badges(pk, fk),
            typed: (!locked).then(|| shift(&column.r#type.span_range)),
            remove: (!locked && !pk && !fk && table.indexes.is_none())
                .then(|| owned_line(s, &source))
                .flatten(),
            inherited,
            source,
        };
        group.fields.push(field);
    }
    group.description = if records {
        "Sample records · fixed columns".into()
    } else {
        format!("{} columns", group.fields.len())
    };
    Ok(group)
}

fn reference(
    s: &str,
    doc: &Document,
    pair: dbml_source::Pair,
    skip: usize,
) -> Result<Link, String> {
    let shift = |r: &Range<usize>| r.start + skip..r.end + skip;
    let span = shift(&pair.span);
    let between = shift(&pair.between);
    let operator = if pair.inline {
        let colon = s[between.clone()]
            .find(':')
            .ok_or("Missing inline reference.")?;
        trimmed(s, between.start + colon + 1..between.end)
    } else {
        trimmed(s, between)
    };
    let (a, i) = pair.from;
    let (b, j) = pair.to;
    let mut link = Link::new(row(a, i), row(b, j), s, span.clone(), operator);
    if pair.composite || (pair.inline && doc.groups[a].fields[i].inherited) {
        link.token = None;
    } else {
        link.remove = if pair.inline {
            inline_removal(s, &span)
        } else {
            ref_removal(s, &span)
        };
    }
    if pair.composite {
        link.label = "Composite".into();
    }
    Ok(link)
}

fn inline_removal(s: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let before = s[..range.start].trim_end();
    let after = s[range.end..].trim_start();
    if after.starts_with(',') {
        return Some(range.start..s.len() - after.len() + 1);
    }
    if before.ends_with(',') {
        return Some(before.len() - 1..range.end);
    }
    if before.ends_with('[') && after.starts_with(']') {
        return Some(before.len() - 1..s.len() - after.len() + 1);
    }
    None
}
fn ref_removal(s: &str, range: &Range<usize>) -> Option<Range<usize>> {
    let statement = line(s, range);
    let head = s[statement.start..range.start].trim();
    (head.eq_ignore_ascii_case("ref:") && s[range.end..statement.end].trim().is_empty())
        .then_some(statement)
}
fn badges(pk: bool, fk: bool) -> String {
    match (pk, fk) {
        (true, true) => "PK/FK",
        (true, false) => "PK",
        (false, true) => "FK",
        _ => "",
    }
    .into()
}

// Erd allows multi-line option lists. Advance past the closing brace, never
// insert the next row into the middle of the previous row's settings.
fn through_options(s: &str, name: &Range<usize>, options: &erd::Options) -> Range<usize> {
    let mut end = name.end;
    if let Some(last) = options.values().map(|v| v.span.end).max() {
        end = s[last..].find('}').map_or(last, |i| last + i + 1);
    }
    line(s, &(name.start..end))
}
pub(super) fn entities(s: &str) -> Result<Document, String> {
    let input = erd::parse(s)?;
    let mut doc = Document {
        end: s.len(),
        ..Default::default()
    };
    let mut ids = HashMap::new();
    for entity in input.entities {
        let mut group = Group::new(&entity.name.text, entity.name.span.clone());
        ids.insert(entity.name.text, doc.groups.len());
        group.key = s[group.header.clone()].into();
        let mut at = through_options(s, &group.header, &entity.options).end;
        for attr in entity.attributes {
            let span = through_options(s, &attr.name.span, &attr.options);
            at = span.end;
            let label = attr.options.get("label");
            group.fields.push(Member {
                name: attr.name.text,
                identifier: Some(attr.name.span.clone()),
                kind: label.map_or_else(String::new, |t| t.text.clone()),
                badges: badges(attr.primary, attr.foreign),
                source: attr.name.span,
                typed: label.map(|t| t.span.clone()),
                remove: (!attr.primary && !s[span.clone()].contains('#')).then_some(span),
                inherited: false,
            });
        }
        group.insertion = Insertion::Block(at);
        doc.groups.push(group);
    }
    for rel in input.relations {
        let span = through_options(s, &(rel.left.span.start..rel.right.span.end), &rel.options);
        let op = trimmed(s, rel.left.span.end..rel.right.span.start);
        let mut link = Link::new(
            ids[&rel.left.text],
            ids[&rel.right.text],
            s,
            span.clone(),
            op,
        );
        if let Some(label) = rel.options.get("label") {
            link.label = label.text.clone();
            link.caption = Some(label.span.clone());
        }
        if !s[span.clone()].contains('#') {
            link.remove = Some(span);
        }
        doc.links.push(link);
    }
    Ok(doc)
}

pub(super) fn network(s: &str) -> Result<Document, String> {
    let network = Regex::new(r"^network\s+([\w.-]+)\s*\{$").unwrap();
    let host = Regex::new(r"^([\w.-]+)\s*(?:\[.*\])?;$").unwrap();
    let address = Regex::new(r#"\baddress\s*=\s*"([^"]*)""#).unwrap();
    let mut doc = Document {
        end: s.rfind('}').ok_or("Missing nwdiag block.")?,
        ..Default::default()
    };
    let mut previous = HashMap::new();
    let mut current = None;
    for (text, at, span) in statements(&s[..doc.end]) {
        if let Some(c) = network.captures(text) {
            if current.is_some() {
                return Err("Nested networks need Source editing.".into());
            }
            current = Some(Group::new(&c[1], span));
            continue;
        }
        let Some(group) = current.as_mut() else {
            continue;
        };
        let addr = address
            .captures(text)
            .and_then(|c| c.get(1))
            .map(|m| at + m.start()..at + m.end());
        if text == "}" {
            group.insertion = Insertion::Block(span.start);
            doc.groups.push(current.take().unwrap());
        } else if text.starts_with("address") && text.contains('=') && !text.contains('[') {
            group.description = addr
                .as_ref()
                .map_or_else(String::new, |r| s[r.clone()].into());
            group.address = addr;
        } else if let Some(c) = host.captures(text) {
            let name = c.get(1).unwrap().as_str();
            let p = row(doc.groups.len(), group.fields.len());
            let old = previous.insert(name, p);
            if let Some(other) = old {
                doc.links.push(Link {
                    from: other,
                    to: p,
                    source: span.clone(),
                    style: "host".into(),
                    token: None,
                    label: String::new(),
                    caption: None,
                    remove: None,
                });
            }
            group.fields.push(Member {
                name: name.into(),
                kind: addr
                    .as_ref()
                    .map_or_else(String::new, |r| s[r.clone()].into()),
                source: span.clone(),
                typed: addr,
                remove: Some(span),
                ..Default::default()
            });
        }
    }
    if current.is_some() {
        return Err("Missing network boundary.".into());
    }
    Ok(doc)
}
