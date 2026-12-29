//! Independent, unescaped boxes have distinct spans for each compartment.
//! A reference to a box may be on the same line as its body.
use super::*;

pub(super) fn read(s: &str) -> Result<Document, String> {
    let boxes = Regex::new(r"\[(?:<([\w-]+)>\s*)?([\w .-]+)(?:\|([^\[\]]*))?\]").unwrap();
    let arrow = Regex::new(r"^(?:(.+?)\s+)?([<:+o]*-+[>:o+]*)(?:\s+(.+))?$").unwrap();
    let mut doc = Document {
        end: s.len(),
        ..Default::default()
    };
    for (text, at, range) in statements(s) {
        if text.starts_with('#') || text.starts_with("//") {
            continue;
        }
        let mut previous = None;
        for c in boxes.captures_iter(text) {
            let full = source(at, c.get(0).unwrap());
            let id = trimmed(s, source(at, c.get(2).unwrap()));
            let i = doc.bind(&s[id.clone()], id);
            let group = &mut doc.groups[i];
            if matches!(group.insertion, Insertion::Implicit) || c.get(3).is_some() {
                group.header = full.clone();
                group.insertion = Insertion::Bracket(full.end - 1);
                group.declaration = owned_line(s, &full);
            }
            if let Some(tag) = c.get(1) {
                group.description = format!("«{}»", tag.as_str());
            }
            if let Some(fields) = c.get(3) {
                members(group, s, source(at, fields));
            }
            if let Some((j, start)) = previous
                && let Some(link) =
                    relation(s, &arrow, range.clone(), [j, i], [start, full.clone()])
            {
                doc.links.push(link);
            }
            previous = Some((i, full));
            doc.check_limits()?;
        }
    }
    Ok(doc)
}

fn relation(
    s: &str,
    arrow: &Regex,
    span: Range<usize>,
    [left, right]: [usize; 2],
    [a, b]: [Range<usize>; 2],
) -> Option<Link> {
    let gap = trimmed(s, a.end..b.start);
    let parts = arrow.captures(&s[gap.clone()])?;
    let mut link = Link::new(
        left,
        right,
        s,
        span.clone(),
        source(gap.start, parts.get(2)?),
    );
    for (side, k) in [1, 3].into_iter().enumerate() {
        if let Some(phrase) = parts.get(k) {
            link.values[side] = phrase.as_str().into();
            link.numbers[side] = Some(source(gap.start, phrase));
        }
    }
    link.remove = Some(a.end..b.start);
    for (slot, range) in link.targets.iter_mut().zip([a, b]) {
        if !s[range.clone()].contains(['|', '<']) {
            *slot = Some(range.start + 1..range.end - 1);
        }
    }
    Some(link)
}

fn members(g: &mut Group, s: &str, span: Range<usize>) {
    let mut offset = span.start;
    for part in s[span].split([';', '|']) {
        let end = offset + part.len();
        if !part.trim().is_empty() {
            let token = trimmed(s, offset..end);
            let remove = if s[end..].starts_with(';') {
                offset..end + 1
            } else if s[..offset].ends_with(';') || s[end..].starts_with(']') {
                offset - 1..end
            } else {
                offset..end
            };
            g.fields.push(Member::uml(Nomnoml, s, token, Some(remove)));
        }
        offset = end + 1;
    }
}

/// A new property belongs before the operations compartment. An extra
/// operation joins the existing compartment using its own separator.
pub(in super::super) fn insert(
    s: &str,
    group: &Group,
    end: usize,
    method: bool,
    text: &str,
) -> String {
    let body = &s[group.header.start..end];
    let mut slots = body
        .match_indices('|')
        .map(|(at, _)| group.header.start + at);
    let fields = slots.next();
    let methods = slots.next();
    let (at, sep) = match (fields, methods, method) {
        (None, ..) => (end, "|"),
        (Some(_), None, true) if !group.fields.iter().any(Member::is_method) => (end, "|"),
        (_, Some(at), false) => (at, ";"),
        _ => (end, ";"),
    };
    let sep = if s[..at].ends_with('|') { "" } else { sep };
    replace(s, at..at, &format!("{sep}{}", text.trim()))
}
