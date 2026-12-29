//! Editable packet fields keep a single identity across row wraps. The
//! bit ruler, inspector and field list all address the same source spans.
use super::*;
use canvas::{Pick, View};
use clip_ui::{
    buttons::{
        ButtonRole::{Destructive, Secondary},
        choice, toggle,
    },
    icons::Icon,
    ui_appearance::WorkbenchColors,
    ui_ext::fitted_line,
};
use drawing::{Inspector, Surface};
use edit::{Edit, NewField};
use egui::{Color32, CursorIcon, Key, Painter, Pos2, Response};
use source::{Document, MAX_BITS, MAX_FIELDS};

mod edit;
mod panel;
mod plot;
mod settings;
mod source;
#[cfg(test)]
mod tests;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    let document = Document::read(s)?;
    Ok(Box::new(Packet::new(document)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Edit,
    Append,
    After,
    Split,
}

struct Packet {
    doc: Document,
    title: drawing::Title,
    index: usize,
    columns: usize,
    form: NewField,
    mode: Mode,
    focus_name: bool,
    drag: Option<plot::Drag>,
    note: Option<&'static str>,
    reveal: bool,
    query: String,
}

impl Packet {
    fn new(doc: Document) -> Self {
        let (mode, form) = NewField::for_selection(doc.fields.first());
        Self {
            title: drawing::Title::read(&doc.source, doc.title.clone()),
            columns: doc.layout.columns,
            doc,
            index: 0,
            form,
            mode,
            focus_name: false,
            drag: None,
            note: None,
            reveal: false,
            query: String::new(),
        }
    }

    fn select(&mut self, index: usize) {
        self.index = index.min(self.doc.fields.len().saturating_sub(1));
        (self.mode, self.form) = NewField::for_selection(self.doc.fields.get(self.index));
        self.note = None;
        self.drag = None;
        self.focus_name = false;
    }

    fn can_add(&self) -> bool {
        self.doc.fields.len() < MAX_FIELDS && self.doc.width < MAX_BITS
    }

    fn limit(&self) -> usize {
        let room = MAX_BITS - self.doc.width;
        match self.mode {
            Mode::Split => self.doc.fields[self.index].bits.len() - 1,
            Mode::Edit => room + self.doc.fields[self.index].bits.len(),
            _ => room,
        }
    }

    fn begin(&mut self, mode: Mode) {
        let max = match mode {
            Mode::Split => self
                .doc
                .fields
                .get(self.index)
                .map_or(0, |f| f.bits.len() / 2),
            _ => (MAX_BITS - self.doc.width).min(8),
        };
        if max == 0 || self.doc.fields.len() >= MAX_FIELDS {
            self.note = Some("Select a wider field or make room in the packet.");
            return;
        }
        self.mode = mode;
        self.form = NewField {
            name: String::new(),
            width: max,
            relative: self.doc.fields.get(self.index).is_none_or(|f| f.relative),
        };
        self.note = None;
        self.focus_name = true;
        self.reveal = true;
        self.drag = None;
    }

    fn pending(&self) -> bool {
        let Some(f) = self.doc.fields.get(self.index) else {
            return !self.form.name.is_empty() || self.form.width != 8 || !self.form.relative;
        };
        self.mode != Mode::Edit
            || self.form.width != f.bits.len()
            || self.form.name != f.label
            || self.form.relative != f.relative
    }

    fn submit(&self) -> Edit {
        let field = self.form.clone();
        match self.mode {
            Mode::Edit => Edit::Describe(field),
            Mode::Append => Edit::Insert(self.doc.fields.len(), field),
            Mode::After => Edit::Insert(self.index + 1, field),
            Mode::Split => Edit::Split(field),
        }
    }

    fn apply(&mut self, source: &str, view: &mut View, edit: Edit) -> Option<String> {
        if source != self.doc.source {
            self.note = Some("Wait for the packet to refresh before editing.");
            return None;
        }
        match self.doc.change(self.index, edit) {
            Ok((text, index)) if text != source => {
                view.field_focus = Some(index.into());
                Some(text)
            }
            Ok(_) => None,
            Err(message) => {
                self.note = Some(message);
                None
            }
        }
    }
}

impl NewField {
    fn for_selection(field: Option<&source::Field>) -> (Mode, Self) {
        match field {
            Some(f) => (
                Mode::Edit,
                Self {
                    name: f.label.clone(),
                    width: f.bits.len(),
                    relative: f.relative,
                },
            ),
            None => (
                Mode::Append,
                Self {
                    name: String::new(),
                    width: 8,
                    relative: true,
                },
            ),
        }
    }
}

impl Surface for Packet {
    fn owns_escape(&self) -> bool {
        self.pending() || self.columns != self.doc.layout.columns
    }

    fn cancel(&mut self) {
        self.columns = self.doc.layout.columns;
        self.select(self.index);
    }

    fn selected(&self) -> Option<Pick> {
        (!self.doc.fields.is_empty()).then_some(self.index.into())
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(focus) = view.field_focus.take() {
            self.select(focus.node);
            self.reveal = true;
        }
        let toolbar = self.toolbar(ui, p, view);
        let plot = self.plot(ui, p, view);
        view.moving = self.drag.is_some();
        self.hint(ui, view.matrix);
        self.apply(s, view, toolbar.or(plot)?)
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let edit = ui
            .push_id((self.index, self.mode as u8), |ui| {
                self.inspector(ui, panel)
            })
            .inner?;
        self.apply(panel.source, panel.view, edit)
    }
}

fn address(bits: &Range<usize>) -> String {
    if bits.len() == 1 {
        bits.start.to_string()
    } else {
        format!("{}–{}", bits.start, bits.end - 1)
    }
}
