//! Operations on BlockDiag statements. Endpoints follow authored order,
//! including reverse arrows. Removing the last use keeps the implicit node
//! and any membership granted by the containing group.
use super::*;

type Edit<T = String> = Result<T, &'static str>;

/// A structural rewrite must not move a comment from one segment to another.
/// Gaps between tokens can include delimiters but no comment introducers.
pub(in crate::text_editor::builder::graph) fn clean(e: &Entry, s: &str) -> bool {
    let mut cursor = e.span.start;
    e.terms.iter().chain(&e.options).all(|term| {
        let gap = &s[cursor..term.start];
        cursor = term.end;
        !gap.contains(['/', '#'])
    }) && !s[cursor..e.span.end].contains(['/', '#'])
}

fn separator(source: &str, entry: &Entry) -> String {
    let line = source[..entry.span.start].rsplit('\n').next().unwrap_or("");
    if line.trim().is_empty() {
        format!(";{}{line}", newline(source))
    } else {
        "; ".to_owned()
    }
}

fn mentions(entry: &Entry, s: &str, id: &str) -> bool {
    entry.assignment(s).is_none()
        && entry.term(s, 0) != Some("class")
        && entry
            .terms
            .iter()
            .step_by(2)
            .any(|r| native::literal(&s[r.clone()]) == id)
}

impl Regions {
    /// Match identifiers, not substrings in labels, comments or keywords.
    /// A separate membership, edge or multi-declaration needs Source.
    pub(in crate::text_editor::builder::graph) fn removable_node(
        &self,
        s: &str,
        node: &Node,
    ) -> Option<Range<usize>> {
        if !self.lanes && self.owners.len() < 2 {
            return None;
        }
        let mut declarations = self
            .doc
            .entries
            .iter()
            .filter(|e| mentions(e, s, &node.key));
        let e = declarations.next()?;
        let line = node.line.as_ref()?;
        (e.terms.len() == 1
            && declarations.next().is_none()
            && clean(e, s)
            && e.removable(s) == *line)
            .then(|| line.clone())
    }

    fn statement(&self, link: &Link) -> Edit<&Entry> {
        self.doc
            .entries
            .iter()
            .find(|e| e.span == link.range)
            .ok_or("Choose a connection in the current source.")
    }

    fn needs_node(&self, s: &str, e: &Entry, id: &str) -> bool {
        !self.doc.entries.iter().any(|candidate| {
            candidate.span != e.span
                && (e.owner == 0 || e.owner == candidate.owner)
                && mentions(candidate, s, id)
        })
    }

    pub(super) fn remove_link(&self, s: &str, link: &Link) -> Edit {
        let e = self.statement(link)?;
        let line = link
            .line
            .clone()
            .ok_or("Split the statement before removing a link.")?;
        if !clean(e, s) {
            return Err("Remove this commented statement in Source.");
        }
        let mut keep: Vec<&str> = Vec::new();
        for r in e.terms.iter().step_by(2) {
            let raw = &s[r.clone()];
            let id = native::literal(raw);
            if self.needs_node(s, e, &id) && !keep.iter().any(|v| native::literal(v) == id) {
                keep.push(raw);
            }
        }
        if keep.is_empty() {
            Ok(replace(s, line, ""))
        } else {
            Ok(replace(s, e.span.clone(), &keep.join(&separator(s, e))))
        }
    }

    pub(super) fn split(&self, s: &str, link: &Link) -> Edit {
        let e = self.statement(link)?;
        if !clean(e, s) {
            return Err("Use Source to place the comments when splitting.");
        }
        let suffix = &s[e.terms.last().unwrap().end..e.span.end];
        let sep = separator(s, e);
        let mut out = String::new();
        let mut start = 0;
        let mut groups = vec![];
        let mut operators = vec![];
        for i in (1..e.terms.len()).step_by(2) {
            let op = &s[e.terms[i].clone()];
            if op != "," {
                groups.push(&e.terms[start..i]);
                operators.push(op);
                start = i + 1;
            }
        }
        groups.push(&e.terms[start..]);
        for (pair, op) in groups.windows(2).zip(operators) {
            for a in pair[0].iter().step_by(2) {
                for b in pair[1].iter().step_by(2) {
                    if !out.is_empty() {
                        out.push_str(&sep);
                    }
                    if s.len() - e.span.len()
                        + out.len()
                        + a.len()
                        + b.len()
                        + suffix.len()
                        + op.len()
                        + 2
                        > 256 * 1024
                    {
                        return Err("Splitting would exceed the editable size limit.");
                    }
                    out.push_str(&format!("{} {op} {}{suffix}", &s[a.clone()], &s[b.clone()]));
                }
            }
        }
        Ok(replace(s, e.span.clone(), &out))
    }
}

impl Graph {
    pub(super) fn reattach(&self, s: &str, i: usize, side: usize, to: usize) -> Edit {
        let m = self.regions.as_ref().unwrap();
        let link = &self.links[i];
        let e = m.statement(link)?;
        if link.line.is_none() {
            return Err("Split this statement before moving an endpoint.");
        }
        let (a, b) = link.arrow.endpoints(link.from, link.to);
        let mut ends = [a, b];
        let old = ends[side];
        if old == to {
            return Err("Already connected here.");
        }
        ends[side] = to;
        if ends[0] == ends[1] {
            return Err("Choose a different node for each end.");
        }
        if self
            .links
            .iter()
            .any(|other| other.arrow.endpoints(other.from, other.to) == (ends[0], ends[1]))
        {
            return Err("That pair already shares a connection.");
        }
        if e.owner > 0 && m.owners[to].area != Some(e.owner - 1) {
            return Err("This statement belongs to a group or lane. Choose a member.");
        }
        let mut changes = vec![(e.terms[2 * side].clone(), self.nodes[to].id.clone())];
        if a != b && m.needs_node(s, e, &self.nodes[old].key) {
            let at = e.span.start;
            changes.push((
                at..at,
                format!("{}{}", &s[e.terms[2 * side].clone()], separator(s, e)),
            ));
        }
        Ok(patches(s, changes))
    }

    pub(in crate::text_editor::builder::graph) fn insert_step(
        &self,
        s: &str,
        i: usize,
    ) -> Edit<(String, String)> {
        let m = self.regions.as_ref().unwrap();
        let link = &self.links[i];
        let e = m.statement(link)?;
        if e.terms.iter().any(|r| &s[r.clone()] == ",") {
            return Err("Split this fan-out before inserting a node.");
        }
        let op = link
            .operator
            .clone()
            .ok_or("Select a single line segment.")?;
        let raw = &s[op.clone()];
        let id = self.next_id(s);
        let area = e.owner.checked_sub(1).or(m.owners[link.from].area);
        let node = self.declare(&id, self.name.trim());
        let edits = vec![
            (op, format!("{raw} {id} {raw}")),
            m.append(s, area, node.trim()),
        ];
        Ok((id, patches(s, edits)))
    }
}
