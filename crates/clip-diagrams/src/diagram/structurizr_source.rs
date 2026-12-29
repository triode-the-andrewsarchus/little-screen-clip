//! Source locations for a validated, self-contained Structurizr workspace.
//! The AST has no ranges on individual elements. Use the same DSL lexer
//! for matching braces and comments, with optional bounded model resolution.
use std::{collections::HashMap, ops::Range};
use structurizr_core::{
    ElementId, Relationship,
    view::{DynamicViewStep, ViewProperties},
};
use structurizr_dsl::ast::{Directive, WorkspaceNode};
use structurizr_dsl::lexer::{Lexer, TokenKind};

#[derive(Debug)]
pub struct Statement {
    pub head: Range<usize>,
    /// Interior only. The closing brace is at body.end.
    pub body: Option<Range<usize>>,
}

pub struct Model {
    pub body: Range<usize>,
    pub rows: Vec<Statement>,
}

pub struct Document {
    syntax: WorkspaceNode,
    bounded: bool,
    pub model: Model,
    pub views: Option<Model>,
    /// Interior of the workspace, including the model and any views.
    pub body: Range<usize>,
    /// View keywords and arguments, including quoted values. A physical
    /// line can contain several clauses such as `include * autoLayout lr`.
    pub words: Vec<Range<usize>>,
}

pub fn capture(s: &str) -> Result<Model, String> {
    Ok(document(s)?.model)
}

pub fn document(s: &str) -> Result<Document, String> {
    let syntax = structurizr_dsl::parser::parse_to_ast(s).map_err(|e| e.to_string())?;
    let tokens = Lexer::new(s).tokenize().map_err(|e| e.to_string())?;
    let mut bytes = Vec::with_capacity(s.len() + 1);
    let mut lines = vec![0];
    for (i, c) in s.char_indices() {
        bytes.push(i);
        if c == '\n' {
            lines.push(bytes.len());
        }
    }
    bytes.push(s.len());
    let mut index = Index::default();
    for token in tokens {
        // Lexer locations are one-based character counts. Token lengths can
        // refer to decoded strings, so use starts of delimiter tokens.
        let loc = token.location;
        let at = lines
            .get(loc.line - 1)
            .and_then(|offset| bytes.get(offset + loc.column - 1))
            .copied()
            .ok_or("Invalid workspace source location.")?;
        index.push(s, token.kind, at)?;
    }
    index.finish(s, syntax)
}

#[derive(Default)]
struct Index {
    rows: Vec<Statement>,
    words: Vec<Range<usize>>,
    stack: Vec<usize>,
    start: Option<usize>,
    declarations: usize,
    arrows: usize,
}

impl Index {
    fn push(&mut self, s: &str, kind: TokenKind, at: usize) -> Result<(), String> {
        use TokenKind::*;
        if let Some(last) = self.words.last_mut().filter(|r| r.start == r.end) {
            last.end = last.start + s[last.start..at].trim_end().len();
        }
        match kind {
            Arrow => self.arrows += 1,
            Person
            | SoftwareSystem
            | Container
            | Component
            | CustomElement
            | Element
            | DeploymentNode
            | InfrastructureNode
            | ContainerInstance
            | SoftwareSystemInstance => self.declarations += 1,
            _ => {}
        }
        if !matches!(kind, OpenBrace | CloseBrace | Comment | Newline | Eof) {
            self.start.get_or_insert(at);
            self.words.push(at..at);
            return Ok(());
        }
        if let Some(start) = self.start.take() {
            self.rows.push(Statement {
                head: start..start + s[start..at].trim_end().len(),
                body: None,
            });
        }
        match kind {
            OpenBrace => {
                let i = self
                    .rows
                    .len()
                    .checked_sub(1)
                    .ok_or("Missing scope name.")?;
                if self.rows[i].body.replace(at + 1..at + 1).is_some() {
                    return Err("Ambiguous scope declaration.".into());
                }
                self.stack.push(i);
            }
            CloseBrace => {
                let i = self.stack.pop().ok_or("Unexpected closing brace.")?;
                self.rows[i].body.as_mut().unwrap().end = at;
            }
            _ => {}
        }
        Ok(())
    }

