//! Index only boundaries that the parser does not already provide. Field and
//! endpoint selections point into the original document, including CRLFs.
use super::*;
use clip_diagrams::diagram::mermaid_source::{Model, families::requirement::*};
use std::collections::HashMap;

const SPANS: &str =
    "Could not identify all requirement source ranges. Check the declarations in Source.";
const NAMES: &str = "Give each requirement and element a unique name in Source.";

fn identifier(s: &str, at: Span) -> Span {
    if s[..at.start].ends_with('"') && s[at.end..].starts_with('"') {
        at.start - 1..at.end + 1
    } else {
        at
    }
}

impl Node {
    fn new(record: Record) -> Self {
        Self {
            record,
            declaration: Default::default(),
            incoming: vec![],
            outgoing: vec![],
        }
    }

    fn declare(&mut self, s: &str, span: Span, selection: Span) -> Result<(), String> {
        if !self.declaration.name.is_empty() {
            return Err(NAMES.into());
        }
        let keyword = s[span.clone()].split_whitespace().next().ok_or(SPANS)?;
        if !keyword.eq_ignore_ascii_case(self.record.keyword()) {
            return Err(SPANS.into());
        }
        self.declaration.keyword = span.start..span.start + keyword.len();
        self.declaration.name = identifier(s, selection);
        self.declaration.block = span;
        Ok(())
    }
}

impl Declaration {
    fn finish(&mut self, s: &str) -> Result<(), String> {
        if self.block.is_empty() {
            return Err(SPANS.into());
        }
        // A quoted value may itself contain a line starting with '}'.
        let mut at = self
            .values
            .iter()
            .flatten()
            .map(|r| r.end)
            .max()
            .unwrap_or(self.block.end);
        for line in s[at..].split_inclusive('\n') {
            if line.trim_start().starts_with('}') {
                self.close = at;
                self.block = drawing::entry_line(s, self.block.start..at + line.trim_end().len())
                    .ok_or(SPANS)?;
                return Ok(());
            }
            at += line.len();
        }
        Err(SPANS.into())
    }
}

impl Plan {
    fn records(model: RequirementDiagramModel) -> Result<Self, String> {
        let requirements = model.requirements.len();
        if requirements + model.elements.len() > 128 || model.relationships.len() > 384 {
            return Err(
                "Requirements editing supports up to 128 cards and 384 relationships.".into(),
            );
        }
        let mut nodes = Vec::new();
        for r in model.requirements {
            let kind = TYPES.iter().find(|t| t.0 == r.node_type).ok_or(SPANS)?.0;
            nodes.push(Node::new(Record {
                name: r.name,
                kind,
                values: [r.requirement_id, r.text, r.risk, r.verify_method],
            }));
        }
        for e in model.elements {
            nodes.push(Node::new(Record {
                name: e.name,
                kind: ELEMENT,
                values: [e.element_type, e.doc_ref, String::new(), String::new()],
            }));
        }
        let mut plan = Self {
            nodes,
            requirements,
            direction: model.direction,
            direction_token: None,
            directives: Vec::new(),
            links: Vec::new(),
        };
        let names: HashMap<_, _> = plan
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.record.name.clone(), i))
            .collect();
        if names.len() != plan.nodes.len() {
            return Err(NAMES.into());
        }
        let lookup = |name: &str| {
            names.get(name).copied().ok_or_else(|| {
                format!(
                    "No requirement or element named “{}”. Check the relationship in Source.",
                    short(name, 48)
                )
            })
        };
        for r in model.relationships {
            let from = lookup(&r.src)?;
            let to = lookup(&r.dst)?;
            let verb = VERBS.iter().find(|v| v.0 == r.rel_type).ok_or(SPANS)?.0;
            plan.nodes[from].outgoing.push(plan.links.len());
            plan.nodes[to].incoming.push(plan.links.len());
            plan.links.push(Link {
                relation: Relation { from, to, verb },
                line: 0..0,
                source: 0..0,
                target: 0..0,
                verb: 0..0,
            });
        }
        Ok(plan)
    }

    fn push_directive(
        directives: &mut Vec<Directive>,
        s: &str,
        name: String,
        at: Span,
        statement: Span,
    ) -> Result<(), String> {
        let line = drawing::entry_line(s, statement).ok_or(SPANS)?;
        if directives.last().is_none_or(|d| d.line != line) {
            directives.push(Directive {
                line,
                targets: vec![],
            });
        }
        directives
            .last_mut()
            .ok_or(SPANS)?
            .targets
            .push((name, identifier(s, at)));
        Ok(())
    }

    fn finish(mut self, s: &str) -> Result<Self, String> {
        for node in &mut self.nodes {
            node.declaration.finish(s)?;
        }
        for e in &self.links {
            let r = e.relation;
            let matches = |token: &Span, name: &str| {
                !token.is_empty()
                    && e.line.contains(&token.start)
                    && s[token.clone()].trim_matches('"') == name
            };
            if !matches(&e.source, self.name(r.from))
                || !matches(&e.target, self.name(r.to))
                || !s[e.verb.clone()].eq_ignore_ascii_case(r.verb)
            {
                return Err(SPANS.into());
            }
        }
        Ok(self)
    }

    pub(super) fn read(s: &str) -> Result<Self, String> {
        let (Model::Requirement(model), mut facts) =
            little_clip_core::diagram::mermaid::capture(s, "requirement")?
        else {
            return Err(SPANS.into());
        };
        let mut plan = Self::records(model)?;
        let mut entries = RecordSpans {
            nodes: &mut plan.nodes,
            current: None,
        };
        let mut edges = RelationshipSpans {
            links: plan.links.iter_mut(),
            current: None,
        };
        facts.symbols.sort_by_key(|f| f.span.start);
        for fact in facts.symbols {
            let detail = fact.detail.as_deref().unwrap_or("");
            let span = fact.span.start..fact.span.end;
            let at = fact.selection.start..fact.selection.end;
            match detail {
                "requirement direction" => plan.direction_token = Some(at),
                "requirement style target" | "requirement class target" => {
                    Self::push_directive(&mut plan.directives, s, fact.name, at, span)?
                }
                d if d.starts_with("requirement relationship") => {
                    edges.bind(s, detail, span, at)?
                }
                _ => entries.bind(s, detail, &fact.name, span, at)?,
            }
        }
        plan.finish(s)
    }
}

