//! The workspace model and its views have different editing semantics.
//! Model declarations own identities. View operations use those identities,
//! even for implied relationships and separate replicas of the same service.
use super::*;
use clip_diagrams::diagram::structurizr_source::{Binding, Connection, Document, Statement};
use edit::Site;

mod dynamic;
mod index;
mod map;
mod panel;
#[cfg(test)]
mod tests;

pub(super) struct Book {
    body: Range<usize>,
    views: Option<Range<usize>>,
    pages: Vec<Page>,
    active: Option<usize>,
    fresh: bool,
    templates: Vec<Template>,
    problem: Option<String>,
    pub(super) join: Option<[usize; 2]>,
}

struct Template {
    label: String,
    header: String,
    first: String,
}

struct Page {
    scope: Scope,
    key: String,
    head: Range<usize>,
    body: Range<usize>,
    title: Option<Range<usize>>,
    draft: String,
    direction: Option<Range<usize>>,
    scene: Scene,
    steps: Vec<index::Authored>,
}

enum Scene {
    Map(Box<map::Map>),
    Sequence(dynamic::Sequence),
    Protected(String),
}

#[derive(Clone, Copy)]
struct Scope {
    kind: &'static str,
    target: Option<usize>,
    environment: Option<usize>,
}

const VIEWS: &[(&str, &str)] = &[
    ("systemLandscape", "Landscape"),
    ("systemContext", "System context"),
    ("container", "Containers"),
    ("component", "Components"),
    ("custom", "Custom"),
    ("dynamic", "Dynamic"),
    ("deployment", "Deployment"),
];

fn view_kind(token: &str) -> Option<&'static str> {
    VIEWS
        .iter()
        .find_map(|&(k, _)| token.eq_ignore_ascii_case(k).then_some(k))
}

fn alias(nodes: &[Element], name: &str) -> Option<usize> {
    nodes.iter().position(|n| n.id.as_deref() == Some(name))
}

impl Scope {
    fn label(self) -> &'static str {
        VIEWS
            .iter()
            .find(|v| v.0 == self.kind)
            .map_or("View", |v| v.1)
    }

    /// Restrict the picker to named declarations of the right abstraction.
    /// The parser, not this filter, owns actual membership and wildcard rules.
    fn allows(self, nodes: &[Element], i: usize) -> bool {
        let item = &nodes[i];
        if item.id.is_none() {
            return false;
        }
        let kind = item.kind.as_str();
        match self.kind {
            "custom" => kind == "element",
            "deployment" => self.environment.is_some_and(|j| {
                nodes[j]
                    .body
                    .as_ref()
                    .is_some_and(|r| r.contains(&item.header.start))
            }),
            _ => match kind {
                "person" => true,
                "softwareSystem" => !self.excluded_system(nodes, i),
                "container" => {
                    self.kind != "systemContext" && self.target.is_some() && self.target != Some(i)
                }
                "component" => self.target.is_some_and(|j| nodes[j].kind == "container"),
                _ => false,
            },
        }
    }

    fn excluded_system(self, nodes: &[Element], i: usize) -> bool {
        if self.kind == "systemContext" {
            return false;
        }
        self.target
            .is_some_and(|j| j == i || nodes[j].parent == Some(i))
    }
}

impl Book {
    pub(super) fn read(s: &str, doc: Document, nodes: &[Element], links: &[Relation]) -> Self {
        let body = doc.body.clone();
        let views = doc.views.as_ref().map(|v| v.body.clone());
        let mut pages = index::pages(s, &doc, nodes);
        let problem = match doc.bind() {
            Ok(rows) if rows.len() != pages.len() => {
                Some("Use one view declaration per line in Source.".into())
            }
            Ok(mut bindings) => {
                for page in &mut pages {
                    if let Some(i) = bindings.iter().position(|b| b.kind == page.scope.kind) {
                        page.resolve(s, nodes, links, bindings.remove(i));
                    }
                }
                None
            }
            Err(e) => Some(e),
        };
        let active = (pages.len() == 1
            && matches!(pages[0].scope.kind, "dynamic" | "deployment")
            && !matches!(pages[0].scene, Scene::Protected(_)))
        .then_some(0);
        Self {
            body,
            views,
            pages,
            templates: templates(nodes, links),
            active,
            fresh: true,
            problem,
            join: None,
        }
    }