    fn section(&self, s: &str, name: &str) -> Result<Option<Range<usize>>, String> {
        let mut sections = self
            .rows
            .iter()
            .filter(|row| s[row.head.clone()].eq_ignore_ascii_case(name))
            .filter_map(|row| row.body.clone());
        let first = sections.next();
        if sections.next().is_some() {
            return Err(format!("Use Source for multiple {name} blocks."));
        }
        Ok(first)
    }

    fn finish(self, s: &str, syntax: WorkspaceNode) -> Result<Document, String> {
        let model = self
            .section(s, "model")?
            .ok_or("Add a model block to this workspace.")?;
        let views = self.section(s, "views")?;
        let body = self
            .rows
            .iter()
            .filter_map(|r| r.body.as_ref())
            .find(|r| r.start < model.start && model.end < r.end)
            .cloned()
            .ok_or("Use a workspace around the model.")?;
        let words = self
            .words
            .into_iter()
            .filter(|r| views.as_ref().is_some_and(|b| b.contains(&r.start)))
            .collect();
        let (rows, mut rest) = self
            .rows
            .into_iter()
            .partition::<Vec<_>, _>(|r| model.contains(&r.head.start));
        let views = views.map(|body| {
            rest.retain(|r| body.contains(&r.head.start));
            Model { body, rows: rest }
        });
        Ok(Document {
            syntax,
            bounded: self.declarations <= 128 && self.arrows <= 512,
            model: Model { body: model, rows },
            views,
            body,
            words,
        })
    }
}

pub struct Binding {
    pub kind: &'static str,
    pub key: String,
    pub members: Vec<String>,
    pub links: Vec<Connection>,
}

pub struct Connection {
    pub from: String,
    pub to: String,
    pub caption: String,
    pub reply: bool,
    pub technology: Option<String>,
}

impl Document {
    /// Reuse the parser's model rules, including implied and replicated links.
    /// Keep expansion of unbounded constants and unsupported directives in
    /// the disposable renderer. A rejected binding leaves the source index usable.
    pub fn bind(self) -> Result<Vec<Binding>, String> {
        if self.views.is_none() {
            return Ok(Vec::new());
        }
        self.check_budget()?;
        let (workspace, ids) = structurizr_dsl::parser::resolve_with_identifiers(self.syntax)
            .map_err(|e| e.to_string())?;
        let resolver = Resolver {
            names: ids.into_iter().map(|(k, v)| (v, k)).collect(),
            links: workspace
                .model()
                .relationships
                .iter()
                .map(|r| (r.id, r))
                .collect(),
        };
        let v = workspace.views();
        let mut pages = Vec::new();
        for (kind, properties) in v
            .system_landscape_views
            .iter()
            .map(|p| ("systemLandscape", &p.properties))
            .chain(
                v.system_context_views
                    .iter()
                    .map(|p| ("systemContext", &p.properties)),
            )
            .chain(
                v.container_views
                    .iter()
                    .map(|p| ("container", &p.properties)),
            )
            .chain(
                v.component_views
                    .iter()
                    .map(|p| ("component", &p.properties)),
            )
            .chain(
                v.deployment_views
                    .iter()
                    .map(|p| ("deployment", &p.properties)),
            )
            .chain(v.custom_views.iter().map(|p| ("custom", &p.properties)))
        {
            pages.push(resolver.page(kind, properties)?);
        }
        for page in &v.dynamic_views {
            if page.steps.len() > 256 {
                return Err("Use Rendered for dynamic views over 256 steps.".into());
            }
            let mut view = resolver.page("dynamic", &page.properties)?;
            view.links = page
                .steps
                .iter()
                .map(|s| resolver.step(s))
                .collect::<Result<_, _>>()?;
            pages.push(view);
        }
        Ok(pages)
    }

    fn check_budget(&self) -> Result<(), String> {
        let constants = self
            .syntax
            .directives
            .iter()
            .any(|d| matches!(d, Directive::Const { .. }));
        let views = self.syntax.views.as_ref().map_or(0, |v| {
            v.system_landscape.len()
                + v.system_context.len()
                + v.container.len()
                + v.component.len()
                + v.dynamic.len()
                + v.deployment.len()
                + v.custom.len()
                + v.filtered.len()
                + v.image.len()
        });
        if !self.bounded
            || constants
            || views > 16
            || self.model.rows.len() > 512
            || self.model.body.len() > 32 * 1024
        {
            return Err("Use Rendered for large views or workspace constants.".into());
        }
        Ok(())
    }
}

struct Resolver<'a> {
    names: HashMap<ElementId, String>,
    links: HashMap<ElementId, &'a Relationship>,
}

