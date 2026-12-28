//! Restrict editable spans to independent statements. In Mermaid, check the
//! resulting scope graph against the parser's actual states and transitions.
use super::*;
use regex::{Captures, Regex};
use std::{collections::HashMap, sync::LazyLock};

static EDGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"^([\w.-]+|\[\*\])\s*(-+(?:left-|right-|down-|up-)?[>])\s*([\w.-]+|\[\*\])(?:\s*:\s*(.*))?$"
).unwrap()
});
static DECL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^state\s+(?:"([^"]+)"\s+as\s+)?([\w.-]+)(?:\s*(<<choice>>|\{))?$"#).unwrap()
});
static BARE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([\w.-]+)(?:\s*:\s*(.+))?$").unwrap());

fn span(c: &Captures<'_>, i: usize, offset: usize) -> Option<Range<usize>> {
    c.get(i).map(|m| offset + m.start()..offset + m.end())
}

impl Scope {
    fn node(&mut self, id: &str) -> usize {
        if let Some(j) = self.states.iter().position(|n| n.id == id) {
            return j;
        }
        let (shape, label) = match id {
            FIRST => (Shape::Start, "Start"),
            LAST => (Shape::End, "Finish"),
            _ => (Shape::Round, id),
        };
        self.states.push(State {
            id: id.into(),
            label: label.into(),
            shape,
            declaration: None,
            caption: None,
            nested: None,
        });
        self.states.len() - 1
    }
    fn edge(&mut self, c: Captures<'_>, offset: usize, line: Range<usize>) {
        let from = self.node(if &c[1] == "[*]" { FIRST } else { &c[1] });
        let to = self.node(if &c[3] == "[*]" { LAST } else { &c[3] });
        let text = span(&c, 4, offset).unwrap_or(offset + c[0].len()..offset + c[0].len());
        self.transitions.push(Transition {
            from,
            to,
            line,
            event: c.get(4).map_or("", |m| m.as_str()).to_string(),
            start: span(&c, 1, offset).unwrap(),
            end: span(&c, 3, offset).unwrap(),
            text,
        });
    }
    fn declare(
        &mut self,
        id: &str,
        label: Option<&str>,
        line: Range<usize>,
        caption: Option<Range<usize>>,
    ) -> Result<usize, String> {
        let node = self.node(id);
        let n = &mut self.states[node];
        if n.declaration.is_some() {
            return Err(format!(
                "State {id} has several declarations. Edit its descriptions in Source."
            ));
        }
        n.declaration = Some(line);
        n.caption = caption;
        n.label = label.unwrap_or(id).to_string();
        Ok(node)
    }
    fn map_id(&self, index: usize) -> String {
        let scope = if self.parent.is_none() {
            "root"
        } else {
            &self.name
        };
        match self.states[index].id.as_str() {
            FIRST => format!("{scope}_start"),
            LAST => format!("{scope}_end"),
            id => id.into(),
        }
    }
}

