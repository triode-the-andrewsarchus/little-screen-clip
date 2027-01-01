use super::{Field, Format, Summary, diagram, graph};
use std::collections::HashSet;

pub(super) fn block_family(format: Format) -> &'static str {
    match format {
        Format::Nwdiag => "Network",
        Format::Actdiag => "Activity",
        Format::Blockdiag => "Block",
        Format::Rackdiag => "Rack",
        _ => "Packet",
    }
}
pub(super) fn inspect(format: Format, source: &str, out: &mut Summary) {
    match format {
        Format::Graphviz => dot(source, out),
        Format::Blockdiag
        | Format::Seqdiag
        | Format::Actdiag
        | Format::Packetdiag
        | Format::Nwdiag
        | Format::Rackdiag => blocks(format, source, out),
        Format::D2 => d2(source, out),
        Format::Vega | Format::VegaLite => chart(source, out),
        Format::Plantuml => plant(source, out),
        Format::Structurizr => architecture(source, out),
        _ => {}
    }
}

fn chart(source: &str, out: &mut Summary) {
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(source) else {
        return;
    };
    if let Some(mark) = doc["mark"]
        .as_str()
        .or_else(|| doc["mark"]["type"].as_str())
    {
        out.text(Field::DiagramFamily, format!("{mark} chart"));
    }
    if let Some(marks) = doc["marks"].as_array().or_else(|| doc["layer"].as_array()) {
        out.number(Field::Elements, marks.len());
    }
}

fn dot(source: &str, out: &mut Summary) {
    use clip_diagrams::diagram::graphviz_source::{Lexer, TokenKind::*};
    let Ok(tokens) = Lexer::new(source).tokenize_all() else {
        return;
    };
    let mut ids = HashSet::new();
    let (mut links, mut groups, mut attrs) = (0usize, 0usize, 0usize);
    for (i, token) in tokens.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| &tokens[j].kind);
        let next = tokens.get(i + 1).map(|t| &t.kind);
        match &token.kind {
            Ident(id) if id.eq_ignore_ascii_case("rankdir") && matches!(next, Some(Equals)) => {
                if let Some(Ident(dir) | Quoted(dir)) = tokens.get(i + 2).map(|t| &t.kind) {
                    out.text(Field::LayoutDirection, dir);
                }
            }
            LBracket => attrs += 1,
            RBracket => attrs = attrs.saturating_sub(1),
            _ if attrs > 0 => {}
            Subgraph => groups += 1,
            Arrow | DashDash => links += 1,
            Ident(id) | Quoted(id)
                if !matches!(prev, Some(Equals | Colon | Graph | Digraph | Subgraph))
                    && !matches!(next, Some(Equals)) =>
            {
                ids.insert(id.as_ref());
            }
            _ => {}
        }
    }
    graph(out, ids.len(), links);
    out.number(Field::Subgraphs, groups);
}

fn blocks(format: Format, s: &str, out: &mut Summary) {
    use diagram::blocks::Document;
    let Ok(doc) = Document::read(s) else { return };
    out.number(Field::Subgraphs, doc.sections.len().saturating_sub(1));
    if let Some(range) = doc.property(s, 0, "orientation") {
        out.text(Field::LayoutDirection, diagram::blocks::value(s, range));
    }
    if !matches!(
        format,
        Format::Blockdiag | Format::Seqdiag | Format::Actdiag
    ) {
        return;
    }
    let mut nodes = HashSet::new();
    let mut links = 0;
    for entry in doc.entries.iter().filter(|e| e.assignment(s).is_none()) {
        if matches!(entry.term(s, 0), Some("class" | "group" | "default")) {
            continue;
        }
        let mut from = 0;
        let mut to = 0;
        for part in &entry.terms {
            match &s[part.clone()] {
                "->" | "<-" | "<->" | "--" | "-->" | "<--" | "<-->" | "-->>" | ">>" => {
                    links += from * to;
                    from = to;
                    to = 0;
                }
                "," => {}
                ":" => break,
                id => {
                    nodes.insert(id.trim_matches('"'));
                    to += 1;
                }
            }
        }
        links += from * to;
    }
    if format == Format::Seqdiag {
        out.number(Field::Participants, nodes.len());
    }
    graph(out, nodes.len(), links);
}

fn d2(s: &str, out: &mut Summary) {
    let Ok(model) = clip_diagrams::diagram::d2_source::capture(s) else {
        return;
    };
    if model.omitted != 0 {
        return;
    }
    let mut pending: Vec<_> = model.statements.iter().map(|s| (s, 0usize)).collect();
    let mut names = HashSet::new();
    let (mut links, mut groups) = (0, 0);
    while let Some((item, scope)) = pending.pop() {
        if item.path.first().is_some_and(|p| p.name == "direction")
            && let Some(dir) = &item.value
        {
            out.text(Field::LayoutDirection, &dir.text);
        }
        links += item.edges.len();
        for parts in
            std::iter::once(&item.path).chain(item.edges.iter().flat_map(|e| [&e.left, &e.right]))
        {
            if let Some(p) = parts.first().filter(|p| !p.reserved) {
                names.insert((scope, p.name.as_str()));
            }
        }
        if item.path.first().is_some_and(|p| !p.reserved)
            && item
                .children
                .iter()
                .any(|s| !s.edges.is_empty() || s.path.first().is_some_and(|p| !p.reserved))
        {
            groups += 1;
            pending.extend(item.children.iter().map(|c| (c, item.span.start + 1)));
        }
    }
    graph(out, names.len(), links);
    out.number(Field::Subgraphs, groups);
}

fn architecture(s: &str, out: &mut Summary) {
    let Ok(m) = clip_diagrams::diagram::structurizr_source::capture(s) else {
        return;
    };
    let mut nodes = 0;
    let mut links = 0;
    for row in m.rows {
        let line = &s[row.head];
        if line.contains("->") {
            links += 1;
        } else if line.split_whitespace().any(|w| {
            matches!(
                w,
                "person"
                    | "softwareSystem"
                    | "container"
                    | "component"
                    | "deploymentNode"
                    | "infrastructureNode"
            )
        }) {
            nodes += 1;
        }
    }
    graph(out, nodes, links);
}

fn plant(s: &str, out: &mut Summary) {
    let mut participants = HashSet::new();
    let mut classes = 0;
    let mut sequence = false;
    for line in s
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('\''))
    {
        let mut words = line.split_whitespace();
        sequence |= line.starts_with("participant ") || line.starts_with("autonumber");
        match words.next() {
            Some(
                "participant" | "actor" | "boundary" | "control" | "entity" | "database" | "queue"
                | "collections",
            ) => {
                if let Some(name) = words.next() {
                    participants.insert(name);
                }
            }
            Some("class" | "abstract" | "interface" | "enum") => classes += 1,
            Some("left") if line.starts_with("left to right direction") => {
                out.text(Field::LayoutDirection, "LR")
            }
            _ => {}
        }
    }
    if classes > 0 {
        out.text(Field::DiagramFamily, "Class");
        out.number(Field::Nodes, classes);
    } else if sequence && !participants.is_empty() {
        out.text(Field::DiagramFamily, "Sequence");
        out.number(Field::Participants, participants.len());
    }
}
