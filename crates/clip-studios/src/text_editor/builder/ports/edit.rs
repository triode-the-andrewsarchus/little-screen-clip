//! Patch declarators inside their own port list. Keep comma/semicolon
//! ownership, parameter ranges, comments, surrounding HDL and other pages.
use super::*;

fn indent(s: &str, at: usize) -> &str {
    let prefix = s[..at].rsplit('\n').next().unwrap_or("");
    if prefix.trim().is_empty() && !prefix.is_empty() {
        prefix
    } else {
        "  "
    }
}

fn apply(s: &str, range: Span, mut changes: Vec<(Span, String)>) -> String {
    for (span, _) in &mut changes {
        *span = span.start - range.start..span.end - range.start;
    }
    changes.sort_by_key(|(r, _)| std::cmp::Reverse(r.end));
    patches(&s[range], changes)
}

impl Declaration {
    fn names(&self) -> Span {
        self.names[0].start..self.names.last().unwrap().end
    }
    fn one(&self, s: &str, name: &str, mut changes: Vec<(Span, String)>) -> String {
        if self.names.len() > 1 || &s[self.names()] != name {
            changes.push((self.names(), name.into()));
        }
        apply(s, self.span.clone(), changes)
    }
    /// A grouped declaration can contain multiple visible pins. Split
    /// around the edited pin, keeping siblings together on either side.
    fn substitute(&self, s: &str, pin: &Port, body: &str, sep: &str) -> Option<String> {
        if self.names.len() == 1 {
            return Some(body.into());
        }
        if self.comments {
            return None;
        }
        let i = self.names.iter().position(|r| *r == pin.span)?;
        let group = |ids: &[Span]| {
            let rest = ids.first()?.start..ids.last()?.end;
            Some(apply(
                s,
                self.span.clone(),
                vec![(self.names(), s[rest].into())],
            ))
        };
        let parts = [
            group(&self.names[..i]),
            Some(body.to_owned()),
            group(&self.names[i + 1..]),
        ];
        let gap = format!("{sep}{}{}", newline(s), indent(s, self.span.start));
        Some(parts.into_iter().flatten().collect::<Vec<_>>().join(&gap))
    }
}

