//! Match the compiler's semantic SVG groups, never a rectangle guessed
//! from text metrics. Skip ambiguous expansions rather than claiming a hit.
use super::{Kind, PREFIX, Scene, Span};
use roxmltree::Node;
use std::{collections::BTreeMap, fmt::Write};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Node(String),
    Anonymous(String, String),
    Link(String, String),
}

type Table<T> = BTreeMap<Key, Vec<T>>;

fn expected<'a>(source: &str, scene: &'a Scene) -> Table<&'a Span> {
    let mut map = Table::new();
    for item in &scene.items {
        match &item.kind {
            Kind::Node { path, shape } => {
                let (scope, name) = path.rsplit_once('.').unwrap_or(("", path));
                let key = if name.starts_with('@') {
                    Key::Anonymous(scope.into(), source[shape.clone()].into())
                } else {
                    Key::Node(path.clone())
                };
                map.entry(key).or_default().push(&item.mark);
            }
            Kind::Link { pairs, .. } => {
                for [from, to] in pairs {
                    let key = Key::Link(from.path.clone(), to.path.clone());
                    map.entry(key).or_default().push(&item.mark);
                }
            }
        }
    }
    map
}

fn identify(g: Node<'_, '_>) -> Option<Key> {
    let mut class = g.attribute("class")?.split_whitespace();
    match class.next()? {
        "lini-link" => Some(Key::Link(
            g.attribute("data-from")?.into(),
            g.attribute("data-to")?.into(),
        )),
        "lini-node" => {
            let mut path: Vec<_> = g
                .ancestors()
                .filter_map(|a| a.attribute("data-id"))
                .collect();
            path.reverse();
            let path = path.join(".");
            if g.has_attribute("data-id") {
                return Some(Key::Node(path));
            }
            Some(Key::Anonymous(
                path,
                class.next()?.strip_prefix("lini-")?.into(),
            ))
        }
        _ => None,
    }
}

fn plane(svg: &roxmltree::Document<'_>) -> Option<String> {
    let rect = super::super::svg_viewbox(svg.root_element()).ok()??;
    Some(format!(
        "plane_{}_{}_{}",
        -rect.left(),
        -rect.top(),
        rect.width()
    ))
}

pub(super) fn annotate(svg: &str, source: &str, scene: &Scene) -> Option<String> {
    let doc = super::super::svg_document(svg).ok()?;
    let mut found = Table::new();
    let mut positions = BTreeMap::new();
    for g in doc
        .descendants()
        .filter(|g| g.has_tag_name("g") && !g.has_attribute("id"))
    {
        let at = g.range().start + 2;
        if g.attribute("class") == Some("lini-scene") {
            positions.insert(at, plane(&doc)?);
        } else if let Some(key) = identify(g) {
            found.entry(key).or_default().push(at);
        }
    }
    for (key, items) in expected(source, scene) {
        let Some(locations) = found.get(&key).filter(|x| x.len() == items.len()) else {
            continue;
        };
        let kind = if matches!(key, Key::Link(..)) {
            "part"
        } else {
            "node"
        };
        for (mark, &at) in items.into_iter().zip(locations) {
            positions.insert(at, format!("{kind}_{}_{}_{at}", mark.start, mark.end));
        }
    }
    let mut out = String::with_capacity(svg.len());
    let mut start = 0;
    for (at, key) in positions {
        out.push_str(&svg[start..at]);
        write!(out, " id=\"{PREFIX}{key}\"").ok()?;
        start = at;
    }
    out.push_str(&svg[start..]);
    (out.len() <= super::super::MAX_SVG).then_some(out)
}
