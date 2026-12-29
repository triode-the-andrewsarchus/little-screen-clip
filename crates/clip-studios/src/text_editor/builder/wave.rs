//! WaveDrom timing workbench. The timeline represents source cells, including
//! pre-roll. The shared Rendered pane shows the canonical, cropped artwork.
use super::*;
use canvas::{Pick, Port, View};
use clip_ui::{
    buttons::{
        ButtonRole::{Destructive, Secondary},
        choice, selection_button,
    },
    icons::Icon,
    ui_appearance::WorkbenchColors,
};
use drawing::{Inspector, Surface};
use egui::{Color32, Painter, Pos2};
use little_clip_core::diagram::wavejson::timing::{
    Cell, Document, Edit, Lane, LinkEdit, SHAPES, Sample, SignalEdit, TraceEdit, run_start,
};

mod logic;
mod panel;
mod register;
mod sheet;
#[cfg(test)]
mod tests;
use panel::Draft;
use sheet::Gesture;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    use little_clip_core::diagram::wavejson::{Figure, for_edit};
    Ok(match for_edit(s)? {
        Figure::Signals(doc) => Box::new(Timing::new(doc)),
        Figure::Register(data) => Box::new(register::Editor::new(data)),
        Figure::Logic(data) => Box::new(logic::Editor::new(data)),
    })
}

/// Only accepted drafts carry a selection into the replacement model.
fn proposal(
    source: &str,
    view: &mut View,
    focus: Port,
    result: Result<String, String>,
    error: &mut Option<String>,
) -> Option<String> {
    match result {
        Ok(changed) if changed != source => {
            view.field_focus = Some(focus);
            *error = None;
            Some(changed)
        }
        Ok(_) => None,
        Err(message) => {
            *error = Some(message);
            None
        }
    }
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
enum Tool {
    #[default]
    Select,
    Paint(u8),
    Connect,
}

#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
enum Pane {
    #[default]
    Signal,
    Cell,
    Links,
}

struct Timing {
    doc: Document,
    cell: Cell,
    edge: Option<usize>,
    tool: Tool,
    pane: Pane,
    drag: Option<Gesture>,
    draft: Draft,
    error: Option<String>,
    focus_text: bool,
    codes: bool,
    reveal: bool,
}

impl Timing {
    fn new(doc: Document) -> Self {
        let mut timing = Self {
            doc,
            cell: Cell { row: 0, index: 0 },
            edge: None,
            tool: Tool::Select,
            pane: Pane::Signal,
            drag: None,
            draft: Draft::default(),
            error: None,
            focus_text: false,
            codes: false,
            reveal: false,
        };
        timing.select(timing.cell, Pane::Signal);
        timing
    }

    fn select(&mut self, cell: Cell, pane: Pane) {
        let row = cell.row.min(self.doc.lanes.len() - 1);
        let lane = &self.doc.lanes[row];
        let index = cell.index.min(lane.samples.len().saturating_sub(1));
        self.cell = Cell { row, index };
        self.pane = pane;
        self.edge = None;
        self.error = None;
        self.focus_text = false;
        self.draft = Draft::new(lane, index);
    }

    fn select_edge(&mut self, index: usize) {
        let Some(edge) = self.doc.edges.get(index) else {
            return;
        };
        self.draft.label.clone_from(&edge.label);
        self.draft.shape.clone_from(&edge.shape);
        self.pane = Pane::Links;
        self.error = None;
        self.edge = Some(index);
    }

    fn restore(&mut self, view: &mut View) {
        if let Some(port) = view.field_focus.take() {
            let cell = Cell {
                row: port.node,
                index: port.row.unwrap_or_default(),
            };
            let pane = match view.focus.as_deref() {
                Some("signal") => Pane::Signal,
                Some("cell") => Pane::Cell,
                _ => Pane::Links,
            };
            self.select(cell, pane);
            if let Some(index) = view.take_index(self.doc.edges.len()) {
                self.select_edge(index);
            }
        }
    }

    /// Hand the shared editor one proposal and the selection to restore
    /// only after reindex and renderer validation both succeed.
    fn propose(&mut self, s: &str, view: &mut View, change: Edit) -> Option<String> {
        let mut cell = self.cell;
        let mut pane = self.pane;
        let mut edge = None;
        match &change {
            Edit::Link(LinkEdit::Connect(_, to)) => {
                cell = *to;
                edge = Some(self.doc.edges.len());
            }
            Edit::Link(LinkEdit::Update(index, _, _)) => edge = Some(*index),
            Edit::Link(LinkEdit::Move(_, to)) => cell = *to,
            Edit::Trace(_, TraceEdit::Insert(index) | TraceEdit::Move(_, index)) => {
                cell.index = *index
            }
            Edit::Signal(_, SignalEdit::Add(_) | SignalEdit::Duplicate) => {
                cell = Cell {
                    row: cell.row + 1,
                    index: 0,
                };
                pane = Pane::Signal;
            }
            Edit::Signal(_, SignalEdit::MoveTo(row)) => cell.row = *row,
            _ => (),
        }
        let focus = Port {
            node: cell.row,
            row: Some(cell.index),
        };
        let changed = proposal(s, view, focus, self.doc.edit(s, change), &mut self.error)?;
        view.focus = Some(edge.map_or_else(
            || {
                match pane {
                    Pane::Cell => "cell",
                    Pane::Signal => "signal",
                    Pane::Links => "links",
                }
                .to_owned()
            },
            |i| i.to_string(),
        ));
        Some(changed)
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette) {
        let id = ui.make_persistent_id("wave_brush");
        (self.tool, self.codes) = ui
            .data(|d| d.get_temp(id))
            .unwrap_or((self.tool, self.codes));
        let width = ui.available_width();
        let compact = width < 690.;
        let count = if width < 490. {
            3
        } else if width < 604. {
            5
        } else {
            BASIC.len()
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = if compact { 2. } else { 4. };
            for (mode, label, icon, tip) in [
                (
                    Tool::Select,
                    "Select",
                    Icon::Cursor,
                    "Select cells, move transitions or drag a marker",
                ),
                (
                    Tool::Connect,
                    "Link",
                    Icon::Link,
                    "Drag between cells to create a timing arrow",
                ),
            ] {
                if ui
                    .add(selection_button(
                        (!compact).then_some(icon),
                        label,
                        self.tool == mode,
                        p,
                    ))
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.tool = mode;
                }
            }
            ui.separator();
            for (code, label, tip) in &BASIC[..count] {
                choice(ui, &mut self.tool, Tool::Paint(*code), *label)
                    .on_hover_text(format!("{tip}   [{}]", char::from(*code)));
            }
            let extra = BASIC[count..]
                .iter()
                .map(|&(code, _, hint)| (code, hint))
                .chain(EXTENDED.iter().copied());
            let current = extra
                .clone()
                .find(|(code, _)| self.tool == Tool::Paint(*code));
            let more = current.map_or_else(
                || "More".to_owned(),
                |(code, _)| format!("Code {}", char::from(code)),
            );
            egui::ComboBox::from_id_salt("wave_more")
                .width(60.)
                .selected_text(more)
                .show_ui(ui, |ui| {
                    for (code, label) in extra {
                        ui.selectable_value(
                            &mut self.tool,
                            Tool::Paint(code),
                            format!("{}    {label}", char::from(code)),
                        );
                    }
                });
            ui.separator();
            clip_ui::buttons::toggle(ui, &mut self.codes, "Codes")
                .on_hover_text("Show the WaveJSON character in each cell");
        });
        ui.data_mut(|d| d.insert_temp(id, (self.tool, self.codes)));
    }

    fn footer(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) -> Option<Edit> {
        let compact = ui.available_width() < 560.;
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(delta) = View::scale_controls(ui, p) {
                view.steps = if delta == 0 {
                    0
                } else {
                    (view.steps + delta).clamp(-20, 22)
                };
                view.manual = true;
                self.reveal = true;
            }
            ui.separator();
            for (label, code) in [("Signal", b'0'), ("Clock", b'p'), ("Bus", b'=')] {
                if ui
                    .add(
                        Secondary
                            .button_with_icon(Some(Icon::Plus), label, p)
                            .compact(),
                    )
                    .on_hover_text("Add a lane below the selected signal")
                    .clicked()
                {
                    change = Some(Edit::Signal(self.cell.row, SignalEdit::Add(code)));
                }
            }
            if !compact {
                ui.separator();
                ui.small(format!(
                    "{}   ·   {}",
                    units(self.doc.lanes.len(), "signal"),
                    units(self.doc.edges.len(), "link")
                ));
            }
        });
        if let Some(error) = &self.error {
            ui.colored_label(WorkbenchColors::from_palette(p).warning, error);
        } else {
            let tip = match self.tool {
                Tool::Select => {
                    "Drag transitions, markers or names  ·  Double-click a bus to label it"
                }
                Tool::Connect => {
                    "Drag between two cells to link them  ·  Select an arrow to edit it"
                }
                Tool::Paint(_) => "Paint across one lane  ·  Esc cancels a stroke",
            };
            ui.small(tip);
        }
        change
    }
}

