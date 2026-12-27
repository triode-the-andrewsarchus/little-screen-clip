//! Read common independent UML and Mermaid statements. A relationship may
//! create a class implicitly and its explicit declaration may come later.
use super::*;
use regex::Captures;

pub(super) fn declaration(line: &str) -> bool {
    let text = line.trim_start();
    [
        "class ",
        "abstract class ",
        "enum ",
        "interface ",
        "object ",
        "entity ",
        "annotation ",
    ]
    .iter()
    .any(|p| text.starts_with(p))
}

struct Rules {
    header: Regex,
    relation: Regex,
    extension: Regex,
    attribute: Regex,
    language: Language,
}
impl Rules {
    fn new(language: Language) -> Self {
        let (header, relation) = if language == Er {
            (
                r#"^([A-Za-z_][\w-]*)(?:\s*\[.*\])?\s*(\{)?$"#,
                r#"^([\w-]+?)\s+([|o}][|o}](?:--|\.\.)[|o{][|o{])\s+([\w-]+)\s*:\s*(.*)$"#,
            )
        } else {
            (
                r#"^(?:abstract\s+)?(?:class|interface|enum|object|entity|annotation)\s+([\w.-]+)(?:\s*<<.*?>>)?\s*(\{)?$"#,
                r#"^([\w.]+)\s*(?:"[^"]*"\s*)?([<|*o]?[|]?(?:--|\.\.)[|]?[>|*o]?)\s*(?:"[^"]*"\s*)?([\w.]+)(?:\s*:\s*(.+))?$"#,
            )
        };
        Self{
            header:Regex::new(header).unwrap(),relation:Regex::new(relation).unwrap(),
            extension:Regex::new(r"^([\w.-]+)\s*:\s*(.+)$").unwrap(),
            attribute:Regex::new(r#"^([\w().\[\]-]+)\s+([\w*-]+)(?:\s+((?:PK|FK|UK)(?:,\s*(?:PK|FK|UK))*))?(?:\s+"[^"]*")?$"#).unwrap(),
            language
        }
    }
    fn attribute(&self, s: &str, range: Range<usize>, at: usize) -> Option<Member> {
        let value = s[range.clone()].trim();
        if self.language != Er {
            return Some(member(value, range, at));
        }
        let c = self.attribute.captures(value)?;
        let kind = c.get(1)?;
        Some(Member {
            name: c[2].into(),
            identifier: c.get(2).map(|m| at + m.start()..at + m.end()),
            kind: kind.as_str().into(),
            badges: c.get(3).map_or("", |v| v.as_str()).into(),
            source: range.clone(),
            typed: Some(at + kind.start()..at + kind.end()),
            remove: Some(range),
            ..Default::default()
        })
    }
}
fn member(value: &str, range: Range<usize>, at: usize) -> Member {
    // A simple property or operation can be renamed without rebuilding
    // splats, visibility, parameter types, return types or inline comments.
    let lead = value
        .split(['(', ':'])
        .next()
        .unwrap_or_default()
        .trim_end();
    let word = lead
        .split_whitespace()
        .next_back()
        .unwrap_or_default()
        .trim_start_matches(['+', '-', '#', '~']);
    let end = at + lead.len();
    let identifier = simple_identifier(word).then_some(end - word.len()..end);

    let mut result = Member {
        name: value.into(),
        identifier,
        source: range.clone(),
        remove: Some(range),
        ..Default::default()
    };
    if !value.contains('(')
        && let Some((name, kind)) = value.split_once(':')
    {
        result.name = name.trim().into();
        result.kind = kind.trim().into();
    }
    result
}

impl Document {
    fn get_or_add(&mut self, key: &str, span: Range<usize>) -> usize {
        if let Some(i) = self.index(key) {
            return i;
        }
        let mut g = Group::new(key, span);
        g.insertion = Insertion::Implicit;
        self.groups.push(g);
        self.groups.len() - 1
    }

    fn declare(
        &mut self,
        s: &str,
        c: Captures<'_>,
        at: usize,
        range: Range<usize>,
    ) -> Result<Option<usize>, String> {
        let name = c.get(1).unwrap();
        let header = at + name.start()..at + name.end();
        let i = self.get_or_add(name.as_str(), header.clone());
        let group = &mut self.groups[i];
        group.header = header;
        if c.get(2).is_some() {
            group.insertion = Insertion::Locked;
            Ok(Some(i))
        } else {
            if matches!(group.insertion, Insertion::Implicit) {
                group.insertion = Insertion::Body(range.start + s[range].trim_end().len());
            }
            Ok(None)
        }
    }

