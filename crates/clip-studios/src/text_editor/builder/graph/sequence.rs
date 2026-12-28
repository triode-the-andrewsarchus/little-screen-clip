//! One interactive timeline for Mermaid, PlantUML and SeqDiag.
//! Message indices always refer to visible arrows. A single source statement
//! may generate a nested call, its return, and several further messages.
use super::*;
use canvas::View;
use egui::{Color32, Pos2};

mod edit;
mod gestures;
mod timing;
use timing::Position;
pub(super) mod notation;
mod paint;
mod panel;
pub(super) mod seqdiag;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
enum Event {
    Message(usize),
    Band(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BandKind {
    Begin,
    Branch,
    End,
    Note,
    Divider,
}

struct Band {
    kind: BandKind,
    title: String,
    range: Range<usize>,
    body: Option<Range<usize>>,
    // Whole note statements can be removed. Region boundaries are structural.
    line: Option<Range<usize>>,
}

#[derive(Debug, PartialEq, Eq)]
struct Activity {
    lane: usize,
    depth: usize,
    start: usize,
    end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Delivery {
    #[default]
    Plain,
    Grouped,
    Call,
    Return,
}

#[derive(Default)]
struct Message {
    ends: Option<[Range<usize>; 2]>,
    mate: Option<usize>,
    kind: Delivery,
    note: Option<Range<usize>>,
    asynchronous: bool,
}

impl Message {
    fn note_text<'a>(&self, source: &'a str) -> Option<&'a str> {
        self.note.clone().map(|r| blocks::value(source, r))
    }
}

struct Team {
    section: usize,
    name: String,
    color: Option<Range<usize>>,
    members: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Lanes {
    events: Vec<Event>,
    bands: Vec<Band>,
    messages: Vec<Message>,
    activations: Vec<Activity>,
    triggers: Vec<seqdiag::Trigger>,
    drag: Option<Drag>,
    handle: Option<usize>,
    insertion: Position,
    return_text: String,
    actor: bool,
    actors: Vec<usize>,
    teams: Vec<Team>,
    selected_team: Option<usize>,
    selected_band: Option<usize>,
    order: Vec<usize>,
    index: Option<blocks::Document>,
    reveal: Option<Drag>,
    search: bool,
    text: String,
    through: usize,
    grouping: bool,
    condition: String,
    paired: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Drag {
    Participant(usize),
    Message(usize),
    Band(usize),
    Team(usize),
}

impl Lanes {
    pub(super) fn cancel(&mut self) {
        self.drag = None;
        self.handle = None;
        self.insertion = Position::End;
    }

    fn band(&mut self, band: Band) {
        self.events.push(Event::Band(self.bands.len()));
        self.bands.push(band);
    }
    fn message(&mut self, m: Message) {
        self.events.push(Event::Message(self.messages.len()));
        self.messages.push(m);
    }
}

impl Graph {
    fn finish_timeline(&mut self, mut signals: Vec<(usize, usize, bool)>) {
        for (position, event) in self.lanes.events.iter().enumerate() {
            let Event::Message(i) = *event else {
                continue;
            };
            let e = &self.links[i];
            match e.activation {
                Some('+') => signals.push((position, e.to, true)),
                Some('-') => signals.push((position + 1, e.from, false)),
                _ => {}
            }
        }
        self.lanes.activations = self.activities(signals, None);
        let lanes = &mut self.lanes;
        for i in 0..self.nodes.len() {
            if lanes.order.contains(&i) {
                continue;
            }
            lanes.order.push(i);
            if let Some(group) = lanes.teams.iter().find(|g| g.members.contains(&i)) {
                for &n in &group.members {
                    if !lanes.order.contains(&n) {
                        lanes.order.push(n);
                    }
                }
            }
        }
    }

    fn activities(
        &self,
        mut signals: Vec<(usize, usize, bool)>,
        column: Option<usize>,
    ) -> Vec<Activity> {
        signals.extend(
            self.lanes
                .triggers
                .iter()
                .filter_map(|t| t.resolve(self, column)),
        );
        let mut bars = vec![];
        let mut slots = vec![Vec::new(); self.nodes.len()];
        signals.sort_by_key(|sig| sig.0);
        for (at, node, start) in signals {
            let stack = &mut slots[node];
            if start {
                let activity = Activity {
                    lane: node,
                    depth: stack.len(),
                    start: at,
                    end: self.lanes.events.len(),
                };
                stack.push(bars.len());
                bars.push(activity);
            } else if let Some(i) = stack.pop() {
                bars[i].end = at;
            }
        }
        bars
    }

    fn pick_event(&mut self, s: &str, d: Option<Drag>) {
        self.selected_node = None;
        self.board.cancel();
        self.selected = None;
        self.lanes.selected_band = None;
        self.lanes.selected_team = None;
        self.lanes.text.clear();
        self.lanes.grouping = false;
        self.board.selected = None;
        self.note = None;
        match d {
            Some(Drag::Participant(i)) => {
                self.selected_node = Some(i);
                self.rename = self.nodes[i].name.clone();
                self.board.selected = Some(Pick::from(i));
            }
            Some(Drag::Message(i)) => {
                self.select(i);
                self.lanes.through = i;
                self.lanes.text = self.lanes.messages[i]
                    .note_text(s)
                    .unwrap_or_default()
                    .to_owned();
                self.lanes.condition.clear();
                self.board.selected = Some(Pick::Link(i));
            }
            Some(Drag::Team(i)) => {
                self.lanes.selected_team = Some(i);
                self.rename = self.lanes.teams[i].name.clone();
                self.board.selected = Some(Pick::from(self.nodes.len() + i));
            }
            Some(Drag::Band(i)) => {
                self.lanes.selected_band = Some(i);
                self.rename = self.lanes.bands[i]
                    .body
                    .clone()
                    .map_or_else(|| self.lanes.bands[i].title.clone(), |r| s[r].to_owned());
                self.board.selected = Some(Pick::Link(self.links.len() + i));
            }
            None => {}
        }
    }
}

fn valid_text(text: &str) -> bool {
    !text.trim().is_empty() && !text.contains(['\n', '\r', ';', '"', '\\']) && !text.contains("%%")
}

impl Drag {
    fn key(self) -> String {
        match self {
            Self::Participant(i) => format!("p{i}"),
            Self::Message(i) => format!("m{i}"),
            Self::Band(i) => format!("b{i}"),
            Self::Team(i) => format!("t{i}"),
        }
    }
}

impl Graph {
    fn timeline_target(&self, value: &str) -> Option<Drag> {
        let i = value.get(1..)?.parse().ok()?;
        match value.as_bytes().first()? {
            b'p' if i < self.nodes.len() => Some(Drag::Participant(i)),
            b'm' if i < self.links.len() => Some(Drag::Message(i)),
            b'b' if i < self.lanes.bands.len() => Some(Drag::Band(i)),
            b't' if i < self.lanes.teams.len() => Some(Drag::Team(i)),
            _ => None,
        }
    }
    pub(in crate::text_editor::builder) fn sequence_surface(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        v: &mut View,
    ) -> Option<String> {
        if let Some(target) = v.focus.take().and_then(|k| self.timeline_target(&k)) {
            self.pick_event(s, Some(target));
            self.lanes.reveal = Some(target);
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.lanes.cancel();
            self.pick_event(s, None);
        }
        ui.add_space(6.);
        let edit = self.composer(ui, p, s, v);
        ui.add_space(5.);
        if self.nodes.is_empty() {
            ui.label("Add a participant to begin.");
            return edit;
        }
        let height = drawing::height(ui, v);
        let gesture = egui::ScrollArea::both()
            .id_salt("sequence_stage")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| self.timeline(ui, s, p, v, height))
            .inner;
        self.sequence_status(ui, v);
        gesture.or(edit)
    }

    fn sequence_status(&self, ui: &mut Ui, v: &View) {
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if !valid_text(&self.message)
            || self.lanes.paired && !valid_text(&self.lanes.return_text)
        {
            ui.small("Use a single line without double quotes, semicolons, backslashes or %%.");
        } else if v.moving {
            ui.small("Drag a participant header to change column order · Turn off Order to send messages");
        } else if let Some(Port { node: i, .. }) = self.board.connect {
            ui.small(format!(
                "From {} · Choose a receiver with the mouse or arrow keys and Enter · Esc cancels",
                short(&self.nodes[i].name, 26)
            ));
        } else if let Some(i) = self.selected {
            if self.insertion_choices(i).is_empty() {
                ui.small("Shared statement   ·   Use Source to edit its structure");
            } else if self.lanes.messages[i].mate.is_some() {
                ui.small("P to jump to pair   ·   + to continue   ·   F2 to edit");
            } else if self.links[i].activation.is_some() {
                ui.small(
                    "This message controls an activation   ·   + to continue   ·   F2 to edit",
                );
            } else {
                ui.small("Drag ends to reconnect   ·   + to continue   ·   Drag rows to reorder");
            }
        } else {
            ui.small(
                "Drag headers to send   ·   Drag a row to reorder   ·   C to send   ·   F2 to edit",
            );
        }
    }

    fn composer(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, v: &mut View) -> Option<String> {
        let mut edit = None;
        let compact = ui.available_width() < 650.;
        ui.horizontal_wrapped(|ui| {
            if compact {
                ui.spacing_mut().item_spacing.x = 4.;
            }
            let (label, width) = if compact {
                ("Add", (ui.available_width() - 192.).clamp(88., 175.))
            } else {
                ("Add participant", 150.)
            };
            let enter = text_field(
                ui,
                &mut self.name,
                "Participant",
                &mut self.native.name_focus,
                width,
                80,
            );
            let valid = plain(&self.name) && self.nodes.len() < 64;
            if action(ui, p, label, valid) || enter && valid {
                let statement = self.statement(s);
                let declaration = if self.lanes.actor {
                    statement.replacen("participant ", "actor ", 1)
                } else {
                    statement
                };
                edit = Some(insert(s, self.before_messages(s), &declaration));
            }
            if self.format != Format::Seqdiag {
                ui.checkbox(&mut self.lanes.actor, "Actor");
            }
            if !compact || self.lanes.teams.is_empty() {
                ui.separator();
            }
            if !self.lanes.teams.is_empty() {
                v.moving = false;
            } else if clip_ui::buttons::toggle(ui, &mut v.moving, "Order")
                .on_hover_text("Drag participant headers to reorder columns")
                .changed()
            {
                self.pick_event(s, None);
            }
            if !compact {
                self.timeline_controls(ui, p, s, v);
            }
        });
        ui.horizontal_wrapped(|ui| self.message_bar(ui, compact));
        if compact {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                self.position_menu(ui, 102.);
                self.timeline_controls(ui, p, s, v);
            });
        }
        edit
    }

