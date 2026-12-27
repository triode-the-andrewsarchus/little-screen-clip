//! Positions are stored in the order of declarations, not absolute x/y.
//! Swapping occupied cells keeps unrelated whitespace and comments anchored.
//! Moving to a hole leaves an explicit gap so other blocks keep their places.
use super::*;

type Change = (Range<usize>, String);

fn indent(s: &str, at: usize) -> &str {
    let line = s[..at].rsplit('\n').next().unwrap_or_default();
    &line[..line.len() - line.trim_start().len()]
}

fn width(n: usize) -> String {
    if n <= 1 {
        String::new()
    } else {
        format!(":{n}")
    }
}

fn gap(n: usize) -> String {
    format!("space{}", width(n))
}

fn surround(value: &str, before: usize, after: usize) -> String {
    let mut result = value.to_string();
    if before > 0 {
        result = format!("{} {result}", gap(before))
    }
    if after > 0 {
        result.push(' ');
        result.push_str(&gap(after))
    }
    result
}

fn erase(s: &str, r: Range<usize>) -> Change {
    let mut target = r.clone();
    if let Some(line) = drawing::entry_line(s, r.clone())
        && s[r.end..line.end].trim().is_empty()
    {
        target = line;
    } else if s[r.end..].starts_with(' ') {
        target.end += 1
    }
    (target, String::new())
}

fn after_patch(s: &str, end: usize, prefix: &str, value: &str) -> Change {
    let tail = s[end..].split('\n').next().unwrap_or("").trim();
    if tail.is_empty() || tail.starts_with("%%") {
        let nl = newline(s);
        if let Some(n) = s[end..].find('\n') {
            let at = end + n + 1;
            (at..at, format!("{prefix}{value}{nl}"))
        } else {
            (s.len()..s.len(), format!("{nl}{prefix}{value}"))
        }
    } else {
        (end..end, format!(" {value}"))
    }
}

pub(super) fn after(s: &str, end: usize, prefix: &str, value: &str) -> String {
    patches(s, vec![after_patch(s, end, prefix, value)])
}

fn member(r: &Range<usize>, container: &Range<usize>) -> bool {
    r.start >= container.start && r.end <= container.end
}

impl Grid {
    pub(super) fn indent(&self, s: &str, i: usize) -> String {
        let item = &self.items[i];
        if let Some(&j) = item.children.first() {
            let child = self.items[j].extent.start;
            if s[item.token.whole.end..child].contains('\n') {
                return indent(s, child).into();
            }
        }
        format!("{}  ", indent(s, item.extent.start))
    }

    fn unlinked(&self, s: &str, edge: &Link) -> Change {
        let mut retained = vec![];
        for (i, range) in edge.ends.into_iter().zip(&edge.tokens) {
            let first = &self.items[i].token;
            if range.start == first.whole.start || range.len() > first.name.len() {
                retained.push(&s[range.clone()]);
            }
        }
        if retained.is_empty() {
            erase(s, edge.extent())
        } else {
            (edge.extent(), retained.join(" "))
        }
    }

    pub(super) fn remove_link(&self, s: &str, i: usize) -> String {
        patches(s, vec![self.unlinked(s, &self.links[i])])
    }

    // When edges also declare nodes, make the equivalent independent tokens
    // once during background indexing. Renaming, styling or deleting a link
    // still works against the original document, without moving anything.
    pub(in super::super) fn separate(&self, s: &str) -> Result<Option<(String, Grid)>, String> {
        let last = self.items.iter().map(|i| i.extent.end).max().unwrap_or(0);
        let interleaved = self.links.iter().any(|l| {
            l.tokens[0].start < last
                || l.ends
                    .into_iter()
                    .zip(&l.tokens)
                    .any(|(i, t)| t.len() > self.items[i].token.name.len())
        });
        if !interleaved {
            return Ok(None);
        }
        let changes = self.links.iter().map(|l| self.unlinked(s, l)).collect();
        let text = patches(s, changes);
        let pad = self.indent(s, 0);
        let links = self
            .links
            .iter()
            .map(|l| {
                format!(
                    "{pad}{} {} {}",
                    l.data.start,
                    &s[l.marker.clone()],
                    l.data.end
                )
            })
            .collect::<Vec<_>>();
        let text = insert(&text, text.len(), &links.join(newline(s)));
        let check = Self::read(&text)?;
        if !self.same_layout(&check) {
            return Err(
                "Separate block declarations and links in Source to edit this layout.".into(),
            );
        }
        Ok(Some((text, check)))
    }

