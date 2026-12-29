//! Bind source tokens to the same semantic entities as the Mermaid renderer.
//! Declaration order can differ from relationship order. An implicit endpoint
//! may acquire a body, a display alias or an annotation much later.
use super::*;
use clip_diagrams::diagram::mermaid_source::Model;
use little_clip_core::diagram::mermaid::capture;

const AMBIGUOUS: &str = "Use Source for ambiguous or overlapping Mermaid declarations.";
type ResultOf<T> = Result<T, &'static str>;

struct Token {
    name: String,
    detail: String,
    span: Range<usize>,
    value: Range<usize>,
}

impl Token {
    fn endpoint(&self) -> bool {
        matches!(
            self.detail.as_str(),
            "class relation target" | "er implicit entity" | "er relationship entity"
        )
    }
}

pub(super) fn read(lang: Language, s: &str) -> Result<Document, String> {
    let family = if lang == Er { "er" } else { "classDiagram" };
    let (model, facts) = capture(s, family)?;
    let (mut doc, expected) = skeleton(s, model)?;
    let mut tokens = facts
        .symbols
        .into_iter()
        .map(|f| Token {
            name: f.name,
            detail: f.detail.unwrap_or_default(),
            span: f.span.start..f.span.end,
            value: f.selection.start..f.selection.end,
        })
        .collect::<Vec<_>>();
    tokens.sort_by_key(|t| t.span.start);
    declarations(&mut doc, s, &tokens)?;
    relationships(&mut doc, s, &tokens)?;
    if doc.links.len() != expected || doc.groups.iter().any(|g| g.references.is_empty()) {
        return Err(AMBIGUOUS.into());
    }
    Ok(doc)
}

fn declarations(doc: &mut Document, s: &str, tokens: &[Token]) -> ResultOf<()> {
    let mut owner = None;
    for (i, t) in tokens.iter().enumerate() {
        match t.detail.as_str() {
            "class" | "er entity" => owner = Some(declare(doc, s, &tokens[i..])?),
            "class member owner" => owner = Some(record(doc, t)?),
            "class member" => {
                let g = &mut doc.groups[owner.ok_or(AMBIGUOUS)?];
                if !t.name.starts_with("<<") {
                    g.fields.push(class_member(s, tokens, i));
                }
            }
            "er attribute type" => {
                let group = &mut doc.groups[owner.ok_or(AMBIGUOUS)?];
                group.fields.push(attribute(s, &tokens[i..])?);
            }
            _ if t.endpoint() || t.detail.ends_with(" target") => {
                record(doc, t)?;
            }
            _ => (),
        }
    }
    Ok(())
}

fn class_member(s: &str, tokens: &[Token], i: usize) -> Member {
    let member = &tokens[i];
    let start = i
        .checked_sub(1)
        .and_then(|j| tokens.get(j))
        .filter(|v| v.detail == "class member owner")
        .map_or(member.span.start, |owner| owner.span.start);
    let removal = owned_line(s, &(start..member.span.end));
    Member::uml(Classes, s, member.value.clone(), removal)
}

fn skeleton(s: &str, model: Model) -> ResultOf<(Document, usize)> {
    let mut doc = Document {
        end: s.len(),
        ..Default::default()
    };
    let (expected, direction) = match model {
        Model::Class(model) => {
            for (key, class) in &model.classes {
                let mut group = implicit(key, &class.label);
                let mut notes = class
                    .annotations
                    .iter()
                    .map(|a| format!("«{a}»"))
                    .collect::<Vec<_>>();
                notes.extend(class.parent.iter().cloned());
                if !class.type_param.is_empty() {
                    notes.push(format!("<{}>", class.type_param));
                }
                group.description = notes.join(" · ");
                doc.groups.push(group);
            }
            (model.relations.len(), model.direction.clone())
        }
        Model::Er(model) => {
            for (key, entity) in &model.entities {
                doc.groups.push(implicit(key, &entity.alias));
            }
            (model.relationships.len(), model.direction.clone())
        }
        _ => return Err(AMBIGUOUS),
    };
    if doc.groups.len() > MAX_CARDS || expected > MAX_LINKS {
        return Err(LIMIT);
    }
    let (_, header) = mermaid_header(s).ok_or(AMBIGUOUS)?;
    for (text, at, _) in statements(s).filter(|(_, at, _)| *at >= header.end) {
        if let Some(dir) = text.strip_prefix("direction")
            && dir.trim() == direction
        {
            let end = at + text.len();
            doc.direction = Some(end - direction.len()..end);
            doc.vertical = matches!(direction.as_str(), "TB" | "BT" | "TD");
            doc.reverse = matches!(direction.as_str(), "BT" | "RL");
            break;
        }
    }
    Ok((doc, expected))
}

fn implicit(key: &str, name: &str) -> Group {
    let mut g = Group::new(key, 0..0);
    if !name.is_empty() {
        g.name = name.to_owned();
    }
    g.insertion = Insertion::Implicit;
    g
}

fn record(doc: &mut Document, t: &Token) -> ResultOf<usize> {
    let i = doc.index(&t.name).ok_or(AMBIGUOUS)?;
    doc.groups[i].references.push(t.value.clone());
    Ok(i)
}