impl Resolver<'_> {
    fn name(&self, id: ElementId) -> Result<String, String> {
        self.names
            .get(&id)
            .cloned()
            .ok_or_else(|| "Assign aliases to every view member in Source.".into())
    }

    fn step(&self, step: &DynamicViewStep) -> Result<Connection, String> {
        Ok(Connection {
            from: self.name(step.source_id)?,
            to: self.name(step.destination_id)?,
            caption: step.description.clone().unwrap_or_default(),
            reply: step.response,
            technology: step
                .relationship_id
                .and_then(|id| self.links.get(&id)?.technology.clone()),
        })
    }

    fn page(&self, kind: &'static str, properties: &ViewProperties) -> Result<Binding, String> {
        if properties.elements.len() > 64 || properties.relationships.len() > 256 {
            return Err("Use Rendered for views over 64 members or 256 links.".into());
        }
        let members = properties
            .elements
            .iter()
            .map(|e| self.name(e.id))
            .collect::<Result<_, _>>()?;
        let mut links = Vec::new();
        for edge in &properties.relationships {
            let r = self.links.get(&edge.id).ok_or("Unknown view link.")?;
            links.push(Connection {
                from: self.name(r.source_id)?,
                to: self.name(r.destination_id)?,
                caption: r.description.clone().unwrap_or_default(),
                reply: false,
                technology: r.technology.clone(),
            });
        }
        Ok(Binding {
            kind,
            key: properties.key.clone(),
            members,
            links,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn original_byte_ranges_exclude_comments_and_views() {
        let s = "workspace \"Δ\" {\r\n  /* model { */ model  {\r\n    a = softwareSystem \"Test }\" { b = container \"Écran\" } // }\r\n  }\r\n  views { systemLandscape \"Index\" { include * } }\r\n}";
        let model = capture(s).unwrap();
        assert_eq!(model.rows.len(), 2);
        assert_eq!(&s[model.rows[1].head.clone()], "b = container \"Écran\"");
        assert_eq!(
            &s[model.rows[0].body.clone().unwrap()],
            " b = container \"Écran\" "
        );
        assert!(s[model.body.end..].starts_with("}\r\n  views"));
    }

    #[test]
    fn view_words_keep_quoted_punctuation_and_unicode_but_exclude_comments_and_braces() {
        let s = "workspace \"Δ\" {\r\n model { a = softwareSystem \"App\" }\r\n views { systemLandscape \"A\" { title \"Écran } // x\" /* hidden */ include * autoLayout lr } }\r\n}";
        let doc = document(s).unwrap();
        let words = doc.words.iter().map(|r| &s[r.clone()]).collect::<Vec<_>>();
        assert_eq!(
            words,
            [
                "systemLandscape",
                "\"A\"",
                "title",
                "\"Écran } // x\"",
                "include",
                "*",
                "autoLayout",
                "lr"
            ]
        );
        let views = doc.views.unwrap();
        assert_eq!(&s[views.rows[0].head.clone()], "systemLandscape \"A\"");
        assert_eq!(&s[doc.body.end..], "}");
    }

    #[test]
    fn bound_views_retain_replica_identity_and_reply_direction() {
        let source = include_str!("../../../../docs/examples/diagrams/deployment.structurizr");
        let pages = document(source).unwrap().bind().unwrap();
        let prod = &pages[0];
        assert_eq!(prod.key, "Production");
        for id in ["apiA", "apiB"] {
            assert!(prod.members.iter().any(|m| m == id));
            assert!(
                prod.links
                    .iter()
                    .any(|r| r.from == id && r.to == "database")
            );
        }
        let source = include_str!("../../../../docs/examples/diagrams/requests.structurizr");
        let pages = document(source).unwrap().bind().unwrap();
        assert!(!pages[0].links[0].reply);
        assert!(pages[0].links[1].reply);
        assert_eq!(pages[0].links[1].technology.as_deref(), Some("Desktop"));
        assert_eq!(pages[0].links[1].from, "app");
    }

    #[test]
    fn source_alias_resolution_rejects_external_includes_and_constants() {
        for line in ["!include missing.dsl", "!const KEY Value"] {
            let s = format!("workspace {{\n{line}\nmodel {{}}\nviews {{}}\n}}");
            assert!(document(&s).and_then(Document::bind).is_err());
        }
    }
}
