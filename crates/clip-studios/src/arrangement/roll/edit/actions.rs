use super::{Id, Note, Studio};
use clip_timeline::{Track, rhythm::Pulse};
use egui::{Context, Event, Key, Modifiers, Ui};

#[derive(Clone, Copy)]
enum Command {
    Select,
    Clear,
    Delete,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Quantize,
    Nudge(i8),
    Transpose(i16, bool),
}

impl Command {
    fn shortcut(ctx: &Context) -> Option<Self> {
        let cmd = Modifiers::COMMAND;
        let none = Modifiers::NONE;
        let keyboard = [
            (cmd, Key::A, Self::Select),
            (cmd, Key::D, Self::Duplicate),
            (cmd, Key::C, Self::Copy),
            (cmd, Key::X, Self::Cut),
            (cmd, Key::V, Self::Paste),
            (none, Key::Delete, Self::Delete),
            (none, Key::Backspace, Self::Delete),
            (none, Key::Q, Self::Quantize),
            (cmd, Key::ArrowUp, Self::Transpose(1, true)),
            (cmd, Key::ArrowDown, Self::Transpose(-1, true)),
            (none, Key::ArrowUp, Self::Transpose(1, false)),
            (none, Key::ArrowDown, Self::Transpose(-1, false)),
            (none, Key::ArrowLeft, Self::Nudge(-1)),
            (none, Key::ArrowRight, Self::Nudge(1)),
        ];
        ctx.input_mut(|i| {
            for (mods, key, action) in keyboard {
                if i.consume_key(mods, key) {
                    return Some(action);
                }
            }
            i.events.iter().find_map(|event| match event {
                Event::Copy => Some(Self::Copy),
                Event::Cut => Some(Self::Cut),
                Event::Paste(_) => Some(Self::Paste),
                _ => None,
            })
        })
    }
}