    fn same_layout(&self, other: &Self) -> bool {
        self.items.len() == other.items.len()
            && self.links.len() == other.links.len()
            && self.items.iter().zip(&other.items).all(|(a, b)| {
                a.parent == b.parent
                    && a.data.label == b.data.label
                    && a.span == b.span
                    && a.cols == b.cols
                    && a.data.block_type == b.data.block_type
                    && (!a.named() || a.data.id == b.data.id)
            })
    }

    pub(in super::super) fn fits(&self, i: usize, place: Place) -> bool {
        let item = &self.items[i];
        let owner = &self.items[place.parent(self)];
        if item.gap() || owner.cols.is_some_and(|max| item.span > max) {
            return false;
        }
        match place {
            Place::Tail(parent, _) => !member(&self.items[parent].extent, &item.extent),
            Place::Beside(j, _) | Place::Gap(j, _) => !member(&self.items[j].extent, &item.extent),
            Place::Swap(j) => {
                let next = &self.items[j];
                !member(&item.extent, &next.extent)
                    && !member(&next.extent, &item.extent)
                    && self.items[item.parent].cols.is_none_or(|n| next.span <= n)
            }
        }
    }

    fn put(&self, s: &str, place: Place, value: &str, span: usize) -> Change {
        let owner = place.parent(self);
        match place {
            Place::Gap(j, n) => {
                let item = &self.items[j];
                (
                    item.extent.clone(),
                    surround(value, n, item.span.saturating_sub(n + span)),
                )
            }
            Place::Tail(i, n) => {
                let item = &self.items[i];
                let end = item
                    .children
                    .last()
                    .map(|&j| self.items[j].extent.end)
                    .or_else(|| item.columns.as_ref().map(|r| r.end))
                    .unwrap_or(item.token.whole.end);
                after_patch(s, end, &self.indent(s, i), &surround(value, n, 0))
            }
            Place::Beside(i, after) => {
                let item = &self.items[i];
                let prefix = self.indent(s, owner);
                if after {
                    return after_patch(s, item.extent.end, &prefix, value);
                }
                let at = item.extent.start;
                let join = if s[..at]
                    .rsplit('\n')
                    .next()
                    .is_none_or(|part| part.trim().is_empty())
                {
                    format!("{}{prefix}", newline(s))
                } else {
                    " ".into()
                };
                (at..at, format!("{value}{join}"))
            }
            Place::Swap(i) => (self.items[i].extent.clone(), value.into()),
        }
    }

    fn move_to(&self, s: &str, i: usize, place: Place) -> Option<String> {
        if !self.fits(i, place) {
            return None;
        }
        let item = &self.items[i];
        if let Place::Swap(j) = place {
            return Some(swap(s, [item.extent.clone(), self.items[j].extent.clone()]));
        }
        let from = item.extent.clone();
        let to = self.put(s, place, &s[from.clone()], item.span);
        let vacate = if matches!(place, Place::Beside(..)) {
            erase(s, from)
        } else {
            (from, gap(item.span))
        };
        if to.0.start >= vacate.0.start && to.0.start < vacate.0.end {
            return None;
        }
        Some(patches(s, vec![vacate, to]))
    }

    fn detach(&self, s: &str, i: usize, unpack: bool) -> Vec<Change> {
        let item = &self.items[i];
        let deleted = |j: usize| j == i || !unpack && member(&self.items[j].extent, &item.extent);
        let mut changes = vec![];
        let mut ids = std::collections::HashSet::new();
        for edge in &self.links {
            if edge.ends.into_iter().any(deleted) {
                changes.push(erase(s, edge.extent()))
            }
        }
        for (j, node) in self.items.iter().enumerate().filter(|(j, _)| deleted(*j)) {
            ids.insert(node.data.id.as_str());
            // References belonging to a link have already been removed
            // along with that link. Keep every patch disjoint.
            for token in &node.repeated {
                if !self
                    .links
                    .iter()
                    .any(|l| l.ends.contains(&j) && member(&token.whole, &l.extent()))
                {
                    changes.push(erase(s, token.whole.clone()))
                }
            }
        }
        changes.extend(self.directives.iter().filter_map(|r| r.without(s, &ids)));
        changes
    }

