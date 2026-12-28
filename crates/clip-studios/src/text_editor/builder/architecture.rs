//! Architecture diagrams share containment, typed elements and relations.
//! Their syntaxes have different argument orders and distinct scope rules.
//! Preserve those details in the original source instead of serializing a
//! projection of the diagram.
use super::*;
use canvas::{Board, Card, Gesture, Pick, Shape, Tip, View, Wire};
use drawing::{Inspector, Surface};
use regex::Regex;
use std::collections::BTreeMap;

mod appearance;
use appearance::Target;
mod edit;
mod mermaid;
mod panel;
mod plant;
mod source;
#[cfg(test)]
mod tests;
mod workspace;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Language {
    Components,
    UseCases,
    C4,
    Workspace,
}
use Language::*;

pub(super) fn kind(f: Format, s: &str) -> Option<drawing::Kind> {
    let language = language(f, s)?;
    let title = match language {
        Components => "Components",
        UseCases => "Use cases",
        C4 => "C4 model",
        Workspace => "Architecture",
    };
    Some(drawing::Kind { title, parse })
}

fn language(f: Format, s: &str) -> Option<Language> {
    match f {
        Format::Mermaid => mermaid::level(s).map(|_| C4),
        Format::Structurizr => Some(Workspace),
        Format::Plantuml => plant_language(s),
        _ => None,
    }
}

fn plant_language(s: &str) -> Option<Language> {
    let mut component = false;
    let mut group = false;
    for line in s.lines().take(160).map(str::trim) {
        if line.starts_with('\'') {
            continue;
        }
        if line.starts_with("!include") && (line.contains("<C4/") || line.contains("<c4/")) {
            return Some(C4);
        }
        let first = line.split_whitespace().next().unwrap_or("");
        match first {
            "usecase" | "usecase/" => return Some(UseCases),
            "component" | "artifact" | "node" | "cloud" | "storage" | "folder" | "queue"
            | "card" => component = true,
            "package" | "rectangle" | "frame" => group = true,
            "participant" | "class" | "abstract" | "enum" | "object" => return None,
            _ if line.starts_with("()") => component = true,
            _ if line.starts_with('(') => return Some(UseCases),
            _ if line.starts_with('[') && !line.starts_with("[*]") => component = true,
            _ if line.contains("-> (") || line.contains("-- (") => return Some(UseCases),
            _ => {}
        }
    }
    (component || group && schema::language(Format::Plantuml, s).is_none()).then_some(Components)
}

fn parse(f: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    let kind = language(f, s).ok_or("Cannot detect this architecture dialect.")?;
    Ok(Box::new(Diagram::read(kind, s)?))
}

#[derive(Default, Debug)]
struct Fields {
    // Positions relative to the end of the element name or link caption.
    values: Vec<Range<usize>>,
    description: Option<usize>,
    technology: Option<usize>,
    end: usize,
    type_field: bool,
    reference: Option<Range<usize>>,
    decoration: Option<plant::Decoration>,
    named: bool,
}

impl Fields {
    fn read<'a>(&self, s: &'a str, index: Option<usize>) -> &'a str {
        index
            .and_then(|i| self.values.get(i))
            .map_or("", |r| &s[r.clone()])
    }
}

#[derive(Debug)]
struct Element {
    kind: String,
    name: String,
    // Exact spelling used as a link endpoint. Unnamed boundaries have no ID.
    id: Option<String>,
    label: Option<Range<usize>>,
    fields: Fields,
    header: Range<usize>,
    body: Option<Range<usize>>,
    parent: Option<usize>,
}
impl Element {
    fn key(&self) -> String {
        self.id
            .clone()
            .unwrap_or_else(|| format!(":scope:{}", self.header.start))
    }

    fn matches(&self, lowercase: &str) -> bool {
        lowercase.is_empty()
            || self.name.to_lowercase().contains(lowercase)
            || self
                .id
                .as_ref()
                .is_some_and(|id| id.to_lowercase().contains(lowercase))
    }

    fn ink(&self, p: &AppPalette) -> egui::Color32 {
        let color = match self.kind.as_str() {
            k if k.ends_with("_Ext") => 3,
            k if k.ends_with("Db") => 1,
            k if k.ends_with("Queue") => 2,
            "database" | "storage" | "infrastructureNode" => 1,
            "person" | "Person" | "actor" => 4,
            "queue" | "interface" | "component" | "deploymentNode" => 2,
            "package" | "rectangle" | "deploymentEnvironment" => 3,
            _ => 0,
        };
        drawing::series(p, color)
    }

    fn card(&self, s: &str) -> Card {
        let mut card = Card::new(&self.name);
        let kind = self.kind.trim_end_matches("_Ext");
        card.shape = match kind {
            "Person" | "person" | "actor" => Shape::Actor,
            "database" | "storage" | "ComponentDb" | "ContainerDb" | "SystemDb" => Shape::Storage,
            "usecase" | "usecase/" | "interface" => Shape::Ellipse,
            "component" | "Component" => Shape::Component,
            "artifact" | "file" => Shape::File,
            "queue" | "ComponentQueue" | "ContainerQueue" | "SystemQueue" => Shape::Round,
            _ => Shape::Box,
        };
        let tech = self.fields.read(s, self.fields.technology);
        card.detail = friendly(&self.kind).into();
        if self.fields.reference.is_some()
            && let Some(id) = &self.id
        {
            card.detail = format!("Instance  ·  {id}");
        }
        if let Some(style) = &self.fields.decoration {
            card.color = egui::Color32::from_hex(style.color(s)).ok();
            let tag = style.stereotype(s);
            if !tag.is_empty() {
                card.detail = format!("{} · {tag}", card.detail);
            }
        }
        if !tech.is_empty() {
            card.detail.push_str("  ·  ");
            card.detail.push_str(tech);
        }
        card
    }
}

