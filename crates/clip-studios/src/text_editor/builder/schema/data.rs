use super::*;
use little_clip_core::diagram::erd;
use std::collections::HashMap;

mod database;
mod network;
pub(super) use database::database;
pub(super) use network::network;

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
        group.references.push(entity.name.span.clone());
        ids.insert(entity.name.text, doc.groups.len());
        group.key = s[group.header.clone()].into();
        let header = through_options(s, &group.header, &entity.options);
        let mut at = header.end;
        for attr in entity.attributes {
            let span = through_options(s, &attr.name.span, &attr.options);
            at = span.end;
            let label = attr.options.get("label");
            let flags = Flags {
                primary: attr.primary,
                foreign: attr.foreign,
                ..Default::default()
            };
            let prefix = trimmed(s, span.start..attr.name.span.start);
            group.fields.push(Member {
                name: attr.name.text,
                identifier: Some(attr.name.span.clone()),
                kind: label.map_or_else(String::new, |t| t.text.clone()),
                badges: flags.badges(),
                flags,
                options: Options::Entity(prefix),
                source: attr.name.span,
                typed: label.map(|t| t.span.clone()),
                remove: (!s[span.clone()].contains('#')).then_some(span),
                inherited: false,
                ..Default::default()
            });
        }
        group.insertion = Insertion::Block(at);
        if group.fields.iter().all(|f| f.remove.is_some())
            && group
                .fields
                .iter()
                .filter_map(|f| f.remove.as_ref())
                .map(Range::len)
                .sum::<usize>()
                == at - header.end
        {
            group.declaration = Some(header.start..at);
        }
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
        doc.groups[link.from.node]
            .references
            .push(rel.left.span.clone());
        doc.groups[link.to.node]
            .references
            .push(rel.right.span.clone());
        link.targets = [Some(rel.left.span), Some(rel.right.span.clone())];
        link.caption = Some(rel.right.span.end..rel.right.span.end);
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
