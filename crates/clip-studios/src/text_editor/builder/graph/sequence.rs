//! One interactive timeline for Mermaid, PlantUML and SeqDiag.
//! Message indices always refer to visible arrows. A single source statement
//! may generate a nested call, its return, and several further messages.
use super::*;
use canvas::View;
use egui::{Color32, Pos2};

mod edit;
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
    kind: Delivery,
    note: Option<Range<usize>>,
    asynchronous: bool,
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
    pub(super) drag: Option<Drag>,
    actor: bool,
    actors: Vec<usize>,
    teams: Vec<Team>,
    selected_team: Option<usize>,
    selected_band: Option<usize>,
    order: Vec<usize>,
    index: Option<blocks::Document>,
    reveal: Option<Drag>,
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
        let lanes = &mut self.lanes;
        for (position, event) in lanes.events.iter().enumerate() {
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
        let mut slots = vec![Vec::new(); self.nodes.len()];
        signals.sort_by_key(|sig| sig.0);
        for (at, node, start) in signals {
            let stack = &mut slots[node];
            if start {
                let activity = Activity {
                    lane: node,
                    depth: stack.len(),
                    start: at,
                    end: lanes.events.len(),
                };
                stack.push(lanes.activations.len());
                lanes.activations.push(activity);
            } else if let Some(i) = stack.pop() {
                lanes.activations[i].end = at;
            }
        }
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

    fn pick_event(&mut self, s: &str, d: Option<Drag>) {
        self.start = None;
        self.selected = None;
        self.lanes.selected_band = None;
        self.lanes.selected_team = None;
        self.lanes.text.clear();
        self.lanes.grouping = false;
        self.board.selected = None;
        self.note = None;
        match d {
            Some(Drag::Participant(i)) => {
                self.start = Some(i);
                self.rename = self.nodes[i].name.clone();
                self.board.selected = Some(Pick::from(i));
            }
            Some(Drag::Message(i)) => {
                self.select(i);
                self.lanes.through = i;
                self.lanes.text = self.lanes.messages[i]
                    .note
                    .clone()
                    .map(|r| blocks::value(s, r).to_owned())
                    .unwrap_or_default();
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
            self.lanes.drag = None;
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
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
        } else if v.moving {
            ui.small("Drag a participant header to change column order · Turn off Order to send messages");
        } else if let Some(i) = self.start {
            ui.small(format!(
                "From {} · Select a receiver or press Esc",
                short(&self.nodes[i].name, 26)
            ));
        } else {
            ui.small(
                "Drag between participants to send · Drag a message to reorder · Click to inspect",
            );
        }
        gesture.or(edit)
    }

    fn composer(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, v: &mut View) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.name, "Participant", 150.);
            if action(
                ui,
                p,
                "Add participant",
                plain(&self.name) && self.nodes.len() < 64,
            ) {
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
            ui.separator();
            if !self.lanes.teams.is_empty() {
                v.moving = false;
            } else if clip_ui::buttons::toggle(ui, &mut v.moving, "Order")
                .on_hover_text("Drag participant headers to reorder columns")
                .changed()
            {
                self.pick_event(s, None);
            }
            if let Some(delta) = View::scale_controls(ui, p) {
                v.steps = if delta == 0 {
                    0
                } else {
                    (v.steps + delta).clamp(-3, 5)
                };
            }
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.message, "Message", 208.);
            if ui
                .selectable_label(!self.reply && !self.lanes.paired, "Request")
                .clicked()
            {
                self.reply = false;
                self.lanes.paired = false;
            }
            if ui.selectable_label(self.reply, "Reply").clicked() {
                self.reply = true;
                self.lanes.paired = false;
            }
            if self.format == Format::Seqdiag
                && ui
                    .selectable_label(self.lanes.paired, "Call + return")
                    .on_hover_text("Send a call and add a linked return arrow")
                    .clicked()
            {
                self.reply = false;
                self.lanes.paired = true;
            }
            if !valid_text(&self.message) {
                ui.small("Enter a message without syntax markers.");
            }
        });
        edit
    }

    fn lane_event(
        &mut self,
        s: &str,
        v: &mut View,
        response: &egui::Response,
        hover: Option<Drag>,
    ) -> Option<String> {
        let dropped = response.drag_stopped_by(egui::PointerButton::Primary);
        if !dropped && !response.clicked() {
            return None;
        }
        let source = self.lanes.drag.take();
        self.note = None;
        if let Some(Drag::Participant(to)) = hover {
            let from = if dropped {
                match source {
                    Some(Drag::Participant(i)) => Some(i),
                    _ => None,
                }
            } else if v.moving {
                None
            } else {
                self.start
            };
            if let Some(i) = from {
                if v.moving {
                    return self.move_header(s, v, i, to);
                }
                let draft = self.message_at(s, i, to, self.end, self.reply);
                if draft.is_some() {
                    v.focus = Some(Drag::Message(self.links.len()).key());
                }
                return draft;
            }
        }
        if !dropped {
            self.pick_event(s, hover);
            return None;
        }
        if let (Some(Drag::Message(i)), Some(Drag::Message(j))) = (source, hover)
            && i != j
        {
            return self.move_message(s, v, i, j);
        }
        None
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