fn declare(doc: &mut Document, s: &str, tokens: &[Token]) -> ResultOf<usize> {
    let t = &tokens[0];
    let index = record(doc, t)?;
    let g = &mut doc.groups[index];
    g.header = t.span.clone();
    let mut last = t.span.end;
    let tail = if let Some(alias) = tokens
        .get(1)
        .filter(|v| matches!(v.detail.as_str(), "er entity alias" | "class display label"))
    {
        g.alias = Some(alias.value.clone());
        let end = skip(s, alias.span.end);
        last = end + usize::from(s[end..].starts_with(']'));
        &tokens[2..]
    } else {
        &tokens[1..]
    };
    let prefix = line(s, &t.span).start;
    let open = skip(s, last);
    if s[open..].starts_with('{') {
        let stop = tail
            .iter()
            .take_while(|v| v.detail == "class member" || v.detail.starts_with("er attribute"))
            .last()
            .map_or(open + 1, |v| v.span.end);
        let close = skip(s, stop);
        g.insertion = if s[close..].starts_with('}') {
            last = close + 1;
            Insertion::Block(slot(s, close))
        } else {
            Insertion::Locked
        };
    } else if matches!(g.insertion, Insertion::Implicit) {
        g.insertion = Insertion::Body(last);
    }
    if matches!(s[prefix..t.span.start].trim(), "" | "class") {
        g.declaration = owned_line(s, &(prefix..last));
    }
    Ok(index)
}

/// Skip only whitespace and Mermaid comments. Never look for a brace
/// inside a quoted label or a neighboring declaration.
fn skip(s: &str, mut at: usize) -> usize {
    loop {
        at = s.len() - s[at..].trim_start().len();
        if !s[at..].starts_with("%%") {
            return at;
        }
        at = s[at..].find('\n').map_or(s.len(), |n| at + n + 1);
    }
}

fn attribute(s: &str, tokens: &[Token]) -> ResultOf<Member> {
    let ty = &tokens[0];
    let name = tokens
        .get(1)
        .filter(|v| v.detail == "er attribute")
        .ok_or(AMBIGUOUS)?;
    let mut end = name.span.end;
    let mut flags = Flags::default();
    let mut keys = None;
    let mut note = None;
    for v in &tokens[2..] {
        match v.detail.as_str() {
            "er attribute key" => {
                let span = keys.get_or_insert(v.span.clone());
                span.end = v.span.end;
                flags.read(&v.name);
            }
            "er attribute comment" => note = Some(v.value.clone()),
            _ => break,
        }
        end = v.span.end;
    }
    let span = ty.span.start..end;
    Ok(Member {
        name: name.name.clone(),
        kind: ty.name.clone(),
        badges: flags.badges(),
        identifier: Some(name.value.clone()),
        typed: Some(ty.value.clone()),
        flags,
        options: Options::Er { keys, note },
        remove: owned_line(s, &span),
        source: span,
        ..Default::default()
    })
}
fn relationships(doc: &mut Document, s: &str, tokens: &[Token]) -> ResultOf<()> {
    let mut left = None;
    for (index, v) in tokens.iter().enumerate() {
        if !v.endpoint() {
            continue;
        }
        if let Some(first) = left.take() {
            let label = tokens.get(index + 1).filter(|n| {
                matches!(
                    n.detail.as_str(),
                    "class relation label" | "er relationship role"
                )
            });
            let link = relation(doc, s, &tokens[first..=index], label)?;
            doc.links.push(link);
        } else {
            left = Some(index);
        }
    }
    if left.is_some() {
        return Err(AMBIGUOUS);
    }
    for g in &mut doc.groups {
        if g.header.is_empty()
            && let Some(first) = g.references.first()
        {
            g.header = first.clone();
        }
    }
    Ok(())
}

fn relation(doc: &Document, s: &str, tokens: &[Token], label: Option<&Token>) -> ResultOf<Link> {
    let a = &tokens[0];
    let b = tokens.last().ok_or(AMBIGUOUS)?;
    let left = doc.index(&a.name).ok_or(AMBIGUOUS)?;
    let right = doc.index(&b.name).ok_or(AMBIGUOUS)?;
    let end = label.map_or(b.span.end, |v| v.span.end);
    let span = a.span.start..end;
    let mut op = a.span.end..b.span.start;
    let mut numbers = [None, None];
    let mut values = [String::new(), String::new()];
    for v in &tokens[1..tokens.len() - 1] {
        if v.detail != "class relation multiplicity" {
            return Err(AMBIGUOUS);
        }
        let side = if s[op.start..v.span.start].trim().is_empty() {
            op.start = v.span.end;
            0
        } else {
            op.end = v.span.start;
            1
        };
        numbers[side] = Some(v.span.clone());
        values[side] = v.name.clone();
    }
    let op = trimmed(s, op);
    if op.is_empty() || s[op.clone()].contains('\n') {
        return Err(AMBIGUOUS);
    }
    let mut link = Link::new(left, right, s, span.clone(), op);
    link.remove = owned_line(s, &span);
    link.targets = [Some(a.span.clone()), Some(b.span.clone())];
    link.numbers = numbers;
    link.values = values;
    if let Some(label) = label {
        link.label = label.name.clone();
        link.caption = Some(if label.detail == "er relationship role" {
            label.span.clone()
        } else {
            label.value.clone()
        });
    } else {
        link.caption = Some(end..end);
    }
    Ok(link)
}
