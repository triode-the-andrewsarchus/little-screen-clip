//! Every gesture produces one checked revision. Cursor indices survive that
//! revision only after the shared validator has accepted the same proposal.
use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Cursor {
    pub selected: usize,
    root: usize,
    folded: Vec<usize>,
    details: bool,
    again: Option<usize>,
}

impl Cursor {
    fn capture(tree: &Tree) -> Self {
        let folded = tree
            .topics
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.folded.then_some(i))
            .collect();
        Self {
            selected: tree.selected,
            root: tree.root,
            folded,
            details: tree.details,
            again: None,
        }
    }

    /// Translate old preorder positions through a splice. Inserted topics
    /// use an empty source range and a deleted branch has no destination.
    fn splice(&mut self, old: Range<usize>, at: Option<usize>) {
        let count = old.len().max(1);
        let remap = |i: usize| {
            if old.contains(&i) {
                return at.map(|dest| dest + (i - old.start));
            }
            let rest = if i >= old.end { i - old.len() } else { i };
            Some(if at.is_some_and(|dest| rest >= dest) {
                rest + count
            } else {
                rest
            })
        };
        self.root = remap(self.root).unwrap_or(0);
        self.folded = self.folded.iter().copied().filter_map(remap).collect();
        if let Some(index) = at {
            self.selected = index;
        }
    }
}

pub(super) enum Change<'a> {
    Add {
        sibling: bool,
        name: &'a str,
        form: usize,
        again: bool,
    },
    Rename(&'a str),
    Shape(usize),
    Move {
        from: usize,
        parent: usize,
    },
    Reorder(bool),
    Promote,
    Remove,
}

type Edit<T> = Result<T, &'static str>;

fn label(name: &str, form: usize, quoted: bool) -> Edit<String> {
    let text = name.trim();
    if text.is_empty() || text.chars().count() > 180 {
        return Err("Enter a topic of up to 180 characters.");
    }
    if text.chars().any(char::is_control)
        || text.contains(['"', '<', '>', '\\', '\u{60}'])
        || text.contains("%%")
    {
        return Err("Use Source for markup, quotes or comments.");
    }
    let delimiters = text.contains(['[', ']', '(', ')', '{', '}']) || text.starts_with("::");
    if form == 0 && delimiters {
        return Err("Choose a shape to use brackets in a topic.");
    }
    Ok(
        if !quoted && (delimiters || form == 1 && text.starts_with('-')) {
            format!("\"{text}\"")
        } else {
            text.into()
        },
    )
}

impl Topic {
    pub(super) fn can_shape(&self, form: usize) -> bool {
        if self.form == 0 && self.text.is_none() {
            return false;
        }
        if form == 0 {
            return self.id.is_empty()
                && self.text.as_ref() == Some(&self.payload)
                && label(&self.name, 0, false).is_ok();
        }
        // Preserve quotation and Markdown delimiters exactly, including
        // whitespace. Avoid treating an ambiguous delimiter as a new token.
        !(form == 1 && self.name.starts_with('-') && self.text.as_ref() == Some(&self.payload))
    }
    fn reshape(&self, s: &str, form: usize) -> Edit<String> {
        if !self.can_shape(form) {
            return Err("Keep an explicit shape to preserve the topic ID or quoted label.");
        }
        let (_, open, close) = FORMS[form];
        Ok(patches(
            s,
            vec![
                (
                    self.body.start + self.id.len()..self.payload.start,
                    open.into(),
                ),
                (self.payload.end..self.body.end, close.into()),
            ],
        ))
    }
    fn rename(&self, s: &str, name: &str) -> Edit<String> {
        let span = self.text.clone().ok_or("Edit rich labels in Source.")?;
        let title = label(name, self.form, span != self.payload)?;
        Ok(replace(s, span, &title))
    }
}

impl Tree {
    pub(super) fn restore(&mut self, cursor: Cursor) {
        if cursor.selected >= self.topics.len() || cursor.root >= self.topics.len() {
            return;
        }
        self.details = cursor.details;
        self.root = cursor.root;
        for i in cursor.folded {
            if let Some(n) = self.topics.get_mut(i) {
                n.folded = !n.children.is_empty();
            }
        }
        self.jump(cursor.selected);
        if let Some(form) = cursor.again {
            self.open(Intent::Sibling);
            if let Some(draft) = &mut self.editor {
                draft.form = form;
            }
        }
    }

    pub(super) fn submit(
        &mut self,
        s: &str,
        view: &mut View,
        change: Change<'_>,
    ) -> Option<String> {
        match self.apply(s, change) {
            Ok((text, cursor)) if text != s => {
                view.focus = serde_json::to_string(&cursor).ok();
                self.editor = None;
                Some(text)
            }
            Ok(_) => {
                self.editor = None;
                self.reveal = true;
                None
            }
            Err(error) => {
                self.note = Some(error.into());
                None
            }
        }
    }

