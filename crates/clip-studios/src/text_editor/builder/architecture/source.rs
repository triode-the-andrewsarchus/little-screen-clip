use super::*;
use clip_diagrams::diagram::structurizr_source::{self, Model, Statement};
use regex::Captures;
use std::sync::LazyLock;

mod c4;
mod plant;

struct Syntax {
    language: Language,
    declaration: Regex,
    relation: Regex,
    value: Regex,
}

// Properties appear in opposite orders in DSL and C4. Keep matching
// rules together and compile once, on first access by the indexing worker.
static DSL: LazyLock<Syntax> = LazyLock::new(|| {
    Syntax::new(
        Workspace,
        r#"^(?:(?<id>[\w-]+)\s*=\s*)?(?<kind>element|person|softwareSystem|container|component|group|enterprise|deploymentEnvironment|deploymentNode|infrastructureNode|containerInstance|softwareSystemInstance)\s+(?:"(?<label>(?:[^"\\]|\\.)*)"|(?<reference>[\w.-]+))"#,
        r#"^(?<a>[\w.-]+?)\s*(?<op>->)\s*(?<b>[\w.-]+)(?:\s+"(?<label>(?:[^"\\]|\\.)*)")?"#,
    )
});
static MACROS: LazyLock<Syntax> = LazyLock::new(|| {
    Syntax::new(
        C4,
        r#"^(?<kind>(?:Person|System|Container|Component)(?:Db|Queue)?(?:_Ext)?|(?:Enterprise_|System_|Container_)?Boundary|Deployment_Node|Node)\(\s*(?<id>[\w.-]+)\s*,\s*"(?<label>(?:[^"\\]|\\.)*)""#,
        r#"^(?<op>(?:Bi)?Rel(?:_[\w]+)?)\(\s*(?<a>[\w.-]+)\s*,\s*(?<b>[\w.-]+)\s*,\s*"(?<label>(?:[^"\\]|\\.)*)""#,
    )
});
static UML: LazyLock<Syntax> = LazyLock::new(|| Syntax::new(Components, plant::NODE, plant::EDGE));

