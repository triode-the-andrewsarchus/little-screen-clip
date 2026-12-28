//! Weighted Mermaid hierarchy. The editable packing keeps authored sibling
//! order, while Rendered shows the renderer's default sorting and theme.
use super::*;
use canvas::{Pick, Port, View};
use clip_ui::{
    buttons::{
        ButtonRole::{Destructive, Secondary},
        selection_button, toggle,
    },
    icons::Icon,
    ui_appearance::WorkbenchColors,
    ui_ext::fitted_line,
};
use drawing::{Inspector, Surface};
use edit::{Drop, Edit};
use egui::{Color32, CursorIcon, Key, Pos2, Response};
use source::Document;

mod edit;
mod panel;
mod plot;
mod source;
#[cfg(test)]
mod tests;
mod weights;

pub(super) fn parse(_: Format, source: &str) -> Result<Box<dyn Surface>, String> {
    Ok(Box::new(Treemap::new(Document::read(source)?)))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Cursor {
    selected: usize,
    root: usize,
}

impl Cursor {
    fn port(self) -> Port {
        Port {
            node: self.selected,
            row: Some(self.root),
        }
    }
}

#[derive(Default)]
struct Draft {
    name: String,
    amount: String,
    focus_name: bool,
    focus_amount: bool,
}

#[derive(Default)]
struct Form {
    name: String,
    first: String,
    amount: String,
}

struct Treemap {
    doc: Document,
    heading: drawing::Title,
    cursor: Cursor,
    fields: Draft,
    create: Form,
    drag: Option<plot::Drag>,
    note: Option<String>,
    reveal_row: bool,
}

impl Treemap {
    fn new(doc: Document) -> Self {
        let mut editor = Self {
            heading: drawing::Title::read(&doc.source, doc.title.clone()),
            doc,
            cursor: Cursor::default(),
            fields: Draft::default(),
            create: Form::default(),
            drag: None,
            note: None,
            reveal_row: false,
        };
        editor.open(0);
        editor
    }

    fn select(&mut self, id: usize) {
        self.note = None;
        self.cursor.selected = id;
        self.fields = Draft {
            name: self.doc.nodes[id].name.clone(),
            amount: weights::show(self.doc.weights[id]),
            ..Default::default()
        };
        self.reveal_row = true;
    }

    fn open(&mut self, id: usize) {
        self.cursor.root = id;
        let first = self
            .doc
            .descendants(id)
            .find(|&i| !self.doc.nodes[i].group());
        self.select(first.unwrap_or(id));
    }

    fn up(&mut self) {
        let root = self.cursor.root;
        if root != 0 {
            self.cursor.root = self.doc.nodes[root].parent;
            self.select(root);
        }
    }

    fn restore(&mut self, focus: Port) {
        let selected = focus.node;
        if selected < self.doc.nodes.len() {
            let root = focus.row.unwrap_or(0);
            if self.doc.nodes.get(root).is_some_and(|n| n.group())
                && self.doc.descendants(root).contains(&selected)
            {
                self.cursor.root = root;
            }
            self.select(selected);
        }
    }

    fn apply(&mut self, s: &str, view: &mut View, op: Edit) -> Option<String> {
        if s != self.doc.source {
            self.note = Some("Wait for the treemap to refresh before editing.".into());
            return None;
        }
        match self.doc.change(self.cursor, op) {
            Ok((draft, cursor)) => {
                if draft == s {
                    return None;
                }
                view.field_focus = Some(cursor.port());
                self.note = None;
                Some(draft)
            }
            Err(reason) => {
                self.note = Some(reason);
                None
            }
        }
    }

    fn weights(&self) -> &[u64] {
        if let Some(plot::Drag::Resize { values, .. }) = &self.drag {
            values
        } else {
            &self.doc.weights
        }
    }

    fn ink(&self, p: &AppPalette, i: usize) -> Color32 {
        self.doc
            .class(i)
            .and_then(|key| self.doc.classes.get(key).copied().flatten())
            .unwrap_or_else(|| drawing::series(p, self.doc.nodes[i].color))
    }
}

impl Surface for Treemap {
    fn owns_escape(&self) -> bool {
        let i = self.cursor.selected;
        self.fields.name != self.doc.nodes[i].name
            || self.fields.amount != weights::show(self.doc.weights[i])
    }

    fn selected(&self) -> Option<Pick> {
        (self.cursor.selected != 0).then_some(self.cursor.selected.into())
    }

    fn cancel(&mut self) {
        self.drag = None;
        self.select(self.cursor.selected);
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(focus) = view.field_focus.take() {
            self.restore(focus);
        }
        let edit = self.toolbar(ui, p, &mut view.matrix);
        self.breadcrumbs(ui, p);
        let canvas = self.plot(ui, p, view);
        view.moving = self.drag.is_some();
        self.hint(ui, view.matrix);
        edit.or(canvas).and_then(|op| self.apply(s, view, op))
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let edit = ui
            .push_id(self.cursor.selected, |ui| self.inspector(ui, panel))
            .inner?;
        self.apply(panel.source, panel.view, edit)
    }
}
