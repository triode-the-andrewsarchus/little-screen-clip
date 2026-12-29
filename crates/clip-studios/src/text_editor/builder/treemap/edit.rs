//! Every proposal addresses one checked revision. Number changes never
//! rewrite an untouched label, separator, class, comment or sibling.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drop {
    Into(usize),
    Exchange(usize),
}

#[derive(Debug)]
pub(super) enum Edit {
    Title(String),
    Rename(String),
    Weight(u64),
    Resize(Vec<u64>),
    Style(Option<String>),
    Add {
        name: String,
        first: Option<String>,
        value: u64,
    },
    Split(String, u64),
    Move(Drop),
    Remove,
}

type Change = Result<(String, Cursor), String>;

fn quoted(text: &str, preferred: char) -> Result<String, &'static str> {
    let name = text.trim();
    if name.is_empty()
        || name.chars().count() > 120
        || name.chars().any(char::is_control)
        || name.contains(['<', '>'])
        || name.contains("%%")
    {
        return Err("Use a short, single-line name without markup or comments.");
    }
    let quote = [preferred, '"', '\'']
        .into_iter()
        .find(|&q| !name.contains(q))
        .ok_or("Use a single quote style in the name so Mermaid can enclose it.")?;
    Ok(format!("{quote}{name}{quote}"))
}

impl Document {
    pub fn change(&self, cursor: Cursor, op: Edit) -> Change {
        let s = &self.source;
        let i = cursor.selected;
        let node = &self.nodes[i];
        let next = match op {
            Edit::Title(text) => text,
            Edit::Add { name, first, value } => return self.add(cursor.root, name, first, value),
            _ if i == 0 => return Err("Choose an item or group.".into()),
            Edit::Rename(text) => {
                let quote = char::from(s.as_bytes()[node.label.start]);
                replace(s, node.label.clone(), &quoted(&text, quote)?)
            }
            Edit::Style(class) => self.style(i, class)?,
            Edit::Weight(target) => {
                if target > weights::MAX {
                    return Err("Enter a smaller value.".into());
                }
                let mut values = self.weights.clone();
                self.distribute(&mut values, self.descendants(i), target);
                self.write_values(values)?
            }
            Edit::Resize(values) => self.write_values(values)?,
            Edit::Split(name, value) => return self.split(cursor, &name, value),
            Edit::Remove => return self.remove(cursor),
            Edit::Move(destination) => return self.relocate(cursor, destination),
        };
        Ok((next, cursor))
    }

