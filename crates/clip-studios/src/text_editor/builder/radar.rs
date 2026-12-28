//! Mermaid radar diagrams. One point corresponds to a series and an axis.
//! The axis order is shared, but named series can specify their own order.
use super::*;
use canvas::{Pick, Port, View};
use clip_diagrams::diagram::mermaid_source::families::radar::RadarOptions;
use clip_ui::{
    buttons::{
        ButtonRole::{Destructive, Secondary},
        selection_button, toggle,
    },
    ui_appearance::WorkbenchColors,
};
use drawing::{Inspector, Surface};
use egui::{Color32, Key, Pos2, Response};
use numbers::{Extent, compact_number};
use source::Document;

mod edit;
mod panel;
mod plot;
mod source;
#[cfg(test)]
mod tests;

const MAX_AXES: usize = 24;
const MAX_SERIES: usize = 12;
const MAX_VALUE: f64 = 1e12;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    let doc = Document::read(s)?;
    Ok(Box::new(Radar::new(doc)))
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Point {
    series: usize,
    axis: usize,
}

impl Point {
    fn port(self) -> Port {
        Port {
            node: self.series,
            row: Some(self.axis),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Axis,
    Series,
}

#[derive(Debug)]
enum Edit {
    Score(f64),
    Rename(Part, String),
    Swap(usize),
    Add(Part, String, Option<f64>),
    Remove(Part),
    Grid(RadarOptions),
    Heading(String),
}

#[derive(Clone, Copy)]
enum Drag {
    Score { origin: Pos2, value: f64 },
    Axis { location: Pos2, over: Option<usize> },
}

#[derive(Default)]
struct Fields {
    score: String,
    axis: String,
    series: String,
    focus_score: bool,
    focus_cell: bool,
    rename: Option<Part>,
}

#[derive(Default)]
struct NewItem {
    label: String,
    score: String,
    copy: bool,
}

struct Radar {
    doc: Document,
    heading: drawing::Title,
    selected: Point,
    fields: Fields,
    add: NewItem,
    grid: panel::GridDraft,
    drag: Option<Drag>,
    notice: Option<String>,
}

impl Radar {
    fn new(doc: Document) -> Self {
        let heading = drawing::Title::read(&doc.source, doc.data.title.clone());
        let grid = panel::GridDraft::from(&doc.data.options);
        let mut radar = Self {
            doc,
            heading,
            grid,
            selected: Point::default(),
            fields: Fields::default(),
            add: NewItem::default(),
            drag: None,
            notice: None,
        };
        radar.select(Point::default());
        radar
    }

    fn select(&mut self, point: Point) {
        self.selected = point;
        self.notice = None;
        self.fields = Fields {
            score: self.doc.score(point).to_string(),
            axis: self.doc.data.axes[point.axis].label.clone(),
            series: self.doc.data.curves[point.series].label.clone(),
            ..Default::default()
        };
    }

    fn visible_score(&self, point: Point) -> f64 {
        if self.selected == point
            && let Some(Drag::Score { value, .. }) = self.drag
        {
            value
        } else {
            self.doc.score(point)
        }
    }

    fn apply(&mut self, s: &str, view: &mut View, edit: Edit) -> Option<String> {
        if s != self.doc.source {
            self.notice = Some("Wait for the chart to refresh before editing.".into());
            return None;
        }
        match self.doc.change(self.selected, edit) {
            Ok((source, point)) if source != s => {
                view.field_focus = Some(point.port());
                self.notice = None;
                Some(source)
            }
            Ok(_) => None,
            Err(error) => {
                self.notice = Some(error);
                None
            }
        }
    }

    fn restore(&mut self, requested: Option<Port>) {
        if let Some(Port {
            node,
            row: Some(axis),
        }) = requested
            && node < self.doc.curves.len()
            && axis < self.doc.axes.len()
        {
            self.select(Point { series: node, axis });
        }
    }
}

impl Surface for Radar {
    fn owns_escape(&self) -> bool {
        self.fields.score != self.doc.score(self.selected).to_string()
            || self.fields.axis != self.doc.data.axes[self.selected.axis].label
            || self.fields.series != self.doc.data.curves[self.selected.series].label
    }

    fn cancel(&mut self) {
        self.drag = None;
        self.select(self.selected);
    }

    fn selected(&self) -> Option<Pick> {
        Some(Pick::Port(self.selected.port()))
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view.field_focus.take());
        let edit = self.toolbar(ui, p, &mut view.matrix);
        let change = if view.matrix {
            self.table(ui, view, p)
        } else {
            self.dial(ui, view, p)
        };
        view.moving = self.drag.is_some();
        self.hint(ui, view.matrix);
        change.or(edit).and_then(|e| self.apply(s, view, e))
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        ui.push_id(self.selected.port(), |ui| self.inspector(ui, panel))
            .inner
            .and_then(|e| self.apply(panel.source, panel.view, e))
    }
}
