//! PlantUML class declarations are independently addressable even when a
//! display name, alias, stereotype or multiplicity surrounds the identifier.
use super::*;
use regex::{Captures, Match};

mod nomnoml;
pub(super) use nomnoml::insert as insert_nomnoml;

pub(super) fn declaration(line: &str) -> bool {
    let text = line.trim_start();
    [
        "class ",
        "abstract ",
        "enum ",
        "interface ",
        "object ",
        "entity ",
        "annotation ",
    ]
    .iter()
    .any(|p| text.starts_with(p))
}

fn source(at: usize, m: Match<'_>) -> Range<usize> {
    at + m.start()..at + m.end()
}

impl Document {
    fn bind(&mut self, key: &str, span: Range<usize>) -> usize {
        let i = self.index(key).unwrap_or_else(|| {
            let mut g = Group::new(key, span.clone());
            g.insertion = Insertion::Implicit;
            self.groups.push(g);
            self.groups.len() - 1
        });
        self.groups[i].references.push(span);
        i
    }

    fn plant_header(&mut self, s: &str, c: Captures<'_>, at: usize) -> Option<usize> {
        let key = c.get(3)?;
        let id = source(at, key);
        let index = self.bind(key.as_str(), id.clone());
        let g = &mut self.groups[index];
        g.header = id;
        g.description = c[1].to_owned();
        if let Some(label) = c.get(2).or_else(|| c.get(4)) {
            g.alias = Some(source(at, label));
            g.name = label.as_str().into();
            g.description = format!("{} · {}", g.description, g.key);
        }
        let active = c.get(7).is_some();
        let end = at + c.get(0)?.end();
        g.declaration = owned_line(s, &(at..end));
        g.insertion = if active {
            Insertion::Locked
        } else {
            Insertion::Body(end)
        };
        if let Some(parent) = c.get(6) {
            let token = source(at, parent);
            let parent = self.bind(parent.as_str(), token.clone());
            let mut link = Link::new(index, parent, s, at..end, source(at, c.get(5)?));
            link.style = if &c[5] == "implements" {
                "..|>"
            } else {
                "--|>"
            }
            .into();
            link.token = None;
            link.targets[1] = Some(token);
            self.links.push(link);
        }
        active.then_some(index)
    }

    fn plant_link(&mut self, s: &str, c: Captures<'_>, at: usize, span: Range<usize>) {
        let mut port = |k| {
            let m = c.get(k).unwrap();
            let range = source(at, m);
            (self.bind(m.as_str(), range.clone()), Some(range))
        };
        let (left, a) = port(1);
        let (right, b) = port(5);
        let op = source(at, c.get(3).unwrap());
        let mut link = Link::new(left, right, s, span.clone(), op);
        link.targets = [a, b];
        for (side, k) in [2, 4].into_iter().enumerate() {
            if let Some(number) = c.get(k) {
                let text = source(at, number);
                link.values[side] = number.as_str().into();
                link.numbers[side] = Some(text.start - 1..text.end + 1);
            }
        }
        let end = at + c.get(0).unwrap().end();
        link.caption = Some(c.get(6).map_or(end..end, |label| {
            link.label = label.as_str().into();
            source(at, label)
        }));
        link.remove = owned_line(s, &span);
        self.links.push(link);
    }
}

struct Rules {
    declaration: Regex,
    relation: Regex,
    extension: Regex,
    reference: Regex,
}

impl Rules {
    fn new() -> Self {
        let declaration = r#"^(abstract(?:\s+class)?|class|interface|enum|object|entity|annotation)\s+(?:"([^"]+)"\s+as\s+)?([\w.-]+)(?:\s+as\s+"([^"]+)")?(?:\s*<[^{}]*>)?(?:\s+(extends|implements)\s+([\w.-]+))?(?:\s+#[\w-]+)?\s*(\{)?$"#;
        let relation = r#"^([\w.]+)\s*(?:"([^"]*)"\s*)?([<|*o+^]?[|]?[-.]+(?:(?:up|down|left|right)[-.]+)?[|]?[>|*o+^]?)\s*(?:"([^"]*)"\s*)?([\w.]+)(?:\s*:\s*(.+))?$"#;
        let extension = r"^([\w.-]+)\s*:\s*(.+)$";
        let reference = r"(?i)^(?:note\s+(?:left|right|top|bottom)\s+of|hide|show|remove|restore|url\s+of)\s+([\w.-]+)(?:::(\w+))?";
        Self {
            declaration: Regex::new(declaration).unwrap(),
            relation: Regex::new(relation).unwrap(),
            extension: Regex::new(extension).unwrap(),
            reference: Regex::new(reference).unwrap(),
        }
    }