    fn timeline_controls(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, v: &mut View) {
        if let Some(delta) = View::scale_controls(ui, p) {
            v.steps = if delta == 0 {
                0
            } else {
                (v.steps + delta).clamp(-3, 5)
            };
        }
        let find = ui.is_enabled()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
        if ui
            .selectable_label(self.board.selected.is_none(), "Outline")
            .on_hover_text("Find a participant, message or note   ·   Ctrl+F")
            .clicked()
            || find
        {
            self.lanes.cancel();
            self.pick_event(s, None);
            self.lanes.search = true;
        }
    }

    fn move_header(&mut self, s: &str, v: &mut View, i: usize, j: usize) -> Option<String> {
        if i == j {
            return None;
        }
        let edit = self.order(s, i, j);
        if edit.is_none() {
            self.note=Some("Reorder ungrouped participants with adjacent declarations. Use Source for grouped headers.".into());
        } else {
            v.focus = Some(Drag::Participant(j).key());
        }
        edit
    }
    fn move_message(&mut self, s: &str, v: &mut View, i: usize, j: usize) -> Option<String> {
        let edit = self.reorder(s, i, j);
        if edit.is_none() {
            self.note =
                Some("Move independent messages inside the same uninterrupted block.".into());
        } else {
            v.focus = Some(Drag::Message(j).key());
        }
        edit
    }
}
