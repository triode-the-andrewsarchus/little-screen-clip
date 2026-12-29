//! Endpoint, role and label changes share the original source coordinate
//! space. Neither an inline constraint nor a multiplicity owns the line.
use super::*;

const SHARED: &str = "This connection shares its declaration. Edit that part in Source.";
const INCOMPLETE: &str = "Choose a source and a destination.";
const DUPLICATE: &str = "These endpoints already have this connection.";
const SELECT_COLUMN: &str = "Select a column at each end of this reference.";

impl Draft {
    fn ends(&self) -> Result<[Port; 2], &'static str> {
        let [Some(a), Some(b)] = self.targets else {
            return Err(INCOMPLETE);
        };
        Ok([a, b])
    }

    fn link_label(&self, language: Language) -> &str {
        let label = self.label.trim();
        if language == Er && label.is_empty() {
            "has"
        } else {
            label
        }
    }

    fn operator(&self, language: Language) -> Revision {
        let mut text = self.style.clone();
        for (side, value) in self.values.iter().enumerate() {
            if !value.is_empty() {
                let role = role_text(language, value)?;
                text = if side == 0 {
                    format!("{role} {text}")
                } else {
                    format!("{text} {role}")
                };
            }
        }
        Ok(text)
    }
}

impl Schema {
    pub(in super::super) fn revise_link(&self, s: &str, i: usize) -> Revision {
        let e = &self.document.links[i];
        let d = &self.draft;
        let [a, b] = d.ends()?;
        self.check_link(a, b, d, Some(i))?;
        let mut edits = Vec::new();
        if e.style != d.style {
            edits.push((e.token.clone().ok_or(SHARED)?, d.style.clone()));
        }
        if e.label != d.label {
            edits.push(e.caption_edit(s, self.language, d.label.trim())?);
        }
        for (side, p) in [a, b].into_iter().enumerate() {
            if p != [e.from, e.to][side] {
                edits.push((e.targets[side].clone().ok_or(SHARED)?, self.endpoint(p)));
            }
            if d.values[side] != e.values[side] {
                edits.push(e.role_edit(s, self.language, side, d.values[side].trim())?);
            }
        }
        let keep = self.implicit_declarations(s, e, &[a.node, b.node]);
        if !keep.is_empty() {
            let at = e.remove.as_ref().ok_or(SHARED)?.start;
            edits.push((at..at, keep));
        }
        apply(s, edits)
    }

    pub(in super::super) fn remove_link(&self, s: &str, i: usize) -> Option<String> {
        let e = &self.document.links[i];
        let span = e.remove.clone()?;
        // A Nomnoml connection owns only the gap between two boxes. The
        // boxes themselves may contain class definitions on this same line.
        if self.language == Nomnoml {
            return Some(replace(s, span, newline(s)));
        }
        Some(replace(s, span, &self.implicit_declarations(s, e, &[])))
    }

    // A class or entity first mentioned on this very arrow must not
    // disappear when one of the endpoints moves to another card.
    fn implicit_declarations(&self, s: &str, e: &Link, retained: &[usize]) -> String {
        if !matches!(self.language, Classes | Plant | Er) {
            return String::new();
        }
        let span = e.remove.as_ref().unwrap_or(&e.source);
        let mut text = String::new();
        for node in [e.from.node, e.to.node] {
            let g = &self.document.groups[node];
            if retained.contains(&node) || !g.references.iter().all(|r| span.contains(&r.start)) {
                continue;
            }
            let name = self.endpoint(node.into());
            let header = self.language.declaration(&name, "class");
            text.push_str(&header);
            text.push_str(newline(s));
            if e.from.node == e.to.node {
                break;
            }
        }
        text
    }

    pub(in super::super) fn new_link(&self, s: &str) -> Revision {
        let [a, b] = self.draft.ends()?;
        self.join(s, a, b)
    }

    pub(in super::super) fn join(&self, s: &str, from: Port, to: Port) -> Revision {
        self.connect(s, from, to, &self.draft)
    }

    pub(in super::super) fn connect(
        &self,
        s: &str,
        mut from: Port,
        mut to: Port,
        draft: &Draft,
    ) -> Revision {
        if self.language == Network {
            return self.share_host(s, from, to);
        }
        if self.language != Db {
            from.row = None;
            to.row = None;
        }
        self.check_link(from, to, draft, None)?;
        let op = draft.operator(self.language)?;
        let mut text = self.language.connection(
            &self.endpoint(from),
            &self.endpoint(to),
            &op,
            draft.link_label(self.language),
        )?;
        if matches!(self.language, Classes | Er) {
            let margin = self
                .document
                .links
                .first()
                .map(|e| &s[line(s, &e.source).start..e.source.start])
                .filter(|prefix| prefix.trim().is_empty())
                .unwrap_or("    ");
            text.insert_str(0, margin);
        }
        Ok(insert(s, self.document.end, &text))
    }