    fn statement(
        &self,
        doc: &mut Document,
        s: &str,
        text: &str,
        at: usize,
        span: Range<usize>,
    ) -> Option<usize> {
        if let Some(c) = self.declaration.captures(text) {
            doc.plant_header(s, c, at)
        } else {
            if let Some(c) = self.relation.captures(text) {
                doc.plant_link(s, c, at, span);
            } else if let Some(c) = self.extension.captures(text) {
                let i = doc.bind(&c[1], source(at, c.get(1)?));
                let token = source(at, c.get(2)?);
                doc.groups[i]
                    .fields
                    .push(Member::uml(Plant, s, token, owned_line(s, &span)));
            } else if declaration(text) {
                doc.warning = Some(
                    "Use Source for additional class declarations with custom notation.".into(),
                );
            }
            None
        }
    }
}

pub(super) fn read(language: Language, s: &str) -> Result<Document, String> {
    if language == Nomnoml {
        return nomnoml::read(s);
    }
    let end = s.rfind("@enduml").ok_or("Unclosed PlantUML drawing.")?;
    let rules = Rules::new();
    let mut doc = Document {
        end,
        ..Default::default()
    };
    let mut active: Option<usize> = None;
    let mut ignored = None;
    let mut uses = vec![];
    for (raw, at, span) in statements(&s[..end]) {
        if ignored.is_none()
            && active.is_none()
            && let Some(parts) = rules.reference.captures(raw)
        {
            uses.push((
                source(at, parts.get(1).unwrap()),
                parts.get(2).map(|m| source(at, m)),
            ));
        }
        let text = content(raw);
        if skip(text, &mut ignored) {
            continue;
        }
        if let Some(index) = active {
            let group = &mut doc.groups[index];
            if group.plant_line(s, text, at, span)? {
                active = None;
            }
        } else {
            active = rules.statement(&mut doc, s, text, at, at..at + text.len());
        }
        doc.check_limits()?;
    }
    if active.is_some() {
        return Err("Close the declaration with a brace to resume editing.".into());
    }
    for (class, member) in uses {
        if let Some(index) = doc.index(&s[class.clone()]) {
            doc.groups[index].reference_note(s, class, member);
        }
    }
    Ok(doc)
}

impl Group {
    /// Return true at the closing brace. Keep a move or removal local to
    /// complete statements so an end-of-line comment stays in its place.
    fn plant_line(
        &mut self,
        s: &str,
        text: &str,
        at: usize,
        span: Range<usize>,
    ) -> Result<bool, String> {
        if text == "}" {
            self.insertion = Insertion::Block(span.start);
            self.declaration = self
                .declaration
                .take()
                .and_then(|r| owned_line(s, &(r.start..at + 1)));
            return Ok(true);
        }
        if text.ends_with('{') {
            return Err("Nested class bodies need Source editing.".into());
        }
        if !["--", "..", "==", "__"].iter().any(|p| text.starts_with(p)) {
            let member = at..at + text.len();
            self.fields.push(Member::uml(
                Plant,
                s,
                member.clone(),
                owned_line(s, &member),
            ));
        }
        Ok(false)
    }

    fn reference_note(&mut self, s: &str, class: Range<usize>, member: Option<Range<usize>>) {
        self.references.push(class);
        if let Some(token) = member {
            for field in self
                .fields
                .iter_mut()
                .filter(|m| m.name == s[token.clone()])
            {
                field.references.push(token.clone());
            }
        }
    }
}

fn content(raw: &str) -> &str {
    let mut quoted = false;
    for (at, ch) in raw.char_indices() {
        if ch == '"' {
            quoted = !quoted;
        } else if ch == '\'' && !quoted && raw[..at].ends_with(char::is_whitespace) {
            return raw[..at].trim_end();
        }
    }
    raw
}

fn skip(text: &str, until: &mut Option<&'static str>) -> bool {
    if let Some(end) = *until {
        if text.ends_with(end) {
            *until = None;
        }
        return true;
    }
    if text.starts_with("/'") {
        if !text.ends_with("'/") {
            *until = Some("'/");
        }
        return true;
    }
    if text.starts_with("note ") {
        if text.ends_with('{') {
            *until = Some("}");
        } else if !text.replace("::", "").contains(':') && !text.contains('"') {
            *until = Some("end note");
        }
        return true;
    }
    text.is_empty() || text.starts_with(['\'', '@', '!'])
}