impl Document {
    pub(super) fn read(f: Format, s: &str) -> Result<Self, String> {
        let plant = f == Format::Plantuml;
        let mut doc = Self {
            plant,
            scopes: vec![Scope {
                plant,
                indent: if plant { String::new() } else { "    ".into() },
                tail: s.len(),
                ..Default::default()
            }],
            active: 0,
            name: String::new(),
            event: String::new(),
            rename: String::new(),
            note: None,
            walk: None,
        };
        doc.index(s)?;
        if !plant {
            doc.verify(s)?;
        }
        for scope in &mut doc.scopes {
            scope.arrange();
        }
        Ok(doc)
    }
    fn index(&mut self, s: &str) -> Result<(), String> {
        let mut started = self.plant && !s.contains("@startuml");
        let mut count = 0;
        let mut multiline = false;
        let comment = if self.plant { "'" } else { "%%" };
        for (t, offset, line) in statements(s) {
            let t = t.trim_start_matches('\u{feff}');
            if t.starts_with("@startuml") || matches!(t, "stateDiagram" | "stateDiagram-v2") {
                if started {
                    return Err("Use Source for multiple diagrams.".into());
                }
                started = true;
                self.scopes[0].head = line.end;
                continue;
            }
            if !started || t.is_empty() || t.starts_with(comment) {
                continue;
            }
            if multiline {
                multiline = !matches!(t, "end note" | "endnote");
                continue;
            }
            if t.starts_with("note ") {
                multiline = !t.contains(':');
                continue;
            }
            if t == "@enduml" {
                self.scopes[0].tail = line.start;
                continue;
            }
            count += 1;
            if count > 512 {
                return Err("State canvas supports up to 512 statements.".into());
            }
            self.statement(t, offset, line, s)?;
        }
        if self.active != 0 || multiline || !started {
            return Err("Complete the state diagram in Source.".into());
        }
        Ok(())
    }
    fn statement(
        &mut self,
        t: &str,
        offset: usize,
        line: Range<usize>,
        s: &str,
    ) -> Result<(), String> {
        let plant = self.plant;
        let scope = &mut self.scopes[self.active];
        if scope.states.len() > 96 || scope.transitions.len() > 256 {
            return Err("Open Source for scopes above 96 states or 256 transitions.".into());
        }
        if scope.states.is_empty() {
            scope.indent = s[line.start..offset].into();
        }
        match t {
            "}" => {
                scope.tail = line.start;
                self.active = scope.parent.ok_or("Unmatched state boundary.")?;
            }
            "direction LR"
            | "direction TB"
            | "direction TD"
            | "left to right direction"
            | "top to bottom direction" => {
                scope.direction = Some(offset..offset + t.len());
                scope.horizontal = matches!(t, "direction LR" | "left to right direction");
            }
            _ if t.starts_with("state ") => return self.declaration(t, offset, line),
            _ if t.contains("->") => {
                let c = EDGE
                    .captures(t)
                    .ok_or("Use Source for compound or styled transitions.")?;
                if !event_ok(c.get(4).map_or("", |m| m.as_str())) {
                    return Err("Use Source for inline comments or formatted events.".into());
                }
                scope.edge(c, offset, line);
            }
            _ if t.contains(['{', '}']) => {
                return Err("Use Source to edit this state boundary.".into());
            }
            _ => {
                if let Some(c) = BARE.captures(t)
                    && (!plant || c.get(2).is_some())
                {
                    scope.declare(
                        &c[1],
                        c.get(2).map(|m| m.as_str()),
                        line,
                        span(&c, 2, offset),
                    )?;
                }
            }
        }
        Ok(())
    }
    fn declaration(&mut self, t: &str, offset: usize, line: Range<usize>) -> Result<(), String> {
        let c = DECL
            .captures(t)
            .ok_or("Use Source for this state declaration.")?;
        let child = self.scopes.len();
        let scope = &mut self.scopes[self.active];
        let head = line.end;
        let node = scope.declare(
            &c[2],
            c.get(1).map(|m| m.as_str()),
            line,
            span(&c, 1, offset),
        )?;
        match c.get(3).map(|m| m.as_str()) {
            Some("<<choice>>") => scope.states[node].shape = Shape::Diamond,
            Some("{") => {
                scope.states[node].nested = Some(child);
                let indent = format!("{}    ", scope.indent);
                self.scopes.push(Scope {
                    plant: self.plant,
                    name: c[2].into(),
                    head,
                    parent: Some(self.active),
                    indent,
                    ..Default::default()
                });
                self.active = child;
            }
            _ => {}
        }
        Ok(())
    }
    fn verify(&self, s: &str) -> Result<(), String> {
        let Model::State(model) = mermaid_source::parse(s)? else {
            return Err("Expected a state diagram.".into());
        };
        let mut ids = HashMap::new();
        let mut edges = Vec::new();
        for scope in &self.scopes {
            for i in 0..scope.states.len() {
                if ids.insert(scope.map_id(i), scope).is_some() {
                    return Err("Use Source for transitions between nested groups.".into());
                }
            }
            for e in &scope.transitions {
                edges.push((scope.map_id(e.from), scope.map_id(e.to)));
            }
        }
        for n in &model.nodes {
            if n.shape == "note" {
                continue;
            }
            let scope = ids
                .remove(&n.id)
                .ok_or("Use Source for this state construct.")?;
            if scope.parent.map(|_| scope.name.as_str()) != n.parent_id.as_deref() {
                return Err("State groups differ from the rendered diagram.".into());
            }
        }
        let mut actual: Vec<_> = model
            .edges
            .into_iter()
            .filter(|e| !e.classes.contains("note-edge"))
            .map(|e| (e.start, e.end))
            .collect();
        actual.sort();
        edges.sort();
        if !ids.is_empty() || actual != edges {
            return Err("Use Source for unsupported state or transition syntax.".into());
        }
        Ok(())
    }
}