impl Page {
    fn sep(&self) -> &'static str {
        if self.vhdl { ";" } else { "," }
    }
    pub fn add(&self, s: &str, form: &Form, after: Option<usize>) -> Option<String> {
        let name = form.name.trim();
        if !self.valid_name(name, None) || self.ports.len() + self.params.len() >= 512 {
            return None;
        }
        let dir = form.dir.code(self.vhdl);
        let base = if self.vhdl { "std_logic" } else { "wire" };
        let ty = form.width.datatype(base, self.vhdl, false)?;
        let line = if self.vhdl {
            format!("{name} : {dir} {ty}")
        } else {
            format!("{dir} {ty} {name}")
        };
        let group = after
            .and_then(|i| self.groups.get(i))
            .or_else(|| self.groups.last());
        let prev = group.map_or(self.body.start, |g| g.span.end);
        let at = group.and_then(|g| g.separator).map_or(prev, |at| at + 1);
        let gap = group.map_or("  ", |g| indent(s, g.span.start));
        let rest = &s[at..self.body.end];
        let first_line = rest.split(['\r', '\n']).next()?.trim();
        let tail = if first_line.starts_with("//") || first_line.starts_with("--") {
            rest.find(['\r', '\n'])? + at
        } else {
            at
        };
        let add_sep = group.is_some_and(|g| g.separator.is_none());
        let more = self.groups.last().is_some_and(|g| g.span.end > prev);
        let closing = if more { self.sep() } else { "" };
        let mut edits = vec![(tail..tail, format!("{}{gap}{line}{closing}", newline(s)))];
        if add_sep {
            edits.push((at..at, self.sep().into()));
        }
        Some(patches(s, edits))
    }

    pub fn edit(&self, s: &str, i: usize, form: &Form) -> Option<String> {
        let pin = self.ports.get(i)?;
        let decl = &self.groups[pin.group];
        let name = form.name.trim();
        let rename = pin.name != name;
        if (rename && (pin.referenced || !self.valid_name(name, Some(i))))
            || !decl.accepts(s, form.dir)
        {
            return None;
        }
        let mut edits = vec![];
        if form.dir != decl.dir {
            edits.push((decl.mode.clone(), form.dir.code(self.vhdl).into()));
        }
        if form.width != decl.width(s, self.vhdl) {
            let value = decl.resized(s, self.vhdl, &form.width)?;
            edits.push((decl.ty.clone(), value));
        }
        if edits.is_empty() {
            return rename.then(|| replace(s, pin.span.clone(), name));
        }
        let body = decl.one(s, name, edits);
        let full = decl.substitute(s, pin, &body, self.sep())?;
        Some(replace(s, decl.span.clone(), &full))
    }

    pub fn exchange(&self, s: &str, i: usize, j: usize) -> Option<String> {
        if i == j {
            return None;
        }
        let (a, b) = (&self.ports[i], &self.ports[j]);
        let (x, y) = (&self.groups[a.group], &self.groups[b.group]);
        if x.comments || y.comments {
            return None;
        }
        if a.group == b.group {
            let mut names = [a.span.clone(), b.span.clone()];
            names.sort_by_key(|r| r.start);
            return Some(swap(s, names));
        }
        let as_b = x.substitute(s, a, &y.one(s, &b.name, vec![]), self.sep())?;
        let as_a = y.substitute(s, b, &x.one(s, &a.name, vec![]), self.sep())?;
        Some(patches(
            s,
            vec![(x.span.clone(), as_b), (y.span.clone(), as_a)],
        ))
    }

    pub fn can_remove(&self, i: usize) -> bool {
        let pin = &self.ports[i];
        let decl = &self.groups[pin.group];
        self.ports.len() > 1
            && !pin.referenced
            && !decl.comments
            && (decl.names.len() > 1
                || self.sections[decl.section].heading.is_none()
                || self
                    .groups
                    .iter()
                    .any(|d| d.section == decl.section && d.span != decl.span))
    }
    pub fn remove(&self, s: &str, i: usize) -> Option<String> {
        self.can_remove(i).then_some(())?;
        let pin = &self.ports[i];
        let decl = &self.groups[pin.group];
        if decl.names.len() > 1 {
            let ids = decl
                .names
                .iter()
                .filter(|r| **r != pin.span)
                .map(|r| &s[r.clone()])
                .collect::<Vec<_>>();
            return Some(replace(s, decl.names(), &ids.join(", ")));
        }
        let mut region = decl.span.clone();
        let mut edits = vec![];
        if let Some(end) = decl.separator {
            region.end = end + 1;
        } else if let Some(at) = pin
            .group
            .checked_sub(1)
            .and_then(|j| self.groups[j].separator)
        {
            edits.push((at..at + 1, String::new()));
        }
        if let Some(full) = drawing::entry_line(s, region.clone())
            .filter(|r| s[region.end..r.end].trim().is_empty())
        {
            region = full;
        }
        edits.push((region, String::new()));
        Some(patches(s, edits))
    }

    pub fn divide(&self, s: &str, i: usize, name: &str) -> Option<String> {
        let pin = &self.ports[i];
        let group = &self.groups[pin.group];
        let section = &self.sections[group.section];
        if section.first == pin.group && section.heading.is_some()
            || !plain(name)
            || pin.span != group.names[0]
        {
            return None;
        }
        let at = group.span.start;
        let gap = indent(s, at);
        let prefix = if self.vhdl { "--#" } else { "//#" };
        let nl = newline(s);
        let before = if s[..at].rsplit('\n').next()?.trim().is_empty() {
            String::new()
        } else {
            format!("{nl}{gap}")
        };
        Some(replace(
            s,
            at..at,
            &format!("{before}{prefix} {{{{group|{}}}}}{nl}{gap}", name.trim()),
        ))
    }
}

impl Section {
    pub fn rename(&self, s: &str, name: &str) -> Option<String> {
        if !plain(name) || s[self.title.clone()] == *name.trim() {
            return None;
        }
        let prefix = if self.class.end == self.title.start {
            "|"
        } else {
            ""
        };
        Some(replace(
            s,
            self.title.clone(),
            &format!("{prefix}{}", name.trim()),
        ))
    }
    pub fn merge(&self, s: &str) -> Option<String> {
        let span = self.heading.clone()?;
        let range = drawing::entry_line(s, span.clone()).unwrap_or(span);
        Some(replace(s, range, ""))
    }
}