    fn add(&self, s: &str, t: &Template) -> String {
        let nl = newline(s);
        let block = self.views.as_ref().unwrap_or(&self.body);
        let site = Site::block(s, block);
        let key = (1..)
            .map(|i| format!("View{i}"))
            .find(|name| !self.pages.iter().any(|p| &p.key == name) && !s.contains(name))
            .unwrap();
        let extra = if self.views.is_none() { "    " } else { "" };
        let pad = format!("{}{extra}", site.indent);
        let inner = format!(
            "{} \"{key}\" {{{nl}{pad}    {}{nl}{pad}    autoLayout lr{nl}{pad}}}",
            t.header, t.first
        );
        let item = if self.views.is_some() {
            inner
        } else {
            format!("views {{{nl}{pad}{inner}{nl}{}}}", site.indent)
        };
        site.insert(s, &item)
    }

    pub(super) fn current(&self) -> Option<Option<Pick>> {
        let page = self.pages.get(self.active?)?;
        Some(match &page.scene {
            Scene::Map(map) => map.board.selected,
            Scene::Sequence(seq) => seq.selected.map(Pick::Link),
            _ => None,
        })
    }

    pub(super) fn cancel(&mut self) {
        if let Some(i) = self.active {
            match &mut self.pages[i].scene {
                Scene::Map(map) => map.board.cancel(),
                Scene::Sequence(seq) => seq.drag = None,
                _ => {}
            }
        }
    }
}

fn templates(nodes: &[Element], links: &[Relation]) -> Vec<Template> {
    let mut result = Vec::new();
    let mut standard = |header: &str, label: &str| {
        result.push(Template {
            label: label.into(),
            header: header.into(),
            first: "include *".into(),
        })
    };
    if nodes
        .iter()
        .any(|n| matches!(n.kind.as_str(), "person" | "softwareSystem"))
    {
        standard("systemLandscape", "System landscape");
    }
    if nodes.iter().any(|n| n.kind == "element") {
        standard("custom", "Custom elements");
    }
    for item in nodes.iter().filter(|n| n.id.is_some()) {
        let id = item.key();
        let name = short(&item.name, 24);
        match item.kind.as_str() {
            "softwareSystem" => {
                standard(
                    &format!("systemContext {id}"),
                    &format!("Context   ·   {name}"),
                );
                standard(
                    &format!("container {id}"),
                    &format!("Containers   ·   {name}"),
                );
            }
            "container" => standard(
                &format!("component {id}"),
                &format!("Components   ·   {name}"),
            ),
            "deploymentEnvironment" => standard(
                &format!("deployment * {id}"),
                &format!("Deployment   ·   {name}"),
            ),
            _ => {}
        }
    }
    let scopes = nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.id.is_some() && matches!(n.kind.as_str(), "softwareSystem" | "container")
        })
        .map(|(i, _)| Some(i));
    for target in std::iter::once(None).chain(scopes) {
        let scope = Scope {
            kind: "dynamic",
            target,
            environment: None,
        };
        if let Some(edge) = links
            .iter()
            .find(|l| scope.allows(nodes, l.from) && scope.allows(nodes, l.to))
        {
            result.push(Template {
                label: format!(
                    "Dynamic   ·   {}",
                    target.map_or_else(|| "Landscape".into(), |i| short(&nodes[i].name, 24))
                ),
                header: format!(
                    "dynamic {}",
                    target.map_or_else(|| "*".into(), |i| nodes[i].key())
                ),
                first: format!("{} -> {}", nodes[edge.from].key(), nodes[edge.to].key()),
            });
        }
    }
    result
}