struct Relation {
    from: usize,
    to: usize,
    ends: [Range<usize>; 2],
    operator: Range<usize>,
    name: String,
    label: Option<Range<usize>>,
    header: Range<usize>,
    body: Option<Range<usize>>,
    fields: Fields,
}

impl Relation {
    fn tips(&self, s: &str) -> [Tip; 2] {
        use Tip::{Arrow, Inheritance, Line};
        let op = &s[self.operator.clone()];
        if op == "Rel_Back" {
            [Arrow, Line]
        } else if op.starts_with("BiRel") || op.starts_with('<') && op.ends_with('>') {
            [Arrow, Arrow]
        } else if op.contains('|') {
            [Line, Inheritance]
        } else if op.ends_with('-') && !op.starts_with('<') {
            [Line, Line]
        } else {
            [Line, Arrow]
        }
    }

    fn direction(&self, s: &str, from_target: bool) -> &'static str {
        match self.tips(s) {
            [Tip::Arrow, Tip::Arrow] => "↔",
            [Tip::Line, Tip::Line] => "—",
            [a, _] if (a == Tip::Arrow) ^ from_target => "←",
            _ => "→",
        }
    }

    fn wire(&self, s: &str) -> Wire {
        let mut wire = Wire::new(self.from, self.to, &self.name);
        wire.dashed = s[self.operator.clone()].contains("..");
        wire.tips = self.tips(s);
        wire
    }
}

#[derive(Default)]
struct Draft {
    focus_name: bool,
    name: String,
    description: String,
    technology: String,
    parent: Option<usize>,
    stereotype: String,
    endpoint_filter: [String; 2],
}

struct Diagram {
    native: Option<mermaid::Native>,
    book: Option<workspace::Book>,
    inks: Option<[egui::Color32; 5]>,
    ends: [usize; 2],
    language: Language,
    palette: Vec<&'static str>,
    elements: Vec<Element>,
    links: Vec<Relation>,
    root: Range<usize>,
    board: Board,
    omitted: usize,
    kind: &'static str,
    parent: Option<usize>,
    name: String,
    relation: String,
    style: &'static str,
    draft: Draft,
    note: Option<String>,
}

fn friendly(kind: &str) -> &str {
    match kind {
        "System_Boundary" => "System boundary",
        "Container_Boundary" => "Container boundary",
        "Enterprise_Boundary" => "Enterprise boundary",
        "Person_Ext" => "External person",
        "System_Ext" => "External system",
        "softwareSystem" => "System",
        "SystemDb" => "Database system",
        "SystemQueue" => "Queue system",
        "ComponentQueue" => "Queue component",
        "Node" | "Deployment_Node" => "Deployment node",
        "Deployment_Node_L" | "Node_L" => "Node left",
        "Deployment_Node_R" | "Node_R" => "Node right",
        "Container_Ext" => "External container",
        "Component_Ext" => "External component",
        "ContainerDb_Ext" => "External database",
        "ContainerQueue_Ext" => "External queue",
        "SystemDb_Ext" => "External DB system",
        "SystemQueue_Ext" => "External queue system",
        "ComponentDb_Ext" => "External data component",
        "ComponentQueue_Ext" => "External queue component",
        "ContainerDb" => "Database",
        "ContainerQueue" => "Queue",
        "ComponentDb" => "Data component",
        "deploymentEnvironment" => "Environment",
        "deploymentNode" => "Deployment node",
        "containerInstance" => "Container instance",
        "softwareSystemInstance" => "System instance",
        "infrastructureNode" => "Infrastructure",
        "usecase" => "Use case",
        "usecase/" => "Business use case",
        "element" => "Custom element",
        "container" => "Container",
        "component" => "Component",
        "person" => "Person",
        "actor" => "Actor",
        "package" => "Package",
        "rectangle" => "Rectangle",
        "database" => "Database",
        "interface" => "Interface",
        "queue" => "Queue",
        "cloud" => "Cloud",
        "node" => "Node",
        "artifact" => "Artifact",
        "file" => "File",
        "folder" => "Folder",
        "storage" => "Storage",
        "frame" => "Frame",
        "group" => "Group",
        _ => kind,
    }
}

impl Language {
    fn uml(self) -> bool {
        matches!(self, Components | UseCases)
    }
    fn palette(self, s: &str) -> Vec<&'static str> {
        match self {
            Components => vec![
                "component",
                "interface",
                "database",
                "actor",
                "node",
                "queue",
                "cloud",
                "package",
                "rectangle",
                "artifact",
                "file",
                "folder",
                "storage",
                "frame",
            ],
            UseCases => vec!["usecase", "actor", "rectangle", "package", "usecase/"],
            Workspace => vec![
                "person",
                "softwareSystem",
                "container",
                "component",
                "element",
                "group",
                "deploymentEnvironment",
                "deploymentNode",
                "infrastructureNode",
                "containerInstance",
                "softwareSystemInstance",
            ],
            C4 => plant::palette(s),
        }
    }
}
