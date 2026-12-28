//! Patches refer to one immutable revision. Names in comments, values and
//! class definitions do not participate in an identifier rename.
use super::*;

type Changes = Vec<(Span, String)>;

fn token(text: &str, quoted: bool) -> String {
    let reserved = matches!(
        text.to_ascii_lowercase().as_str(),
        "direction" | "style" | "class" | "classdef" | "acctitle" | "accdescr"
    );
    if quoted || reserved || !simple_identifier(text) {
        format!("\"{text}\"")
    } else {
        text.to_owned()
    }
}

fn value(text: &str, previous: &str, nl: &str) -> String {
    let v = text.replace('\n', nl);
    if previous.starts_with('"')
        || text.contains(['#', '%', '\n'])
        || previous.is_empty() && text.contains(' ')
    {
        format!("\"{v}\"")
    } else {
        v
    }
}

fn patch_name(s: &str, changes: &mut Changes, at: &Span, name: &str) {
    changes.push((at.clone(), token(name, s[at.clone()].starts_with('"'))));
}

impl Plan {
    fn indent<'a>(&self, s: &'a str) -> &'a str {
        self.nodes.first().map_or("    ", |n| {
            &s[n.declaration.block.start..n.declaration.keyword.start]
        })
    }

    pub(super) fn orient(&self, s: &str, direction: &str) -> String {
        if let Some(at) = &self.direction_token {
            return replace(s, at.clone(), direction);
        }
        let after = mermaid_header(s).map_or(s.len(), |(_, r)| r.end);
        insert(
            s,
            after,
            &format!("{}direction {direction}", self.indent(s)),
        )
    }

    pub(super) fn validate(&self, old: Option<usize>, r: &Record) -> Result<(), &'static str> {
        let previous = old.map(|i| &self.nodes[i].record);
        if self
            .nodes
            .iter()
            .enumerate()
            .any(|(i, n)| Some(i) != old && n.record.name == r.name)
        {
            return Err("This name is in use. Choose another name.");
        }
        if !r.element()
            && !r.values[0].is_empty()
            && previous.is_none_or(|p| p.values[0] != r.values[0])
            && self.nodes[..self.requirements]
                .iter()
                .any(|n| n.record.values[0] == r.values[0])
        {
            return Err("Another requirement uses this ID.");
        }
        r.validate_fields(previous)
    }

    pub(super) fn duplicate(&self, old: Option<usize>, r: Relation) -> bool {
        self.links
            .iter()
            .enumerate()
            .any(|(i, e)| Some(i) != old && e.relation == r)
    }

    pub(super) fn relationship(&self, s: &str, old: Option<usize>, relation: Relation) -> String {
        let Relation { from, to, verb } = relation;
        let Some(link) = old.map(|i| &self.links[i]) else {
            return self.append_link(s, self.name(from), verb, self.name(to));
        };
        let mut changes = vec![];
        if link.relation.from != from {
            patch_name(s, &mut changes, &link.source, self.name(from));
        }
        if link.relation.to != to {
            patch_name(s, &mut changes, &link.target, self.name(to));
        }
        if link.relation.verb != verb {
            changes.push((link.verb.clone(), verb.to_owned()));
        }
        patches(s, changes)
    }

    fn append_link(&self, s: &str, from: &str, verb: &str, to: &str) -> String {
        let line = format!(
            "{}{} - {verb} -> {}",
            self.indent(s),
            token(from, true),
            token(to, true)
        );
        insert(s, s.len(), &line)
    }

    pub(super) fn create(&self, s: &str, r: &Record, attach: Option<(&str, usize)>) -> String {
        let nl = newline(s);
        let indent = self.indent(s);
        let mut text = format!("{indent}{} {} {{{nl}", r.keyword(), token(&r.name, true));
        for ((key, _), field) in r.fields().iter().zip(&r.values) {
            if !field.is_empty() {
                text.push_str(&format!("{indent}    {key}: {}{nl}", value(field, "", nl)));
            }
        }
        text.push_str(&format!("{indent}}}"));
        let out = insert(s, s.len(), &text);
        if let Some((verb, to)) = attach {
            self.append_link(&out, &r.name, verb, self.name(to))
        } else {
            out
        }
    }

    fn rename(&self, s: &str, i: usize, name: &str, changes: &mut Changes) {
        let node = &self.nodes[i];
        patch_name(s, changes, &node.declaration.name, name);
        for &k in &node.incoming {
            patch_name(s, changes, &self.links[k].target, name)
        }
        for &k in &node.outgoing {
            patch_name(s, changes, &self.links[k].source, name)
        }
        for (target, at) in self.directives.iter().flat_map(|d| &d.targets) {
            if target == &node.record.name {
                patch_name(s, changes, at, name)
            }
        }
    }

    pub(super) fn revise(&self, s: &str, i: usize, draft: &Record) -> String {
        let n = &self.nodes[i];
        let d = &n.declaration;
        let mut changes = vec![];
        if n.record.name != draft.name {
            self.rename(s, i, &draft.name, &mut changes);
        }
        if n.record.kind != draft.kind {
            changes.push((d.keyword.clone(), draft.keyword().to_owned()));
        }
        let indent = d.indent(s);
        let nl = newline(s);
        let mut add = String::new();
        for (k, (key, _)) in draft.fields().iter().enumerate() {
            let text = &draft.values[k];
            if text == &n.record.values[k] {
                continue;
            }
            if text.is_empty() {
                for at in &d.values[k] {
                    changes.push(clear_field(s, at));
                }
            } else if let Some(at) = d.values[k].last() {
                changes.push((at.clone(), value(text, &s[at.clone()], nl)));
            } else {
                add.push_str(&format!("{indent}{key}: {}{nl}", value(text, "", nl)));
            }
        }
        if !add.is_empty() {
            changes.push((d.close..d.close, add));
        }
        patches(s, changes)
    }

    pub(super) fn remove(&self, s: &str, pick: Pick) -> String {
        let i = match pick {
            Pick::Link(k) => return replace(s, self.links[k].line.clone(), ""),
            Pick::Port(p) => p.node,
        };
        let n = &self.nodes[i];
        let mut changes = vec![(n.declaration.block.clone(), String::new())];
        for l in &self.links {
            if l.relation.from == i || l.relation.to == i {
                changes.push((l.line.clone(), String::new()));
            }
        }
        for d in &self.directives {
            d.remove(&n.record.name, &mut changes);
        }
        patches(s, changes)
    }
}

