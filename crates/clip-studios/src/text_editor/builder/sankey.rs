//! A Sankey flow is one CSV row. Editing a node changes every endpoint
//! sharing its name, while editing a flow touches just that one record.
use super::*;
use canvas::{Pick, Scene, View};
use clip_ui::buttons::{
    ButtonRole::{Destructive, Secondary},
    toggle,
};
use drawing::{Inspector, Surface};
use egui::{Color32, Key, Pos2};
use layout::{Band, Plan, Plot};
use numbers::compact_number;
use source::{Diagram, Node};

mod layout;
mod panel;
mod plot;
mod source;
#[cfg(test)]
mod tests;

pub(super) fn parse(_: Format, s: &str) -> Result<Box<dyn Surface>, String> {
    let data = Diagram::read(s)?;
    Ok(Box::new(Editor::new(data)?))
}

#[derive(Debug)]
enum Change {
    Rename(usize, String),
    Value(usize, f64),
    Write(Option<usize>, [String; 2], String),
    Via(usize, String),
    Balance(usize),
    Remove(usize),
}

#[derive(Clone, Copy, Debug)]
enum Gesture {
    Scale { row: usize, origin: f32, value: f64 },
    Connect(usize),
    Rewire(usize, usize),
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    gesture: Gesture,
    point: Pos2,
    target: Option<usize>,
}

#[derive(Default)]
struct Draft {
    name: String,
    ends: [String; 2],
    amount: String,
    adding: bool,
    focus: bool,
}

struct Editor {
    data: Diagram,
    plan: Plan,
    base: Plot,
    pick: Pick,
    drag: Option<Drag>,
    draft: Draft,
    error: Option<String>,
    reveal: bool,
    amount: f64,
    values: bool,
    query: Option<String>,
    badges: Vec<(usize, Rect)>,
}

/// Keep display arithmetic stable when binary rounding would add a long
/// suffix to a drag result. Values typed by the user bypass this conversion.
fn rounded(value: f64) -> f64 {
    if value == 0. {
        return 0.;
    }
    let scale = 10f64.powf(11. - value.abs().log10().floor());
    (value * scale).round() / scale
}

impl Editor {
    fn new(data: Diagram) -> Result<Self, String> {
        let plan = Plan::new(&data)?;
        let base = plan.plot(&data, None);
        let first = data
            .nodes
            .iter()
            .position(|n| !n.incoming.is_empty() && !n.outgoing.is_empty())
            .unwrap_or(0);
        let mut editor = Self {
            data,
            plan,
            base,
            pick: first.into(),
            drag: None,
            draft: Draft::default(),
            error: None,
            reveal: false,
            amount: 1.,
            values: true,
            query: None,
            badges: vec![],
        };
        editor.select(first.into());
        Ok(editor)
    }

    fn select(&mut self, pick: Pick) {
        self.pick = pick;
        self.draft = Draft::default();
        self.error = None;
        match pick {
            Pick::Link(i) => {
                self.draft.ends = self.data.ends(i);
                self.draft.amount = self.data.flows[i].value.to_string();
            }
            Pick::Port(p) => self.draft.name.clone_from(&self.data.nodes[p.node].name),
        }
    }

    fn add(&mut self, prefill: Option<(usize, usize)>) {
        self.error = None;
        self.draft = Draft {
            adding: true,
            focus: true,
            amount: self.amount.to_string(),
            ..Default::default()
        };
        if let Some((side, i)) = prefill {
            self.draft.ends[side].clone_from(&self.data.nodes[i].name);
        }
    }

    fn reveal(&mut self, pick: Pick) {
        self.select(pick);
        self.reveal = true;
    }

    fn restore(&mut self, view: &mut View) {
        let pick = view
            .field_focus
            .take()
            .filter(|p| p.node < self.data.nodes.len())
            .map(Pick::Port)
            .or_else(|| view.take_index(self.data.flows.len()).map(Pick::Link));
        if let Some(pick) = pick {
            self.select(pick);
            // Preserve Fit after every edit, including in a compact window.
            self.reveal = view.manual;
        }
    }

    fn apply(&mut self, s: &str, view: &mut View, change: Change) -> Option<String> {
        match self.data.edit(s, change) {
            Ok((draft, pick)) if s != draft => {
                match pick {
                    Pick::Port(p) => view.field_focus = Some(p),
                    Pick::Link(i) => view.focus = Some(i.to_string()),
                }
                self.error = None;
                Some(draft)
            }
            Ok(_) => None,
            Err(message) => {
                self.error = Some(message);
                None
            }
        }
    }

    fn description(&self, row: usize) -> String {
        let [a, b] = self.data.flows[row].ends;
        let from = &self.data.nodes[a];
        let to = &self.data.nodes[b];
        let amount = self.data.flows[row].value;
        let total = from.output;
        let share = if total == 0. {
            0.
        } else {
            100. * amount / total
        };
        format!(
            "{}  →  {}     {}   ·   {:.1}% of output",
            short(&from.name, 26),
            short(&to.name, 26),
            compact_number(amount, 90.),
            share
        )
    }
}

impl Surface for Editor {
    fn owns_escape(&self) -> bool {
        self.draft.adding
    }

    fn cancel(&mut self) {
        if self.draft.adding {
            self.select(self.pick);
        }
        self.drag = None;
        self.error = None;
    }

    fn selected(&self) -> Option<Pick> {
        (!self.draft.adding).then_some(self.pick)
    }

    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        self.restore(view);
        self.toolbar(ui, p, view);
        self.chart(ui, p, view)
            .and_then(|change| self.apply(s, view, change))
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let selection = self.selected();
        ui.push_id(selection, |ui| match selection {
            Some(Pick::Port(port)) => self.node_panel(ui, panel, port.node),
            Some(Pick::Link(i)) => self.flow_panel(ui, panel, Some(i)),
            None => self.flow_panel(ui, panel, None),
        })
        .inner
        .and_then(|change| self.apply(panel.source, panel.view, change))
    }
}