impl Syntax {
    fn new(language: Language, declaration: &str, relation: &str) -> Self {
        let sep = if language == C4 { r"^\s*,\s*" } else { r"^\s+" };
        let value = Regex::new(&(sep.to_owned() + r#""((?:[^"\\]|\\.)*)""#)).unwrap();
        Self {
            language,
            declaration: Regex::new(declaration).unwrap(),
            relation: Regex::new(relation).unwrap(),
            value,
        }
    }

    fn fields(&self, s: &str, mut at: usize, end: usize, kind: &str) -> Fields {
        let mut values = Vec::new();
        while let Some(m) = self.value.captures(&s[at..end]) {
            values.push(span(m.get(1).unwrap(), at));
            at += m.get(0).unwrap().end();
        }
        let (description, technology) = match (self.language, kind) {
            (C4 | Workspace, "link") => (None, Some(0)),
            (Workspace, "element") => (Some(1), Some(0)),
            (Workspace, "container" | "component" | "deploymentNode" | "infrastructureNode") => {
                (Some(0), Some(1))
            }
            (Workspace, "softwareSystem" | "person") => (Some(0), None),
            (C4, t) if t.starts_with("Container") || t.starts_with("Component") => {
                if t.ends_with("_Boundary") {
                    (None, None)
                } else {
                    (Some(1), Some(0))
                }
            }
            (C4, t) if t.ends_with("Boundary") => (None, None),
            (C4, _) => (Some(0), None),
            _ => (None, None),
        };
        Fields {
            values,
            description,
            technology,
            end: at,
            type_field: false,
        }
    }

    fn element(&self, s: &str, row: &Statement, m: &Captures<'_>) -> Element {
        if self.language.uml() {
            return plant::element(row, m);
        }
        let kind = &m["kind"];
        let name = m.name("label").or_else(|| m.name("reference")).unwrap();
        let at = row.head.start;
        let fields = self.fields(s, at + m.get(0).unwrap().end(), row.head.end, kind);
        Element {
            kind: kind.into(),
            name: name.as_str().into(),
            id: m.name("id").map(|id| id.as_str().into()),
            label: m.name("label").map(|v| span(v, at)),
            fields,
            header: row.head.clone(),
            body: row.body.clone(),
            parent: None,
        }
    }
}

fn span(token: regex::Match<'_>, at: usize) -> Range<usize> {
    at + token.start()..at + token.end()
}

#[derive(Default)]
struct Index {
    elements: Vec<Element>,
    ids: BTreeMap<String, usize>,
    links: Vec<Relation>,
    omitted: usize,
}

pub(super) fn owner(elements: &[Element], at: usize) -> Option<usize> {
    elements
        .iter()
        .rposition(|item| item.body.as_ref().is_some_and(|r| r.contains(&at)))
}

impl Index {
    fn add(&mut self, item: Element) -> Result<usize, String> {
        let i = self.elements.len();
        if i >= 64 {
            return Err("The architecture canvas supports 64 elements.".into());
        }
        if let Some(id) = &item.id
            && self.ids.insert(id.clone(), i).is_some()
        {
            return Err(format!(
                "Use Source for repeated or locally scoped ID {id}."
            ));
        }
        self.elements.push(item);
        Ok(i)
    }

    fn resolve(
        &mut self,
        language: Language,
        s: &str,
        r: Range<usize>,
    ) -> Result<Option<usize>, String> {
        let id = &s[r.clone()];
        if let Some(&node) = self.ids.get(id) {
            return Ok(Some(node));
        }
        if !language.uml() {
            return Ok(None);
        }
        // In a description diagram an endpoint can itself declare an actor,
        // component or use case. Retain its exact spelling for later links.
        self.add(plant::implicit(id, r)).map(Some)
    }

    fn connect(
        &mut self,
        s: &str,
        syntax: &Syntax,
        row: &Statement,
        m: Captures<'_>,
    ) -> Result<(), String> {
        if self.links.len() >= 256 {
            return Err("This canvas supports up to 256 links.".into());
        }
        let at = row.head.start;
        let ends = ["a", "b"].map(|id| span(m.name(id).unwrap(), at));
        let [from, to] = if m["op"].starts_with('<') && !m["op"].ends_with('>') {
            [1, 0]
        } else {
            [0, 1]
        };
        let Some(a) = self.resolve(syntax.language, s, ends[from].clone())? else {
            self.omitted += 1;
            return Ok(());
        };
        let Some(b) = self.resolve(syntax.language, s, ends[to].clone())? else {
            self.omitted += 1;
            return Ok(());
        };
        let label = m.name("label").map(|v| span(v, at));
        let fields = syntax.fields(s, at + m.get(0).unwrap().end(), row.head.end, "link");
        self.links.push(Relation {
            from: a,
            to: b,
            ends,
            operator: span(m.name("op").unwrap(), at),
            name: label.as_ref().map_or("", |r| &s[r.clone()]).into(),
            label,
            fields,
            header: row.head.clone(),
            body: row.body.clone(),
        });
        Ok(())
    }

    fn build(s: &str, language: Language, rows: &[Statement]) -> Result<Self, String> {
        let syntax: &Syntax = match language {
            Workspace => &DSL,
            C4 => &MACROS,
            _ => &UML,
        };
        let mut index = Self::default();
        let mut pending = Vec::new();
        for row in rows {
            let text = &s[row.head.clone()];
            if let Some(edge) = syntax.relation.captures(text) {
                pending.push((row, edge));
            } else if let Some(m) = syntax.declaration.captures(text) {
                if language.uml() && !plant::is_declaration(text, &m) {
                    continue;
                }
                let mut item = syntax.element(s, row, &m);
                item.parent = owner(&index.elements, row.head.start);
                index.add(item)?;
            } else if text.contains("->") || text.starts_with("Rel") || text.contains(" = ") {
                index.omitted += 1;
            }
        }
        for (row, m) in pending {
            index.connect(s, syntax, row, m)?;
        }
        Ok(index)
    }
}

impl Diagram {
    pub(super) fn read(language: Language, s: &str) -> Result<Self, String> {
        let (body, index, native) =
            if let Some(level) = mermaid::level(s).filter(|_| language == C4) {
                let (index, data) = c4::capture(s, level)?;
                (0..s.len(), index, Some(data))
            } else {
                let Model { body, rows } = if language == Workspace {
                    structurizr_source::capture(s)?
                } else {
                    plant::rows(s)?
                };
                (body, Index::build(s, language, &rows)?, None)
            };
        let Index {
            elements,
            links,
            omitted,
            ..
        } = index;
        let cards = elements
            .iter()
            .map(|n| {
                let mut card = n.card(s);
                card.section = native.is_some() && n.body.is_some();
                if let Some(data) = &native {
                    card.color = data.output.ink(s, &Target::Element(n.key()));
                }
                card
            })
            .collect();
        let dynamic = native.as_ref().is_some_and(mermaid::Native::dynamic);
        let wires = links
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let mut wire = e.wire(s);
                if let Some(data) = &native {
                    let target = Target::Link(elements[e.from].key(), elements[e.to].key());
                    wire.stroke = data.output.ink(s, &target);
                }
                if dynamic {
                    wire.label = format!("{} · {}", i + 1, wire.label);
                }
                wire
            })
            .collect();
        let parents: Vec<_> = elements.iter().map(|n| n.parent).collect();
        // Across a C4 boundary, read from the external actor down to the
        // system. Its member services then share a horizontal row.
        let top_down = native.is_some() && parents.iter().any(Option::is_some);
        let board = Board::nested(cards, wires, &parents, top_down)?;
        let palette = native
            .as_ref()
            .map_or_else(|| language.palette(s), |n| mermaid::palette(n.level));
        let kind = match language {
            Workspace if elements.iter().any(|n| n.kind == "element") => "element",
            Workspace => "softwareSystem",
            C4 if native.is_none() => "System",
            _ => palette[0],
        };
        Ok(Self {
            native,
            language,
            palette,
            elements,
            links,
            board,
            root: body,
            omitted,
            kind,
            parent: None,
            name: String::new(),
            relation: if language == UseCases {
                String::new()
            } else {
                "Uses".into()
            },
            style: if language == C4 { "Rel" } else { "-->" },
            draft: Draft::default(),
            note: None,
        })
    }
}