    fn write_values(&self, mut values: Vec<u64>) -> Result<String, &'static str> {
        self.total(&mut values)?;
        let mut changes = vec![];
        for (i, node) in self.nodes.iter().enumerate() {
            if let Some(range) = &node.value
                && values[i] != self.weights[i]
            {
                changes.push((range.clone(), weights::show(values[i])));
            }
        }
        Ok(patches(&self.source, changes))
    }

    fn style(&self, i: usize, class: Option<String>) -> Result<String, &'static str> {
        let n = &self.nodes[i];
        let mut value = String::new();
        if let Some(name) = class {
            if !self.classes.contains_key(&name) {
                return Err("Declare that class in Source first.");
            }
            if let Some(token) = &n.class {
                return Ok(replace(&self.source, token.clone(), &name));
            }
            value = format!(":::{name}");
        }
        let at = n.content_end();
        let end = n.class.as_ref().map_or(at, |r| r.end);
        if end != at && !self.source[at..end].trim_start().starts_with(":::") {
            return Err("Use Source to change this class.");
        }
        Ok(replace(&self.source, at..end, &value))
    }

    fn add(&self, root: usize, name: String, first: Option<String>, value: u64) -> Change {
        let n = &self.nodes[root];
        let count = 1 + usize::from(first.is_some());
        if self.nodes.len() + count > source::LIMIT + 1 || n.depth + count > source::DEPTH {
            return Err("This group is at the editor’s size or depth limit.".into());
        }
        if value > weights::MAX - self.weights[0] {
            return Err("Use a smaller amount to keep the total within 10¹².".into());
        }
        let indent = self.indentation(root);
        let mut text = format!("{indent}{}", quoted(&name, '"')?);
        if let Some(item) = first {
            text.push_str(newline(&self.source));
            text.push_str(&indent);
            text.push_str(&self.step);
            text.push_str(&quoted(&item, '"')?);
        }
        text.push_str(&format!(": {}", weights::show(value)));
        let edited = insert(&self.source, self.block(root).end, &text);
        Ok((
            edited,
            Cursor {
                root,
                selected: n.end,
            },
        ))
    }

    fn split(&self, mut cursor: Cursor, text: &str, amount: u64) -> Change {
        let i = cursor.selected;
        let n = &self.nodes[i];
        let span = n.value.clone().ok_or("Select an item to split.")?;
        let before = self.weights[i];
        if self.nodes.len() > source::LIMIT || amount == 0 || amount >= before {
            return Err("Split into two positive amounts with room for a new item.".into());
        }
        let tag = self
            .class(i)
            .map_or(String::new(), |name| format!(":::{name}"));
        let line = format!(
            "{}{}: {}{tag}",
            n.indent,
            quoted(text, '"')?,
            weights::show(amount)
        );
        let extra = insert(&self.source, n.line.end, &line);
        cursor.selected += 1;
        Ok((
            replace(&extra, span, &weights::show(before - amount)),
            cursor,
        ))
    }

    fn remove(&self, mut cursor: Cursor) -> Change {
        let i = cursor.selected;
        let parent = self.nodes[i].parent;
        let contents = self.descendants(i);
        if !self
            .nodes
            .iter()
            .enumerate()
            .any(|(j, n)| !n.group() && !contents.contains(&j))
        {
            return Err("Keep at least one item in the treemap.".into());
        }
        let mut changes = vec![];
        for n in &self.nodes[contents] {
            let end = n.class.as_ref().map_or(n.content_end(), |r| r.end);
            let tail = self.source[end..n.line.end].trim_start();
            let span = if tail.starts_with("%%") {
                n.label.start..n.line.end - tail.len()
            } else {
                n.line.clone()
            };
            changes.push((span, String::new()));
        }
        if i == cursor.root {
            cursor.root = parent;
        }
        cursor.selected = if parent != 0 { parent } else { 1 };
        Ok((patches(&self.source, changes), cursor))
    }

    pub fn destination(&self, from: usize, on: usize) -> Option<Drop> {
        let item = &self.nodes[from];
        let target = &self.nodes[on];
        if from == 0 || on == item.parent || self.descendants(from).contains(&on) {
            None
        } else if target.group() {
            Some(Drop::Into(on))
        } else if item.parent == target.parent {
            Some(Drop::Exchange(on))
        } else {
            Some(Drop::Into(target.parent))
        }
    }

    fn relocate(&self, mut cursor: Cursor, what: Drop) -> Change {
        let i = cursor.selected;
        let n = &self.nodes[i];
        let count = self.descendants(i).len();
        let span = self.movable(i)?;
        let edited = match what {
            Drop::Exchange(j) => {
                let peer = &self.nodes[j];
                if j == 0 || n.parent != peer.parent || n.indent != peer.indent || i == j {
                    return Err("Exchange siblings with matching indentation.".into());
                }
                cursor.selected = if i < j { peer.end - count } else { j };
                if i == cursor.root {
                    cursor.root = n.parent;
                }
                swap(&self.source, [span, self.movable(j)?])
            }
            Drop::Into(parent) => {
                self.validate_move(i, parent)?;
                let target = &self.nodes[parent];
                let at = self.block(parent).end;
                cursor.selected = if target.end >= n.end {
                    target.end - count
                } else {
                    target.end
                };
                if !self.descendants(cursor.root).contains(&parent) {
                    cursor.root = if i < parent { parent - count } else { parent };
                }
                drawing::move_lines(&self.source, span, at, &n.indent, &self.indentation(parent))?
            }
        };
        Ok((edited, cursor))
    }

    fn validate_move(&self, i: usize, parent: usize) -> Result<(), &'static str> {
        if self.destination(i, parent) != Some(Drop::Into(parent)) {
            return Err("Choose another group outside this branch.");
        }
        let depth = self.nodes[self.descendants(i)]
            .iter()
            .map(|x| x.depth)
            .max()
            .unwrap();
        if depth - self.nodes[i].depth + self.nodes[parent].depth + 1 > source::DEPTH {
            return Err("Choose a shallower destination.");
        }
        Ok(())
    }

    // Whole branches can contain comments. Never carry unrelated style or
    // metadata statements along when moving a branch elsewhere.
    fn movable(&self, i: usize) -> Result<Range<usize>, &'static str> {
        let span = self.block(i);
        let mut at = span.start;
        for n in &self.nodes[self.descendants(i)] {
            let gap = &self.source[at..n.line.start];
            if gap
                .lines()
                .map(str::trim)
                .any(|t| !t.is_empty() && !t.starts_with("%%"))
            {
                return Err("Use Source to move groups interleaved with metadata.");
            }
            at = n.line.end;
        }
        Ok(span)
    }
}
