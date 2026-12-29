//! A D2 path is relative to a lexical scope. Rewriting a key or moving a
//! node updates exactly those tokens which resolved to it, including column
//! references and quoted aliases. Source lines and comments stay in place.
use super::*;

type Span = Range<usize>;

pub(super) struct Usage {
    object: Port,
    scope: Option<usize>,
    key: Span,
    path: Span,
}

pub(super) struct Ends {
    scope: Option<usize>,
    paths: [Span; 2],
}

impl Ends {
    pub(super) fn read(scope: Option<usize>, edge: &d2_source::Edge) -> Result<Self, String> {
        fn span(parts: &[Part]) -> Result<Span, String> {
            let first = parts.first().ok_or("Missing D2 endpoint")?;
            let last = parts.last().unwrap();
            Ok(first.range.start..last.range.end)
        }
        Ok(Self {
            scope,
            paths: [span(&edge.left)?, span(&edge.right)?],
        })
    }
}

impl Tools {
    pub(super) fn reference(
        &mut self,
        object: usize,
        scope: Option<usize>,
        start: usize,
        key: Span,
    ) {
        self.references.push(Usage {
            object: object.into(),
            scope,
            path: start..key.end,
            key,
        });
    }

    pub(super) fn index_ports(&mut self, ports: &[Port]) {
        for r in &mut self.references {
            r.object = ports[r.object.node];
            r.scope = r.scope.map(|i| ports[i].node);
        }
        // Consecutive chain segments share the intermediate endpoint.
        self.references.sort_by_key(|r| r.key.start);
        self.references.dedup_by_key(|r| r.key.start);
        for edge in &mut self.edges {
            edge.ends.scope = edge.ends.scope.map(|i| ports[i].node);
        }
    }

    pub(super) fn first_use(&self, port: Port) -> Option<Span> {
        self.references
            .iter()
            .find(|r| r.object == port)
            .map(|r| r.key.clone())
    }
    fn complete(&self) -> bool {
        self.omitted == 0 && !self.indirect
    }
}

impl Graph {
    fn ancestry(&self, scope: Option<usize>) -> Vec<usize> {
        let mut path = Vec::new();
        let mut next = scope;
        while let Some(parent) = next {
            path.push(parent);
            next = self.nodes[parent].parent;
        }
        path.reverse();
        path
    }

    fn owner(&self, port: Port) -> Option<usize> {
        if port.row.is_some() {
            Some(port.node)
        } else {
            self.nodes[port.node].parent
        }
    }

    fn spelling(&self, port: Port) -> &str {
        let node = self.endpoint(port);
        self.owner(port)
            .map_or(&node.id, |i| &node.id[self.nodes[i].id.len() + 1..])
    }

    // Never split a textual identifier at ".". A quoted component can
    // include dots and a member can be addressed from an ancestor map.
    fn relative(&self, scope: Option<usize>, owner: Option<usize>, leaf: &str) -> String {
        let at = self.ancestry(scope);
        let to = self.ancestry(owner);
        let common = at.iter().zip(&to).take_while(|(a, b)| a == b).count();
        let mut result = "_.".repeat(at.len() - common);
        for &id in &to[common..] {
            result.push_str(self.spelling(id.into()));
            result.push('.');
        }
        result.push_str(leaf);
        result
    }