    fn check_link(
        &self,
        from: Port,
        to: Port,
        draft: &Draft,
        except: Option<usize>,
    ) -> Result<(), &'static str> {
        if from == to
            && except.is_none_or(|i| self.document.links[i].from != self.document.links[i].to)
        {
            return Err("Choose a different endpoint.");
        }
        if self.language == Db {
            let a = self.member(from).ok_or(SELECT_COLUMN)?;
            let b = self.member(to).ok_or(SELECT_COLUMN)?;
            if !a.kind.eq_ignore_ascii_case(&b.kind) {
                return Err("Choose columns with matching types.");
            }
        }
        if except.is_none() && self.document.links.len() >= MAX_LINKS {
            return Err(LIMIT);
        }
        for (i, e) in self.document.links.iter().enumerate() {
            if except == Some(i) || e.other(from) != Some(to) {
                continue;
            }
            if self.language == Db || e.same_role(self.language, from, draft) {
                return Err(DUPLICATE);
            }
        }
        Ok(())
    }

    fn share_host(&self, s: &str, from: Port, to: Port) -> Revision {
        let host = self
            .member(from)
            .ok_or("Choose a host to share between networks.")?;
        let target = &self.document.groups[to.node];
        if target.fields.iter().any(|f| f.name == host.name) {
            return Err("This network already contains the host.");
        }
        let Insertion::Section(section) = target.insertion else {
            return Err(SHARED);
        };
        let area = &self.document.network.as_ref().ok_or(SHARED)?.sections[section];
        let token = host.identifier.clone().ok_or(SHARED)?;
        let name = if s[..token.start].ends_with('"') {
            format!(r#""{}""#, host.name)
        } else {
            host.name.clone()
        };
        let (slot, body) = area.insertion(s, &format!("{name};"));
        Ok(replace(s, slot, &body))
    }
}

impl Language {
    fn connection(self, a: &str, b: &str, op: &str, label: &str) -> Revision {
        ensure_text(label)?;
        let base = format!("{a} {op} {b}");
        Ok(match self {
            Db => format!("Ref: {base}"),
            Entities if !label.is_empty() => format!(r#"{base} {{label: "{label}"}}"#),
            Er => format!(r#"{base} : "{label}""#),
            Nomnoml => format!("[{a}] {op} [{b}]"),
            Classes | Plant if !label.is_empty() => format!("{base} : {label}"),
            _ => base,
        })
    }
}

fn role_text(language: Language, value: &str) -> Revision {
    ensure_text(value)?;
    if language == Nomnoml {
        if value.contains(['|', '-']) {
            return Err("Keep box and arrow delimiters out of end labels.");
        }
        return Ok(value.into());
    }
    Ok(format!(r#""{value}""#))
}

impl Link {
    fn same_role(&self, language: Language, from: Port, draft: &Draft) -> bool {
        if self.style != draft.style || self.label != draft.link_label(language) {
            return false;
        }
        if self.from == from {
            return self.values == draft.values;
        }
        // Opposite directed associations can coexist. For an undirected
        // line compare both labels against their actual target.
        matches!(self.style.as_str(), "--" | "-" | "..")
            && self.values[0] == draft.values[1]
            && self.values[1] == draft.values[0]
    }

    fn role_edit(
        &self,
        s: &str,
        language: Language,
        side: usize,
        value: &str,
    ) -> Result<Patch, &'static str> {
        let role = role_text(language, value)?;
        let op = self.token.clone().ok_or(SHARED)?;
        if let Some(r) = &self.numbers[side] {
            if !value.is_empty() {
                return Ok((r.clone(), role));
            }
            let gap = if side == 0 {
                r.start..op.start
            } else {
                op.end..r.end
            };
            return Ok((gap, String::new()));
        }
        let gap = if side == 0 {
            op.start..op.start
        } else {
            op.end..op.end
        };
        let text = if side == 0 {
            format!("{role} ")
        } else {
            format!(" {role}")
        };
        if s.get(gap.clone()).is_none() {
            return Err(SHARED);
        }
        Ok((gap, text))
    }

    fn caption_edit(
        &self,
        s: &str,
        language: Language,
        value: &str,
    ) -> Result<Patch, &'static str> {
        ensure_text(value)?;
        let span = self.caption.clone().ok_or(SHARED)?;
        let target = self.targets[1].as_ref().ok_or(SHARED)?;
        if language == Entities {
            return Ok(erd_label(s, Some(span), target.end, value));
        }
        if language == Er {
            if value.is_empty() {
                return Err("Mermaid ER relationships need a role.");
            }
            return Ok((span, format!(r#""{value}""#)));
        }
        if value.is_empty() {
            return Ok((
                target.end..self.source.end.min(line_end(s, span.end)),
                String::new(),
            ));
        }
        if span.is_empty() {
            return Ok((span, format!(" : {value}")));
        }
        Ok((span, value.into()))
    }
}

fn line_end(s: &str, at: usize) -> usize {
    s[at..].find(['\n', '\r']).map_or(s.len(), |n| at + n)
}
