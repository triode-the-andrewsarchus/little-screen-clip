//! Source-backed Mermaid mind maps. The renderer supplies parentage and
//! shape semantics. All selections and branch edits follow its preorder.
use super::*;
use canvas::{Pick, View};
use clip_diagrams::diagram::mermaid_source::{self, Model, families::mindmap::*};
use clip_ui::{
    buttons::ButtonRole::{Destructive, Primary, Secondary},
    icons::Icon,
};
use drawing::{Inspector, Surface};
use egui::{Key, Pos2};

mod edit;
mod gestures;
mod inspector;
mod layout;
mod panel;
mod source;
#[cfg(test)]
mod tests;
use edit::Change;
use layout::Plan;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Tree::read(s)?))
}

const LIMIT: usize = 256;
const FORMS: &[(&str, &str, &str)] = &[
    ("Text", "", ""),
    ("Round", "(", ")"),
    ("Box", "[", "]"),
    ("Circle", "((", "))"),
    ("Cloud", ")", "("),
    ("Burst", "))", "(("),
    ("Hex", "{{", "}}"),
];

struct Topic {
    name: String,
    id: String,
    parent: Option<usize>,
    children: Vec<usize>,
    depth: usize,
    ink: usize,
    form: usize,
    /// Complete topic token, its raw content (including quotes) and, when
    /// proven unambiguous, the inner editable caption.
    body: Range<usize>,
    payload: Range<usize>,
    text: Option<Range<usize>>,
    branch: Range<usize>,
    /// Exclusive upper bound of this subtree in the semantic index.
    end: usize,
    indent: String,
    icon: Option<String>,
    class: Option<String>,
    folded: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Child,
    Sibling,
    Rename,
    Remove,
}

struct Draft {
    intent: Intent,
    name: String,
    form: usize,
    focus: bool,
}

#[derive(Default)]
struct Tree {
    topics: Vec<Topic>,
    step: String,
    selected: usize,
    root: usize,
    details: bool,
    rename: String,
    drag: Option<usize>,
    note: Option<String>,
    editor: Option<Draft>,
    filter: String,
    find: bool,
    searching: bool,
    result_index: usize,
    reveal: bool,
    follow: bool,
    refit: bool,
}

impl Tree {
    fn select(&mut self, index: usize) {
        self.selected = index;
        self.rename = self.topics[index].name.clone();
        self.note = None;
        self.editor = None;
        self.follow = true;
        if !(self.root..self.topics[self.root].end).contains(&index) {
            self.root = 0;
            self.refit = true;
        }
        let mut ancestor = self.topics[index].parent;
        while let Some(i) = ancestor {
            self.topics[i].folded = false;
            ancestor = self.topics[i].parent;
        }
    }

    fn jump(&mut self, i: usize) {
        self.select(i);
        self.reveal = true;
    }

    fn isolate(&mut self, i: usize) {
        let target = if self.root == i { 0 } else { i };
        self.root = target;
        self.topics[target].folded = false;
        self.select(if target == 0 { self.selected } else { i });
        self.reveal = false;
        self.refit = true;
    }

    fn fold(&mut self, i: usize) {
        if self.topics[i].children.is_empty() {
            return;
        }
        if (i..self.topics[i].end).contains(&self.selected) {
            self.jump(i);
        }
        self.topics[i].folded = !self.topics[i].folded;
    }

    fn fold_branches(&mut self, collapse: bool) {
        if collapse {
            self.select(self.root);
        }
        let range = self.root..self.topics[self.root].end;
        for topic in &mut self.topics[range] {
            topic.folded =
                collapse && topic.parent == Some(self.root) && !topic.children.is_empty();
        }
        self.refit = true;
    }

    fn neighbor(&self, later: bool) -> Option<usize> {
        let parent = self.topics[self.selected].parent?;
        let siblings = &self.topics[parent].children;
        let pos = siblings.iter().position(|i| *i == self.selected)?;
        siblings
            .get(if later { pos + 1 } else { pos.checked_sub(1)? })
            .copied()
    }

    fn open(&mut self, intent: Intent) {
        let topic = &self.topics[self.selected];
        self.note = None;
        if intent == Intent::Rename && topic.text.is_none() {
            self.note = Some(
                "Edit rich labels in Source. Moving the branch keeps the original text.".into(),
            );
            return;
        }
        if intent == Intent::Remove && self.selected == 0 {
            self.note = Some("The central topic must stay in the map.".into());
            return;
        }
        let rename = intent == Intent::Rename;
        self.editor = Some(Draft {
            intent,
            name: if rename {
                topic.name.clone()
            } else {
                String::new()
            },
            form: if rename { topic.form } else { 0 },
            focus: true,
        });
        self.reveal = true;
    }
}

impl Surface for Tree {
    fn owns_escape(&self) -> bool {
        self.editor.is_some() || self.root != 0 || self.searching || !self.filter.is_empty()
    }

    fn cancel(&mut self) {
        if self.drag.take().is_some() {
            return;
        }
        self.note = None;
        if self.editor.take().is_some() {
            self.reveal = true;
        } else if self.searching || !self.filter.is_empty() {
            self.searching = false;
            self.filter.clear();
            self.follow = true;
            self.reveal = true;
        } else {
            self.root = 0;
            self.refit = true;
            self.follow = true;
            self.reveal = false;
        }
    }

    fn selected(&self) -> Option<Pick> {
        self.details.then(|| Pick::from(self.selected))
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(key) = view.focus.take()
            && let Ok(cursor) = serde_json::from_str(&key)
        {
            self.restore(cursor);
        }
        ui.add_space(6.);
        self.toolbar(ui, p, view);
        ui.add_space(4.);
        let edit = self.canvas(ui, s, p, view);
        if let Some(draft) = &self.editor {
            ui.small(match draft.intent {
                Intent::Remove => "Remove the branch or press Esc to cancel",
                Intent::Rename => "Enter to rename   ·   Esc to cancel",
                _ => "Enter to apply   ·   Shift+Enter for another sibling   ·   Esc to cancel",
            });
        } else if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if self.root != 0 {
            ui.small(format!(
                "{}   ·   Esc to show the full map",
                short(&self.topics[self.root].name, 32)
            ));
        } else {
            let hint = "Drag a branch to move it   ·   Tab child   ·   Enter sibling   ·   F2 rename   ·   Space fold";
            ui.small(hint).on_hover_text(concat!(
                "Arrow keys navigate the map\n",
                "F focuses a branch or returns to the full map\n",
                "Ctrl+Up or Down moves a branch among siblings\n",
                "Ctrl+Right indents under the previous sibling\n",
                "Ctrl+Left or Shift+Tab outdents one level\n",
                "Delete asks before removing a branch"
            ));
        }
        edit
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        self.inspector(ui, panel)
    }
}
