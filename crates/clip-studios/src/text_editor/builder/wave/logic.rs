//! WaveJSON assignment trees reuse the shared graph canvas. Each operand
//! has its own source identity, even when another pin has the same label.
use super::*;
use canvas::{Board, Card, Gesture, Shape, Wire};
use little_clip_core::diagram::wavejson::logic::{
    Circuit, Edit as Change, GATES, Node, Role, unary,
};
use std::collections::BTreeSet;

pub(super) struct Editor {
    data: Circuit,
    board: Board,
    origins: Vec<usize>,
    index: usize,
    name: String,
    input: String,
    output: String,
    output_input: String,
    gate: &'static str,
    high: BTreeSet<String>,
    error: Option<String>,
}

fn gate_label(gate: &str) -> &str {
    GATES
        .iter()
        .find(|(id, _)| *id == gate)
        .map_or(gate, |(_, label)| *label)
}

fn title(node: &Node) -> String {
    let label = if node.role == Role::Gate {
        gate_label(&node.name)
    } else {
        &node.name
    };
    short(label, 40)
}

fn gate_choices(ui: &mut Ui, current: &mut String) {
    egui::ComboBox::from_id_salt("logic_type")
        .selected_text(short(gate_label(current), 14))
        .width(110.)
        .show_ui(ui, |ui| {
            for &(id, label) in GATES {
                ui.selectable_value(current, id.into(), format!("{label}   {id}"));
            }
        });
}

impl Editor {
    pub(super) fn new(data: Circuit) -> Self {
        let mut cards = vec![];
        let mut wires = vec![];
        let mut origins = vec![];
        for (i, node) in data.nodes.iter().enumerate() {
            let shape = match node.role {
                Role::Input => Shape::Round,
                Role::Output => Shape::Ellipse,
                Role::Gate => Shape::Box,
            };
            cards.push(Card {
                shape,
                ..Card::new(&title(node))
            });
            if let Some(parent) = node.parent {
                wires.push(Wire::new(i, parent, ""));
                origins.push(i);
            }
        }
        let board = Board::new(cards, wires, false);
        let mut editor = Self {
            data,
            board,
            origins,
            index: 0,
            name: String::new(),
            input: String::new(),
            output: String::new(),
            output_input: String::new(),
            gate: "&",
            high: BTreeSet::new(),
            error: None,
        };
        let initial = editor
            .data
            .nodes
            .iter()
            .position(|n| n.role == Role::Gate)
            .unwrap_or(0);
        editor.select(initial);
        editor
    }

    fn select(&mut self, index: usize) {
        self.index = index.min(self.data.nodes.len() - 1);
        self.board.selected = Some(self.index.into());
        self.name.clone_from(&self.data.nodes[self.index].name);
        self.error = None;
    }

    fn apply(
        &mut self,
        source: &str,
        view: &mut View,
        index: usize,
        edit: Change,
    ) -> Option<String> {
        let focus = match &edit {
            Change::AddOutput(..) => self.data.nodes.len(),
            Change::Connect(to) => *to,
            Change::Remove | Change::MoveTo(_) => self.data.nodes[index].parent.unwrap_or(0),
            _ => index,
        };
        proposal(
            source,
            view,
            focus.into(),
            self.data.edit(source, index, edit),
            &mut self.error,
        )
    }

    fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) -> Option<Change> {
        let node = &self.data.nodes[self.index];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if ui.available_width() >= 625. {
                view.controls(ui, p);
                ui.separator();
            }
            ui.label("Wrap with");
            egui::ComboBox::from_id_salt("wrap_gate")
                .width(90.)
                .selected_text(gate_label(self.gate))
                .show_ui(ui, |ui| {
                    for &(gate, label) in GATES {
                        ui.selectable_value(&mut self.gate, gate, label);
                    }
                });
            field(ui, &mut self.input, "New input", 114.);
            let ready =
                node.role != Role::Output && (unary(self.gate) || !self.input.trim().is_empty());
            if action(ui, p, "Insert gate", ready) {
                edit = Some(Change::Wrap(self.gate.into(), self.input.clone()));
            }
            if ui
                .add_enabled(
                    node.role == Role::Gate && !unary(&node.name) && !self.input.trim().is_empty(),
                    Secondary.button("+ Input", p).compact(),
                )
                .on_hover_text("Add this operand to the selected gate")
                .clicked()
            {
                edit = Some(Change::AddInput(self.input.clone()));
            }
        });
        edit
    }

    fn probe(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        let c = WorkbenchColors::from_palette(p);
        let compact = ui.available_width() < 625.;
        egui::ScrollArea::horizontal()
            .id_salt("wave_inputs")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if compact {
                        view.controls(ui, p);
                        ui.separator();
                    }
                    ui.strong("Probe")
                        .on_hover_text("One-bit switches. Arithmetic and feedback show ?.");
                    for input in &self.data.inputs {
                        let high = self.high.contains(input);
                        let label = format!("{}   {}", short(input, 16), u8::from(high));
                        if ui.add(selection_button(None, label, high, p)).clicked() {
                            if high {
                                self.high.remove(input);
                            } else {
                                self.high.insert(input.clone());
                            }
                        }
                    }
                    if ui
                        .add_enabled(
                            !self.high.is_empty(),
                            Secondary.button("Clear", p).compact(),
                        )
                        .clicked()
                    {
                        self.high.clear();
                    }
                });
            });
        let values = self.data.probe(&self.high);
        for (i, node) in self.data.nodes.iter().enumerate() {
            let (value, ink) = match values[i] {
                Some(true) => ("1", c.success),
                Some(false) => ("0", c.text_muted),
                None => ("?", c.warning),
            };
            let detail = match node.role {
                Role::Input if self.data.inputs.contains(&node.name) => "Input",
                Role::Input => "Signal",
                Role::Gate => "Gate",
                Role::Output => "Output",
            };
            self.board
                .node_feedback(i, format!("{detail}   ·   {value}"), Some(ink));
        }
    }

    fn connections(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Change> {
        let node = &self.data.nodes[self.index];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            self.board.connect_button(ui, self.index.into());
            if let Some(parent) = node.parent {
                let siblings = &self.data.nodes[parent].children;
                if let Some(pos) = siblings.iter().position(|&i| i == self.index) {
                    for (label, next) in [("Up", pos.checked_sub(1)), ("Down", Some(pos + 1))] {
                        let neighbor = next.and_then(|n| siblings.get(n));
                        if ui
                            .add_enabled(neighbor.is_some(), Secondary.button(label, p).compact())
                            .on_hover_text("Swap the operand order")
                            .clicked()
                        {
                            edit = neighbor.copied().map(Change::MoveTo);
                        }
                    }
                }
            }
            let room = node
                .parent
                .is_none_or(|i| self.data.nodes[i].children.len() > 2);
            if ui
                .add_enabled(room, Destructive.button("Remove", p).compact())
                .clicked()
            {
                edit = Some(Change::Remove);
            }
        });
        edit
    }

    fn panel(&mut self, ui: &mut Ui, p: &AppPalette) -> Option<Change> {
        let node = &self.data.nodes[self.index];
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            let mut enter = false;
            if node.role == Role::Gate {
                gate_choices(ui, &mut self.name);
            } else {
                enter = panel::text_field(ui, &mut self.name, "Signal name", &mut false, 146.);
            }
            let valid = self.name != node.name && !self.name.trim().is_empty();
            let label = if node.role == Role::Gate {
                "Change gate"
            } else {
                "Rename"
            };
            if action(ui, p, label, valid) || enter && valid {
                edit = Some(Change::Rename(self.name.clone()));
            }
        });
        if node.role == Role::Gate {
            ui.small("Bypass this gate and keep one branch");
            ui.horizontal_wrapped(|ui| {
                for &index in &node.children {
                    let child = &self.data.nodes[index];
                    if ui
                        .add(
                            Secondary
                                .button(format!("Keep {}", short(&title(child), 14)), p)
                                .compact(),
                        )
                        .clicked()
                    {
                        edit = Some(Change::Keep(index));
                    }
                }
            });
        }
        edit = self.connections(ui, p).or(edit);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.output, "New output", 114.);
            field(ui, &mut self.output_input, "Input", 94.);
            let ready = !self.output.trim().is_empty() && !self.output_input.trim().is_empty();
            if action(ui, p, "+ Output", ready) {
                edit = Some(Change::AddOutput(
                    self.output.clone(),
                    self.output_input.clone(),
                ));
            }
        });
        edit
    }
}

impl Surface for Editor {
    fn cancel(&mut self) {
        self.board.cancel();
    }

    fn selected(&self) -> Option<Pick> {
        self.board.selected
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        source: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        if let Some(Pick::Port(port)) = self.board.take_field_focus(view) {
            self.select(port.node);
        }
        ui.add_space(6.);
        let mut change = self.toolbar(ui, p, view).map(|edit| (self.index, edit));
        self.probe(ui, p, view);
        ui.add_space(5.);
        let height = drawing::height(ui, view) - 12.;
        if let Some(event) = self.board.show(ui, view, height, p) {
            match event {
                Gesture::Join(a, b) => change = Some((a.node, Change::Connect(b.node))),
                Gesture::Select(Some(Pick::Port(port))) => self.select(port.node),
                Gesture::Select(Some(Pick::Link(i))) => self.select(self.origins[i]),
                _ => self.board.selected = Some(self.index.into()),
            }
        }
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
        } else {
            ui.small("Drag a branch onto an input to replace it or onto a gate to add it");
        }
        change.and_then(|(index, edit)| self.apply(source, view, index, edit))
    }

    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let node = &self.data.nodes[self.index];
        ui.horizontal_wrapped(|ui| {
            let role = match node.role {
                Role::Input => "Input",
                Role::Output => "Output",
                Role::Gate => "Gate",
            };
            ui.strong(format!("{role}   ·   {}", short(&title(node), 18)));
            panel.line(ui, node.span.clone());
        });
        let change = ui
            .push_id(self.index, |ui| self.panel(ui, panel.palette))
            .inner;
        change.and_then(|edit| self.apply(panel.source, panel.view, self.index, edit))
    }
}