    fn relation(&mut self, s: &str, c: Captures<'_>, at: usize, range: Range<usize>) {
        let token = |m: regex::Match<'_>| at + m.start()..at + m.end();
        let from = self.get_or_add(&c[1], token(c.get(1).unwrap()));
        let to = self.get_or_add(&c[3], token(c.get(3).unwrap()));
        let mut link = Link::new(from, to, s, range.clone(), token(c.get(2).unwrap()));
        if let Some(name) = c.get(4) {
            link.label = name.as_str().trim_matches('"').into();
            link.caption = Some(token(name));
        } else {
            let end = range.start + s[range.clone()].trim_end().len();
            link.caption = Some(end..end);
        }
        link.remove = Some(range);
        self.links.push(link);
    }
}

pub(super) fn read(language: Language, s: &str) -> Result<Document, String> {
    if language == Nomnoml {
        return boxes(s);
    }
    let end = if language == Plant {
        s.rfind("@enduml").ok_or("Unclosed PlantUML drawing.")?
    } else {
        s.len()
    };
    let rules = Rules::new(language);
    let mut doc = Document {
        end,
        ..Default::default()
    };
    let mut active: Option<usize> = None;
    for (text, at, range) in statements(&s[..end]) {
        if ignored(text) {
            continue;
        }
        if let Some(i) = active {
            if text == "}" {
                doc.groups[i].insertion = Insertion::Block(range.start);
                active = None;
            } else if text.ends_with('{') {
                return Err("Nested class bodies need Source editing.".into());
            } else if let Some(field) = rules.attribute(s, range, at) {
                doc.groups[i].fields.push(field);
            }
        } else {
            active = statement(&mut doc, &rules, s, text, at, range)?;
        }
        if doc.groups.len() > 64 || doc.links.len() > 256 {
            return Err("This structure exceeds the canvas limit.".into());
        }
    }
    if active.is_some() {
        return Err("Close the declaration with a brace to resume editing.".into());
    }
    if doc.groups.is_empty() {
        doc.warning = Some("No simple declarations yet. Add one above or review Source.".into());
    }
    Ok(doc)
}

fn ignored(text: &str) -> bool {
    text.is_empty()
        || text.starts_with("%%")
        || text.starts_with('\'')
        || text.starts_with('@')
        || matches!(text, "classDiagram" | "classDiagram-v2" | "erDiagram")
}

fn statement(
    doc: &mut Document,
    rules: &Rules,
    s: &str,
    text: &str,
    at: usize,
    range: Range<usize>,
) -> Result<Option<usize>, String> {
    if let Some(c) = rules.header.captures(text) {
        return doc.declare(s, c, at, range);
    }
    if let Some(c) = rules.relation.captures(text) {
        doc.relation(s, c, at, range);
    } else if rules.language == Classes
        && let Some(c) = rules.extension.captures(text)
    {
        let i = doc.get_or_add(&c[1], range.clone());
        let token = c.get(2).unwrap();
        doc.groups[i]
            .fields
            .push(member(token.as_str(), range, at + token.start()));
    }
    Ok(None)
}

fn boxes(s: &str) -> Result<Document, String> {
    let pattern = Regex::new(r"\[(?:<[\w-]+>\s*)?([\w .-]+)(?:\|([^\[\]]*))?\]").unwrap();
    let arrow = Regex::new(r"^[<:+o]*-+[>:o+]*$").unwrap();
    let mut doc = Document {
        end: s.len(),
        ..Default::default()
    };
    for (text, at, range) in statements(s) {
        if text.starts_with('#') || text.starts_with("//") {
            continue;
        }
        let mut previous = None;
        for c in pattern.captures_iter(text) {
            let full = c.get(0).unwrap();
            let span = at + full.start()..at + full.end();
            let i = doc.get_or_add(c[1].trim(), span.clone());
            compartment(&mut doc.groups[i], s, span.clone(), at, &c);
            if let Some((j, end)) = previous {
                let token = trimmed(s, end..span.start);
                if arrow.is_match(&s[token.clone()]) {
                    let mut link = Link::new(j, i, s, range.clone(), token);
                    if text.matches('[').count() == 2 && !text.contains('|') {
                        link.remove = Some(range.clone());
                    }
                    doc.links.push(link);
                }
            }
            previous = Some((i, span.end));
            if doc.groups.len() > 64 || doc.links.len() > 256 {
                return Err("This class drawing is too large.".into());
            }
        }
    }
    Ok(doc)
}

fn compartment(g: &mut Group, s: &str, span: Range<usize>, at: usize, c: &Captures<'_>) {
    if matches!(g.insertion, Insertion::Implicit) || c.get(2).is_some() {
        g.header = span.clone();
        g.insertion = Insertion::Bracket(span.end - 1);
    }
    if let Some(compartment) = c.get(2) {
        let mut start = at + compartment.start();
        for value in compartment.as_str().split([';', '|']) {
            let end = start + value.len();
            if !value.trim().is_empty() {
                let token = trimmed(s, start..end);
                let mut row = member(value.trim(), token.clone(), token.start);
                row.remove = None;
                g.fields.push(row);
            }
            start = end + 1;
        }
    }
}