    pub(super) fn apply(&self, s: &str, change: Change<'_>) -> Edit<(String, Cursor)> {
        let mut cursor = Cursor::capture(self);
        let topic = &self.topics[self.selected];
        let changed = match change {
            Change::Add {
                sibling,
                name,
                form,
                again,
            } => {
                cursor.again = again.then_some(form);
                let title = label(name, form, false)?;
                let (_, open, close) = FORMS[form];
                self.add(s, &mut cursor, sibling, &format!("{open}{title}{close}"))?
            }
            Change::Rename(name) => topic.rename(s, name)?,
            Change::Shape(form) => topic.reshape(s, form)?,
            Change::Move { from, parent } => self.graft(s, &mut cursor, from, parent, None)?,
            Change::Promote => {
                let after = topic.parent.ok_or("The root has no parent.")?;
                let parent = self.topics[after]
                    .parent
                    .ok_or("This topic is already on the first level.")?;
                self.graft(s, &mut cursor, self.selected, parent, Some(after))?
            }
            Change::Reorder(later) => self.reorder(s, &mut cursor, later)?,
            Change::Remove => self.remove(s, &mut cursor)?,
        };
        Ok((changed, cursor))
    }

    fn child_indent(&self, parent: usize) -> String {
        let topic = &self.topics[parent];
        match topic.children.last() {
            Some(&child) => self.topics[child].indent.clone(),
            None => format!("{}{}", topic.indent, self.step),
        }
    }
    fn add(&self, s: &str, cursor: &mut Cursor, sibling: bool, title: &str) -> Edit<String> {
        if self.topics.len() >= LIMIT {
            return Err("The map already has 256 topics.");
        }
        let anchor = &self.topics[self.selected];
        let indent = if sibling {
            anchor
                .parent
                .ok_or("The central topic cannot have siblings.")?;
            anchor.indent.clone()
        } else {
            self.child_indent(self.selected)
        };
        cursor.splice(anchor.end..anchor.end, Some(anchor.end));
        let draft = insert(s, anchor.branch.end, &format!("{indent}{title}"));
        Ok(with_ending(s, draft))
    }

    pub(super) fn target(&self, from: usize, to: usize) -> Edit<()> {
        let moving = &self.topics[from];
        if from == 0 {
            return Err("The central topic is the root. Move a branch instead.");
        }
        if (from..moving.end).contains(&to) {
            return Err("A topic cannot move inside its own branch.");
        }
        if moving.parent == Some(to) {
            return Err("This is already the parent. Use Earlier or Later to change branch order.");
        }
        Ok(())
    }

    fn graft(
        &self,
        s: &str,
        cursor: &mut Cursor,
        from: usize,
        to: usize,
        after: Option<usize>,
    ) -> Edit<String> {
        self.target(from, to)?;
        let item = &self.topics[from];
        let anchor = &self.topics[after.unwrap_or(to)];
        let indent = if after.is_some() {
            anchor.indent.clone()
        } else {
            self.child_indent(to)
        };
        let lines = s[item.branch.clone()].lines().count();
        if indent
            .len()
            .saturating_sub(item.indent.len())
            .saturating_mul(lines)
            > 256 * 1024
        {
            return Err("This move would require too much indentation.");
        }
        let out = drawing::move_lines(
            s,
            item.branch.clone(),
            anchor.branch.end,
            &item.indent,
            &indent,
        )?;
        let count = if from < anchor.end {
            item.end - from
        } else {
            0
        };
        cursor.splice(from..item.end, Some(anchor.end - count));
        Ok(with_ending(s, out))
    }

    fn reorder(&self, s: &str, cursor: &mut Cursor, later: bool) -> Edit<String> {
        let other = self
            .neighbor(later)
            .ok_or("No adjacent sibling in that direction.")?;
        let item = &self.topics[self.selected];
        let peer = &self.topics[other];
        if item.indent != peer.indent {
            return Err("Align sibling indentation in Source before reordering.");
        }
        let at = if later {
            self.selected + peer.end - other
        } else {
            other
        };
        cursor.splice(self.selected..item.end, Some(at));
        Ok(swap(s, [item.branch.clone(), peer.branch.clone()]))
    }

    fn remove(&self, s: &str, cursor: &mut Cursor) -> Edit<String> {
        let item = &self.topics[self.selected];
        let parent = item.parent.ok_or("Keep the root of the mind map.")?;
        if s[item.branch.clone()].contains("%%") {
            return Err("Remove this branch in Source to place its comments.");
        }
        cursor.splice(self.selected..item.end, None);
        cursor.selected = parent;
        Ok(with_ending(s, replace(s, item.branch.clone(), "")))
    }
}

/// Shared line helpers emit complete lines. Keep an intentionally
/// unterminated final line when the affected block is at EOF.
fn with_ending(s: &str, mut output: String) -> String {
    if !s.ends_with('\n') && output.ends_with('\n') {
        output.pop();
        if output.ends_with('\r') {
            output.pop();
        }
    }
    output
}