const BASIC: &[(u8, &str, &str)] = &[
    (b'1', "High", "Logic high"),
    (b'0', "Low", "Logic low"),
    (b'.', "Hold", "Continue the preceding state"),
    (b'p', "Clock", "Positive clock"),
    (b'=', "Bus", "New bus interval"),
    (b'x', "X", "Unknown"),
    (b'z', "Z", "High impedance"),
    (b'|', "Gap", "Gap in the timing trace"),
];
const EXTENDED: &[(u8, &str)] = &[
    (b'n', "Negative clock"),
    (b'P', "Rising clock"),
    (b'N', "Falling clock"),
    (b'h', "Step high"),
    (b'l', "Step low"),
    (b'H', "Rising edge"),
    (b'L', "Falling edge"),
    (b'u', "Pull up"),
    (b'd', "Pull down"),
    (b'2', "Bus 2"),
    (b'3', "Bus 3"),
    (b'4', "Bus 4"),
    (b'5', "Bus 5"),
    (b'6', "Bus 6"),
    (b'7', "Bus 7"),
    (b'8', "Bus 8"),
    (b'9', "Bus 9"),
];

impl Surface for Timing {
    fn cancel(&mut self) {
        self.drag = None;
        self.focus_text = false;
    }
    fn selected(&self) -> Option<Pick> {
        Some(self.edge.map_or(
            Pick::Port(Port {
                node: self.cell.row,
                row: Some(self.cell.index),
            }),
            Pick::Link,
        ))
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        ui.add_space(5.);
        self.restore(view);
        self.toolbar(ui, p);
        ui.add_space(3.);
        let edit = self.sheet(ui, p, view);
        view.moving = self.drag.is_some();
        self.footer(ui, p, view)
            .or(edit)
            .and_then(|change| self.propose(s, view, change))
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        ui.push_id(self.selected(), |ui| self.inspector(ui, panel))
            .inner
            .and_then(|change| self.propose(panel.source, panel.view, change))
    }
}
