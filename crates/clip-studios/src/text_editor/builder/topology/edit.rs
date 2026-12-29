//! Token edits against one immutable source revision. Other declarations,
//! alignment hints and prose retain their exact spelling and line endings.
use super::*;

fn label(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else {
        format!("[{text}]")
    }
}

fn changed_label(s: &str, span: Option<&Span>, text: &str) -> String {
    let Some(span) = span.filter(|_| !text.is_empty()) else {
        return label(text);
    };
    let raw = &s[span.clone()];
    let mut core = trimmed(raw, 1..raw.len() - 1);
    if let Some(q @ ('"' | '\'')) = raw[core.clone()].chars().next()
        && core.len() >= 2
        && raw[core.clone()].ends_with(q)
    {
        core = core.start + 1..core.end - 1;
        return replace(raw, core, &text.replace(q, &format!("\\{q}")));
    }
    replace(raw, core, text)
}

fn label_problem(text: &str) -> Option<&'static str> {
    if text.contains(['[', ']', '\n', '\r', '\u{60}']) || text.contains("%%") {
        Some("Use Source for brackets, markup or comments.")
    } else if !text.is_empty() && text.trim().is_empty() {
        Some("Enter a caption or clear the field.")
    } else {
        None
    }
}

impl Link {
    fn connector(&self, s: &str, new: &Connection) -> String {
        let mut raw = s[self.stroke.clone()].to_owned();
        if self.connection.title != new.title {
            if let Some(range) = self.title.as_ref().filter(|_| !new.title.is_empty()) {
                raw.replace_range(
                    range.start - self.stroke.start..range.end - self.stroke.start,
                    &changed_label(s, Some(range), &new.title),
                );
            } else if let (Some(start), Some(end)) = (raw.find('-'), raw.rfind('-')) {
                raw.replace_range(start..=end, &format!("-{}-", label(&new.title)));
            }
        }
        if self.connection.arrows[1] != new.arrows[1] {
            if new.arrows[1] {
                raw.push('>');
            } else {
                raw.pop();
            }
        }
        if self.connection.arrows[0] != new.arrows[0] {
            if new.arrows[0] {
                raw.insert(0, '<');
            } else {
                raw.remove(0);
            }
        }
        raw
    }
}

fn valid_id(id: &str) -> bool {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    id.starts_with(word)
        && id.ends_with(word)
        && id.chars().all(|c| word(c) || c == '-')
        && !matches!(
            id,
            "architecture-beta"
                | "group"
                | "service"
                | "junction"
                | "in"
                | "align"
                | "row"
                | "column"
        )
        && !id.starts_with("title")
        && !id.starts_with(['T', 'B', 'L', 'R'])
}

impl Badge {
    fn problem(&self) -> Option<&'static str> {
        if self.text
            && (self.name.trim().is_empty()
                || self.name.chars().count() > 8
                || self.name.contains(['"', '\'', '\\', '\r', '\n']))
        {
            return Some("Use one to eight letters or symbols without quotes.");
        }
        None
    }

    fn change(&self, s: &str, span: Option<&Span>) -> String {
        if self.text
            && let Some(old) = span
        {
            if let Some(q @ ('\'' | '"')) = s[old.clone()].chars().next() {
                return format!("{q}{}{q}", self.name);
            }
            if s[..old.start].ends_with(char::is_whitespace) {
                return format!("\"{}\"", self.name);
            }
        }
        self.syntax()
    }

    fn syntax(&self) -> String {
        if self.name.is_empty() {
            String::new()
        } else if self.text {
            format!(" \"{}\"", self.name)
        } else {
            format!("({})", self.name)
        }
    }
}