impl Declaration {
    fn indent(&self, s: &str) -> String {
        if let Some(v) = self.values.iter().flatten().next() {
            let line = s[..v.start].rsplit('\n').next().unwrap_or_default();
            return line[..line.len() - line.trim_start().len()].into();
        }
        format!("{}    ", &s[self.block.start..self.keyword.start])
    }
}

fn clear_field(s: &str, value: &Span) -> (Span, String) {
    let from = s[..value.start].rfind('\n').map_or(0, |i| i + 1);
    let end = s[value.end..]
        .find('\n')
        .map_or(s.len(), |i| value.end + i + 1);
    let tail = s[value.end..end].trim_start();
    let keep = if tail.is_empty() {
        String::new()
    } else {
        let field = &s[from..value.start];
        format!("{}{tail}", &field[..field.len() - field.trim_start().len()])
    };
    (from..end, keep)
}

impl Directive {
    fn remove(&self, name: &str, changes: &mut Changes) {
        let mut i = 0;
        while i < self.targets.len() {
            if self.targets[i].0 != name {
                i += 1;
                continue;
            }
            // Consume a run of repeated entries and one adjacent separator.
            let start = i;
            while i < self.targets.len() && self.targets[i].0 == name {
                i += 1;
            }
            let range = if let Some(next) = self.targets.get(i) {
                self.targets[start].1.start..next.1.start
            } else if start > 0 {
                self.targets[start - 1].1.end..self.targets[i - 1].1.end
            } else {
                self.line.clone()
            };
            changes.push((range, String::new()));
        }
    }
}

impl Record {
    fn validate_fields(&self, previous: Option<&Record>) -> Result<(), &'static str> {
        let name = self.name.as_str();
        if name.trim().is_empty() || name.trim() != name || name.contains(['"', '\n', '\r']) {
            return Err("Use a name without quotes or leading or trailing spaces.");
        }
        for (i, v) in self.values.iter().enumerate() {
            if previous.is_some_and(|p| p.values[i] == *v) {
                continue;
            }
            if v.contains(['"', '\r', '\0']) || v.trim() != v {
                return Err("Use values without double quotes or leading or trailing spaces.");
            }
        }
        Ok(())
    }
}