    fn remove(&self, s: &str, i: usize, unpack: bool) -> Option<String> {
        let item = &self.items[i];
        let (inside, mut other): (Vec<_>, Vec<_>) = self
            .detach(s, i, unpack)
            .into_iter()
            .partition(|(range, _)| member(range, &item.extent));
        if unpack {
            // Strip just this container's layout instructions. Descendant
            // grids, comments and unrelated class/style directives survive.
            let body = item.token.whole.end..item.extent.end - 3;
            let mut changes = inside;
            changes.extend(item.column_lines.iter().cloned().map(|r| erase(s, r)));
            for (r, _) in &mut changes {
                if !member(r, &body) {
                    return None;
                }
                *r = r.start - body.start..r.end - body.start;
            }
            let text = patches(&s[body], changes);
            other.push((item.extent.clone(), text.trim().to_owned()));
        } else {
            other.push(erase(s, item.extent.clone()))
        }
        Some(patches(s, other))
    }

    fn nest(&self, s: &str, owner: usize, header: &str, body: &str, cols: usize) -> String {
        let prefix = self.indent(s, owner);
        let nl = newline(s);
        format!("block:{header}{nl}{prefix}  columns {cols}{nl}{prefix}  {body}{nl}{prefix}end")
    }

    fn add_item(
        &self,
        s: &str,
        place: Place,
        new: New,
        text: &str,
        n: usize,
        split: Option<usize>,
    ) -> (String, String) {
        let id = self.fresh(if new == New::Group { "group" } else { "item" });
        let header = match new {
            New::Shape(k) => format!("{id}{}{}", STENCILS[k].markup(text), width(n)),
            New::Gap => gap(n),
            New::Group => {
                let head = if text == "Group" {
                    format!("{id}{}", width(n))
                } else {
                    format!("{id}[\"{text}\"]{}", width(n))
                };
                self.nest(s, place.parent(self), &head, "space:2", 2)
            }
        };
        let mut changes = vec![self.put(s, place, &header, n)];
        if let Some(k) = split {
            let edge = &self.links[k];
            let marker = edge.marker(s);
            let second = format!("{id} {marker} {}", edge.data.end);
            let origin = indent(s, edge.tokens[0].start);
            changes.push((
                edge.tokens[1].clone(),
                format!("{id}{}{origin}{second}", newline(s)),
            ));
        }
        (patches(s, changes), id)
    }
}

impl Blocks {
    pub(super) fn arrange(
        &mut self,
        original: &str,
        view: &mut View,
        command: Command,
    ) -> Option<String> {
        use Command::*;
        let (grid, s) = self.structural(original);
        let mut focus = None;
        let mut next = None;
        let draft = match command {
            Add(place, new, v, n, split) => {
                let (text, id) = grid.add_item(s, place, new, v.trim(), n, split);
                if new != New::Gap {
                    next = Some(id)
                }
                text
            }
            Move(i, place) => {
                focus = Some(i.into());
                grid.move_to(s, i, place)?
            }
            Span(i, n) => {
                focus = Some(i.into());
                let item = &grid.items[i];
                if !item.named() && !item.gap() {
                    let id = grid.fresh("group");
                    next = Some(id.clone());
                    replace(s, item.token.width.clone(), &format!(":{id}{}", width(n)))
                } else {
                    replace(s, item.token.width.clone(), &width(n))
                }
            }
            Duplicate(i) => {
                let item = &grid.items[i];
                let name = grid.fresh("item");
                let copy = format!("{}{}", name, &s[item.token.name.end..item.extent.end]);
                next = Some(name);
                patches(
                    s,
                    vec![grid.put(s, Place::Beside(i, true), &copy, item.span)],
                )
            }
            Group(i) => {
                let item = &grid.items[i];
                let id = grid.fresh("group");
                let header = format!("{id}{}", width(item.span));
                let wrapped =
                    grid.nest(s, item.parent, &header, &s[item.extent.clone()], item.span);
                next = Some(id);
                replace(s, item.extent.clone(), &wrapped)
            }
            Unpack(i) => grid.remove(s, i, true)?,
            Delete(Pick::Port(port)) => grid.remove(s, port.node, false)?,
            _ => return None,
        };
        if draft == s {
            return None;
        }
        let proposal = self.finish(original, view, draft, focus);
        if next.is_some() {
            view.focus = next
        }
        proposal
    }
}

impl Directive {
    fn without(&self, s: &str, removed: &std::collections::HashSet<&str>) -> Option<Change> {
        let retained = self
            .targets
            .iter()
            .map(|r| &s[r.clone()])
            .filter(|id| !removed.contains(id))
            .collect::<Vec<_>>();
        if retained.len() == self.targets.len() {
            return None;
        }
        if retained.is_empty() {
            return Some(erase(s, self.line.clone()));
        }
        Some((
            self.targets.first()?.start..self.targets.last()?.end,
            retained.join(","),
        ))
    }
}