impl Studio {
    pub(in crate::arrangement) fn note_keys(&mut self, ctx: &Context, id: Id) {
        if self.roll.drag.is_some() {
            return;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
        if key(Key::B) {
            self.roll.paint = !self.roll.paint;
        }
        if let Some(cmd) = Command::shortcut(ctx) {
            self.note_action(id, cmd);
        }
        if self.roll.divisions.range().is_some() {
            for (i, k) in [
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
            ]
            .into_iter()
            .enumerate()
            {
                if key(k) {
                    self.divide(id, i as u8 + 2);
                }
            }
        }
    }
    pub(in crate::arrangement::roll) fn note_menu(&mut self, ui: &mut Ui, t: &Track) {
        ui.set_width(216.);
        if ui
            .button(format!(
                "Load sample on {}…",
                super::harmony::name(&t.sequence.tuning, self.roll.key)
            ))
            .clicked()
        {
            self.open_dialog(crate::arrangement::files::Purpose::Import(
                crate::arrangement::input::Target::Pad {
                    track: t.id,
                    key: self.roll.key,
                },
            ));
            ui.close();
        }
        ui.horizontal(|ui| {
            let mut vel = (self.roll.velocity * 127.).round() as u8;
            if ui
                .add(egui::DragValue::new(&mut vel).range(1..=127).prefix("Vel "))
                .changed()
            {
                self.roll.velocity = vel as f32 / 127.;
            }
            let mut gate = self.roll.gate * 100.;
            if ui
                .add(
                    egui::DragValue::new(&mut gate)
                        .prefix("Gate ")
                        .suffix("%")
                        .range(1.0..=400.0),
                )
                .changed()
            {
                self.roll.gate = gate / 100.;
            }
        });
        ui.separator();
        for (label, shortcut, cmd) in [
            ("Select all", "Ctrl+A", Command::Select),
            ("Deselect", "", Command::Clear),
            ("Copy", "Ctrl+C", Command::Copy),
            ("Cut", "Ctrl+X", Command::Cut),
            ("Paste at playhead", "Ctrl+V", Command::Paste),
            ("Duplicate", "Ctrl+D", Command::Duplicate),
            ("Quantize starts", "Q", Command::Quantize),
            ("Delete", "Del", Command::Delete),
        ] {
            if ui
                .add(egui::Button::new(label).shortcut_text(shortcut))
                .clicked()
            {
                self.note_action(t.id, cmd);
                ui.close();
            }
        }
        ui.small("Arrow keys nudge. Ctrl + ↑ or ↓ moves one tuning period. Hold Alt to ignore snap. Ctrl-drag copies notes.");
    }
    fn note_action(&mut self, id: Id, cmd: Command) {
        let data = self.doc.snapshot();
        let p = &data.project;
        let Some(t) = p.track(id) else { return };
        let s = &t.sequence;
        let chosen = |n: &&Note| self.roll.selected.contains(&n.id);
        match cmd {
            Command::Select => {
                self.roll.selected = s.notes.iter().map(|n| n.id).collect();
                self.roll.primary = self.roll.selected.last().copied();
            }
            Command::Clear => {
                self.roll.selected.clear();
                self.roll.primary = None;
            }
            Command::Paste => {
                let buffer = std::mem::take(&mut self.roll.clipboard);
                let at = buffer
                    .iter()
                    .map(|n| n.beat)
                    .reduce(f64::min)
                    .unwrap_or_default();
                self.insert_notes(id, &buffer, p.clock.beat(self.cursor) - at);
                self.roll.clipboard = buffer;
            }
            Command::Duplicate => {
                let notes: Vec<_> = s.notes.iter().filter(chosen).cloned().collect();
                let Some(lo) = notes.iter().map(|n| n.beat).reduce(f64::min) else {
                    return;
                };
                let end = notes.iter().map(Note::end).fold(lo, f64::max);
                let (a, b) = s.grid.cell(end, self.view.step(), Some(self.roll.key));
                let next = if end - a < 1e-8 { a } else { b };
                self.insert_notes(id, &notes, next - lo);
            }
            Command::Copy | Command::Cut | Command::Delete => {
                if !matches!(cmd, Command::Delete) {
                    self.roll.clipboard = s.notes.iter().filter(chosen).cloned().collect();
                }
                if !matches!(cmd, Command::Copy)
                    && let Some(t) = self.doc.track(id)
                {
                    t.sequence
                        .notes
                        .retain(|n| !self.roll.selected.contains(&n.id));
                    self.roll.selected.clear();
                    self.roll.primary = None;
                }
            }
            _ => self.adjust_notes(t, cmd),
        }
    }
    fn adjust_notes(&mut self, t: &Track, cmd: Command) {
        let selected = &self.roll.selected;
        let Some(seq) = self.doc.track(t.id).map(|t| &mut t.sequence) else {
            return;
        };
        let step = self.view.step();
        let dk = match cmd {
            Command::Transpose(dir, true) => dir * (seq.tuning.cents.len() - 1) as i16,
            Command::Transpose(dir, false) => dir,
            _ => 0,
        };
        if dk != 0
            && seq
                .notes
                .iter()
                .filter(|n| selected.contains(&n.id))
                .any(|n| !(0..=127).contains(&(i16::from(n.key) + dk)))
        {
            return;
        }
        for n in seq.notes.iter_mut().filter(|n| selected.contains(&n.id)) {
            let key = Some(n.key);
            match cmd {
                Command::Quantize => n.beat = seq.grid.snap(n.beat, step, key),
                Command::Transpose(..) => n.key = (i16::from(n.key) + dk) as u8,
                Command::Nudge(d) => {
                    let (a, b) = seq.grid.cell(n.beat, step, key);
                    n.beat = if d > 0 {
                        b
                    } else if n.beat > a + 1e-8 {
                        a
                    } else {
                        seq.grid.cell(a - 2e-9, step, key).0
                    };
                }
                _ => (),
            }
        }
        if let Some(n) = self.roll.primary(seq) {
            let (key, vel) = (n.key, n.velocity);
            self.roll.key = key;
            if dk != 0 {
                self.audition_key(t.id, key, vel);
            }
        }
    }
    pub(super) fn insert_notes(&mut self, id: Id, notes: &[Note], shift: f64) {
        if notes.is_empty() {
            return;
        }
        let p = &mut self.doc.edit().project;
        let Some(track) = p.track(id) else { return };
        let slots = track
            .rack
            .iter()
            .map(|s| s.id)
            .collect::<std::collections::BTreeSet<_>>();
        self.roll.selected.clear();
        let mut notes = notes.to_vec();
        for n in &mut notes {
            n.id = p.allocate();
            n.beat += shift;
            n.locks.retain(|l| slots.contains(&l.slot));
            self.roll.selected.insert(n.id);
            self.roll.primary = Some(n.id);
        }
        let seq = &mut p.track_mut(id).unwrap().sequence;
        seq.mpe |= notes.iter().any(Note::expressive);
        seq.notes.extend(notes);
    }
    pub(in crate::arrangement::roll) fn fill_notes(
        &mut self,
        id: Id,
        key: u8,
        stops: &[f64],
        replace: bool,
    ) {
        let pulse = Pulse {
            key,
            velocity: self.roll.velocity,
            gate: self.roll.gate,
        };
        let added = self.doc.edit().project.fill_grid(id, stops, pulse);
        if let Some(&last) = added.last() {
            if replace {
                self.roll.selected.clear();
            }
            self.roll.selected.extend(added);
            self.roll.primary = Some(last);
            self.roll.key = key;
        }
    }
}