    pub(super) fn reparent(
        &self,
        s: &str,
        i: usize,
        parent: Option<usize>,
    ) -> Result<(String, String), &'static str> {
        let original = &self.nodes[i];
        if !self.d2.complete() {
            return Err("Indirect references require moving this node in Source.");
        }
        if original.parent == parent || parent == Some(i) {
            return Err("Choose another group or drop on empty paper to move to the root.");
        }
        if self.nodes.iter().any(|n| n.parent == Some(i)) {
            return Err("Move one node at a time. Keep nested groups in Source.");
        }
        if parent.is_some_and(|p| self.nodes[p].table(s)) {
            return Err("Tables and classes can contain only fields.");
        }
        if self
            .nodes
            .iter()
            .any(|n| n.parent == parent && n.key.eq_ignore_ascii_case(&original.key))
        {
            return Err("The destination already has an item with this key.");
        }
        let port = i.into();
        let refs = &self.d2.references;
        if refs
            .iter()
            .any(|r| r.scope == Some(i) && r.object.node != i)
        {
            return Err("This declaration contains a reference to its enclosing scope.");
        }
        let paths = refs.iter().filter(|r| r.object == port).map(|r| {
            (
                r.path.clone(),
                self.relative(r.scope, parent, &s[r.key.clone()]),
            )
        });
        let changes = bounded_edits(s, paths)
            .ok_or("Moving these references exceeds the D2 canvas limit.")?;
        let next = self.relative(None, parent, self.spelling(port));
        Ok((next, patches(s, changes)))
    }

    pub(super) fn rename_member(
        &self,
        s: &str,
        port: Port,
        name: &str,
    ) -> Option<Vec<(Span, String)>> {
        let (node, row) = (port.node, port.row?);
        if !self.d2.complete() || !member_name(name) || self.endpoint(port).key == name {
            return None;
        }
        if self.nodes[node]
            .members
            .iter()
            .enumerate()
            .any(|(i, m)| i != row && m.key.eq_ignore_ascii_case(name))
        {
            return None;
        }
        let edits = self
            .d2
            .references
            .iter()
            .filter(|r| r.object == port)
            .map(|r| {
                let key = &s[r.key.clone()];
                let next = if simple_identifier(name)
                    && !key.starts_with(['"', '\''])
                    && !d2_source::reserved(name)
                {
                    name.into()
                } else {
                    quoted_text(name)
                };
                (r.key.clone(), next)
            });
        bounded_edits(s, edits)
    }

    pub(super) fn removable_d2(&self, s: &str, port: Port) -> Option<Span> {
        let entry = self.endpoint(port);
        if !self.d2.complete() || !entry.members.is_empty() {
            return None;
        }
        if port.row.is_none() && self.nodes.iter().any(|n| n.parent == Some(port.node)) {
            return None;
        }
        let span = standalone(s, entry.line.as_ref()?)?;
        self.d2
            .references
            .iter()
            .filter(|r| r.object == port)
            .all(|r| span.contains(&r.key.start))
            .then_some(span)
    }

    fn chain(&self, i: usize) -> Range<usize> {
        let (mut first, mut end) = (i, i + 1);
        while first > 0 && self.links[first - 1].range == self.links[i].range {
            first -= 1;
        }
        while end < self.links.len() && self.links[end].range == self.links[i].range {
            end += 1;
        }
        first..end
    }

    pub(in crate::text_editor::builder::graph) fn editable_ends(&self, i: usize) -> [bool; 2] {
        if self.links[i].operator.is_none() {
            return [false; 2];
        }
        let chain = self.chain(i);
        [i == chain.start, i + 1 == chain.end]
    }

    pub(super) fn rewire(&self, s: &str, i: usize, side: usize, to: Port) -> Option<String> {
        let link = &self.links[i];
        let [a, b] = link.ports();
        let (left, right) = link.arrow.endpoints(a, b);
        if !self.editable_ends(i)[side] || [left, right][side] == to {
            return None;
        }
        let ends = &self.d2.edges[i].ends;
        let path = &ends.paths[side];
        let address = self.relative(ends.scope, self.owner(to), self.spelling(to));
        (s[path.clone()] != address).then(|| replace(s, path.clone(), &address))
    }

    pub(super) fn split(&self, s: &str, i: usize) -> Option<String> {
        let link = &self.links[i];
        link.operator.as_ref()?;
        let range = &link.range;
        let line = standalone(s, range)?;
        if !self.d2.edges[i].shared || s[range.clone()].contains(['\r', '\n']) {
            return None;
        }
        let group = self.chain(i);
        let entries = &self.d2.edges[group];
        let prefix = &s[range.start..entries.first()?.ends.paths[0].start];
        let suffix = &s[entries.last()?.ends.paths[1].end..range.end];
        let separator = format!("{}{}", newline(s), &s[line.start..range.start]);
        let mut pieces = String::new();
        for entry in entries {
            let [a, b] = &entry.ends.paths;
            let run = &s[a.start..b.end];
            if !pieces.is_empty() {
                pieces.push_str(&separator);
            }
            pieces.push_str(prefix);
            pieces.push_str(run);
            pieces.push_str(suffix);
            if s.len() - range.len() + pieces.len() > d2_source::MAX_BYTES {
                return None;
            }
        }
        Some(replace(s, range.clone(), &pieces))
    }
}

// A short alias can occur thousands of times. Count replacements as
// they are generated so a long qualified path cannot multiply the input.
fn bounded_edits(
    source: &str,
    edits: impl Iterator<Item = (Span, String)>,
) -> Option<Vec<(Span, String)>> {
    let mut bytes = source.len();
    let mut changes = Vec::new();
    let mut end = 0;
    for (range, text) in edits {
        if range.start < end {
            return None;
        }
        end = range.end;
        bytes = bytes.checked_sub(range.len())? + text.len();
        if bytes > d2_source::MAX_BYTES {
            return None;
        }
        changes.push((range, text));
    }
    (!changes.is_empty()).then_some(changes)
}

pub(super) fn member_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|v| v.is_alphanumeric() || " ._+-#(),:[]".contains(v))
}