// Merman stores requirements and elements in separate lists, while their
// declaration and payload spans follow the interleaved source order.
struct RecordSpans<'a> {
    nodes: &'a mut [Node],
    current: Option<usize>,
}

impl RecordSpans<'_> {
    fn bind(
        &mut self,
        s: &str,
        detail: &str,
        name: &str,
        span: Span,
        at: Span,
    ) -> Result<(), String> {
        if let Some(field) = field_index(detail) {
            let node = self
                .current
                .and_then(|i| self.nodes.get_mut(i))
                .ok_or(SPANS)?;
            node.declaration.values[field].push(at);
        } else if detail == "requirement element"
            || TYPES.iter().any(|t| t.0.eq_ignore_ascii_case(detail))
        {
            let i = self
                .nodes
                .iter()
                .position(|n| n.record.name == name)
                .ok_or(SPANS)?;
            self.nodes[i].declare(s, span, at)?;
            self.current = Some(i);
        }
        Ok(())
    }
}

fn field_index(detail: &str) -> Option<usize> {
    Some(match detail {
        "requirement id" | "requirement element type" => 0,
        "requirement text" | "requirement doc ref" => 1,
        "requirement risk" => 2,
        "requirement verify method" => 3,
        _ => return None,
    })
}

struct RelationshipSpans<'a> {
    links: std::slice::IterMut<'a, Link>,
    current: Option<&'a mut Link>,
}

impl RelationshipSpans<'_> {
    fn bind(&mut self, s: &str, detail: &str, span: Span, at: Span) -> Result<(), String> {
        match detail {
            "requirement relationship" => {
                let item = self.links.next().ok_or(SPANS)?;
                item.line = drawing::entry_line(s, span).ok_or(SPANS)?;
                item.verb = at;
                self.current = Some(item);
            }
            "requirement relationship source" => {
                self.current.as_mut().ok_or(SPANS)?.source = identifier(s, at)
            }
            "requirement relationship target" => {
                self.current.as_mut().ok_or(SPANS)?.target = identifier(s, at)
            }
            _ => return Err(SPANS.to_owned()),
        }
        Ok(())
    }
}