impl Network {
    pub(super) fn part_problem(&self, index: usize, part: &Part) -> Option<&'static str> {
        let old = &self.nodes[index].part;
        if part.id != old.id {
            if !valid_id(&part.id) {
                return Some(
                    "Use an ID such as app, db_2 or web-api. Avoid reserved words and initial L, R, T or B.",
                );
            }
            if self.find(&part.id).is_some() {
                return Some("That ID is already in use.");
            }
        }
        if part.parent != old.parent {
            if self.inside(part.parent, index) {
                return Some("A group cannot contain itself.");
            }
            if part.parent.is_none() && self.has_boundary(index) {
                return Some("Clear group ends on this node's links first.");
            }
        }
        if part.badge != old.badge
            && let Some(issue) = part.badge.problem()
        {
            return Some(issue);
        }
        if part.title != old.title {
            return label_problem(&part.title);
        }
        None
    }

    fn has_boundary(&self, index: usize) -> bool {
        self.links.iter().any(|l| {
            l.connection
                .ends
                .iter()
                .zip(l.connection.boundary)
                .any(|(end, flag)| flag && end.node == index)
        })
    }

    pub(super) fn change_part(&self, s: &str, index: usize, new: &Part) -> String {
        let node = &self.nodes[index];
        let old = &node.part;
        let decl = &node.decl;
        let badge_end = decl.badge.as_ref().map_or(decl.id.end, |r| r.end);
        let title_end = decl.title.as_ref().map_or(badge_end, |r| r.end);
        // Rightmost optional fields first, including simultaneous insertions
        // at the same byte offset (bare service gaining icon, label and owner).
        let mut edits = Vec::new();
        if old.parent != new.parent {
            match (&decl.parent, new.parent) {
                (Some(span), Some(i)) => edits.push((span.clone(), self.nodes[i].part.id.clone())),
                (Some(span), None) => edits.push((title_end..span.end, String::new())),
                (None, Some(i)) => edits.push((
                    title_end..title_end,
                    format!(" in {}", self.nodes[i].part.id),
                )),
                (None, None) => {}
            }
        }
        if old.title != new.title {
            edits.push((
                decl.title.clone().unwrap_or(badge_end..badge_end),
                changed_label(s, decl.title.as_ref(), &new.title),
            ));
        }
        if old.badge != new.badge {
            edits.push((
                decl.badge.clone().unwrap_or(decl.id.end..decl.id.end),
                new.badge.change(s, decl.badge.as_ref()),
            ));
        }
        if old.id != new.id {
            edits.push((decl.id.clone(), new.id.clone()));
            edits.extend(node.refs.iter().map(|span| (span.clone(), new.id.clone())));
        }
        patches(s, edits)
    }

    pub(super) fn link_problem(
        &self,
        old: Option<usize>,
        new: &Connection,
    ) -> Option<&'static str> {
        let previous = old.map(|i| &self.links[i].connection);
        if previous.is_none() && self.links.len() >= MAX_LINKS {
            return Some("Use Source for more than 128 links.");
        }
        if new.ends[0].node == new.ends[1].node && previous.is_none_or(|p| p.ends != new.ends) {
            return Some("Choose a different service or junction.");
        }
        for (i, pin) in new.ends.iter().enumerate() {
            if previous.is_some_and(|c| c.ends[i] == *pin) {
                continue;
            }
            if !self.free(*pin, old) {
                return Some("This port is occupied. Add a junction to branch the link.");
            }
            if new.boundary[i] && self.nodes[pin.node].part.parent.is_none() {
                return Some("Choose an element inside a group.");
            }
        }
        if previous.is_none_or(|p| p.title != new.title) {
            return label_problem(&new.title);
        }
        None
    }

    pub(super) fn change_link(&self, s: &str, index: usize, new: &Connection) -> String {
        let link = &self.links[index];
        let old = &link.connection;
        let mut edits = Vec::new();
        for i in 0..2 {
            if old.ends[i].node != new.ends[i].node {
                edits.push((
                    link.ids[i].clone(),
                    self.nodes[new.ends[i].node].part.id.clone(),
                ));
            }
            if old.boundary[i] != new.boundary[i] {
                edits.push((
                    link.flags[i].clone(),
                    if new.boundary[i] { "{group}" } else { "" }.into(),
                ));
            }
            if old.ends[i].side != new.ends[i].side {
                edits.push((link.sides[i].clone(), new.ends[i].side.code().to_string()));
            }
        }
        if old.title != new.title || old.arrows != new.arrows {
            edits.push((link.stroke.clone(), link.connector(s, new)));
        }
        patches(s, edits)
    }

    pub(super) fn fresh(&self, kind: Kind, icon: &str, parent: Option<usize>) -> Part {
        let (base, name) = match kind {
            Kind::Junction => ("hub", ""),
            Kind::Group => ("zone", "Group"),
            Kind::Service => (
                icon,
                match icon {
                    "internet" => "Internet",
                    "disk" => "Disk",
                    "cloud" => "Cloud",
                    "database" => "Database",
                    _ => "Server",
                },
            ),
        };
        let mut id = base.to_owned();
        let mut n = 1;
        while self.find(&id).is_some() {
            n += 1;
            id = format!("{base}{n}");
        }
        let title = if n == 1 || name.is_empty() {
            name.to_owned()
        } else {
            format!("{name} {n}")
        };
        Part {
            kind,
            id,
            title,
            badge: Badge {
                name: icon.into(),
                text: false,
            },
            parent,
        }
    }

    pub(super) fn add(&self, s: &str, part: &Part, from: Option<Socket>) -> String {
        let at = self
            .nodes
            .iter()
            .map(|node| node.decl.statement.line.end)
            .max()
            .unwrap_or(s.len());
        let parent = part
            .parent
            .map_or(String::new(), |i| format!(" in {}", self.nodes[i].part.id));
        let decl = format!(
            "{}{} {}{}{}{parent}",
            self.indent,
            part.kind.title().to_lowercase(),
            part.id,
            part.badge.syntax(),
            label(&part.title)
        );
        let out = insert(s, at, &decl);
        match from {
            None => out,
            Some(pin) => self.join(&out, pin, &part.id, pin.side.opposite()),
        }
    }

    pub(super) fn join(&self, s: &str, from: Socket, id: &str, side: Side) -> String {
        insert(
            s,
            s.len(),
            &format!(
                "{}{}:{} --> {}:{id}",
                self.indent,
                self.nodes[from.node].part.id,
                from.side.code(),
                side.code()
            ),
        )
    }

    pub(super) fn split(&self, s: &str, i: usize, hub: &Part) -> String {
        let link = &self.links[i];
        let [left, right] = link.connection.ends;
        let head = left.side.opposite();
        let tail = if left.side == right.side {
            SIDES[(head as usize + 1) % 4]
        } else {
            right.side.opposite()
        };
        // Keep the authored label and left arrow on the first leg and move
        // the original right endpoint (including group modifier) to the second.
        let end = link.flags[1].end;
        let stroke = &s[link.stroke.clone()];
        let center = stroke.trim_end_matches(['<', '>']).trim_end();
        let arrow = if link.connection.arrows[1] { ">" } else { "" };
        let replacement = format!(
            "{center} {}:{}{}{}{}:{} --{arrow} {}",
            head.code(),
            hub.id,
            newline(s),
            self.indent,
            hub.id,
            tail.code(),
            &s[link.sides[1].start..end]
        );
        let out = replace(s, link.stroke.start..end, &replacement);
        // A forward edge can precede all declarations.
        let membership = hub
            .parent
            .map_or(String::new(), |p| format!(" in {}", self.nodes[p].part.id));
        insert(
            &out,
            link.statement.line.start,
            &format!("{}junction {}{membership}", self.indent, hub.id),
        )
    }

    pub(super) fn remove(&self, s: &str, pick: Pick) -> Option<String> {
        let span = match pick {
            Pick::Link(i) => &self.links[i].statement.remove,
            Pick::Port(port) => {
                let node = &self.nodes[port.node];
                if !node.refs.is_empty() {
                    return None;
                }
                &node.decl.statement.remove
            }
        };
        Some(replace(s, span.clone(), ""))
    }
}

impl Connection {
    pub(super) fn new(from: Socket, to: Socket) -> Self {
        Self {
            ends: [from, to],
            arrows: [false, true],
            boundary: [false; 2],
            title: String::new(),
        }
    }
}
