//! One independent ringing voice per playable string or linked course.
use super::*;
use crate::tools::midi_monitor::input::{Filter, Worker};
use std::{
    collections::BTreeSet,
    sync::{Arc, atomic::Ordering::Relaxed},
};

type Channel = (Arc<str>, u8);
struct Voice {
    channel: Channel,
    key: u8,
    velocity: u8,
    pos: Position,
    held: bool,
    audio: preview::Preview,
    started: bool,
}
#[derive(Default)]
struct Hands {
    voices: Vec<Voice>, // oldest first
    sustain: BTreeSet<Channel>,
}
impl Hands {
    fn press(&mut self, channel: Channel, key: u8, velocity: u8, neck: &Neck, board: &Board) {
        let group = board.group(neck.layout);
        // Prefer unoccupied courses, then the lowest playable fret.
        // When forced to steal, release sustained notes before held notes.
        let best = neck
            .wires
            .iter()
            .enumerate()
            .step_by(group)
            .filter_map(|(wire, w)| {
                let fret = i32::from(key) - w.note;
                if !(0..=board.frets).contains(&fret) {
                    return None;
                }
                let busy = self
                    .voices
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.pos.wire == wire);
                let priority = busy.map_or((0, 0), |(age, v)| (if v.held { 2 } else { 1 }, age));
                Some((priority, Position { wire, fret }))
            })
            .min_by_key(|(priority, pos)| (*priority, pos.fret));
        if let Some((_, pos)) = best {
            self.voices.retain(|v| v.pos.wire != pos.wire);
            self.voices.push(Voice {
                channel,
                key,
                velocity,
                pos,
                held: true,
                audio: Default::default(),
                started: false,
            });
        }
    }

    fn release(&mut self, channel: &Channel, key: u8) {
        if let Some(i) = self
            .voices
            .iter()
            .position(|v| v.held && &v.channel == channel && v.key == key)
        {
            if self.sustain.contains(channel) {
                self.voices[i].held = false;
            } else {
                self.voices.remove(i);
            }
        }
    }

    fn controller(&mut self, ch: Channel, cc: u8, value: u8) {
        match cc {
            64 if value >= 64 => {
                self.sustain.insert(ch);
            }
            64 | 121 => {
                self.sustain.remove(&ch);
                self.voices.retain(|v| v.channel != ch || v.held);
            }
            120 | 123 => {
                self.voices.retain(|v| v.channel != ch);
            }
            _ => {}
        }
    }

    // A short note can arrive and finish between two UI frames. Defer
    // its release by one frame so the attack still reaches the output.
    fn fresh_release(&self, device: &str, bytes: &[u8]) -> bool {
        let &[status, key, vel] = bytes else {
            return false;
        };
        let off = status & 0xf0 == 0x80 || (status & 0xf0 == 0x90 && vel == 0);
        off && self
            .voices
            .iter()
            .find(|v| {
                v.held
                    && v.key == key
                    && v.channel.0.as_ref() == device
                    && v.channel.1 == status & 15
            })
            .is_some_and(|v| !v.started)
    }

    fn event(&mut self, device: Arc<str>, bytes: &[u8], neck: &Neck, board: &Board) {
        if bytes == [0xff] {
            self.voices.retain(|v| v.channel.0 != device);
            self.sustain.retain(|(d, _)| d != &device);
            return;
        }
        let &[status, key, value] = bytes else { return };
        let ch = (device, status & 15);
        match status & 0xf0 {
            0x90 if value > 0 => self.press(ch, key, value, neck, board),
            0x80 | 0x90 => self.release(&ch, key),
            0xb0 => self.controller(ch, key, value),
            _ => {}
        }
    }
}

#[derive(Default)]
pub(super) struct Midi {
    worker: Option<Worker>,
    muted: bool,
    hands: Hands,
    ports: BTreeSet<String>,
    error: String,
    dropped: u64,
    pending: Option<crate::tools::midi_monitor::input::Packet>,
    setup: Option<(Neck, i32, bool, f32)>,
}

impl Midi {
    pub fn stop(&mut self) {
        *self = Self {
            muted: self.muted,
            ..Default::default()
        };
    }
    pub fn control(&mut self, ui: &mut Ui) {
        let failed =
            !self.error.is_empty() || self.hands.voices.iter().any(|v| v.audio.unavailable);
        let label = if self.muted {
            "MIDI off".into()
        } else if failed {
            "MIDI !".into()
        } else {
            format!("MIDI · {}", self.ports.len())
        };
        let mut hint = if self.muted {
            "Listen to all MIDI inputs"
        } else {
            "Listening to all MIDI inputs. Click to mute and release all notes."
        }
        .to_string();
        if failed {
            hint.push_str(if self.error.is_empty() {
                "\nNo audio output"
            } else {
                "\n"
            });
            hint.push_str(&self.error);
        }
        if ui
            .selectable_label(!self.muted, label)
            .on_hover_text(hint)
            .clicked()
        {
            self.muted = !self.muted;
            self.stop();
        }
    }

    pub fn poll(
        &mut self,
        ui: &Ui,
        board: &mut Board,
        instrument: &Instrument,
        reference: f32,
        output: &audition::Audition,
    ) {
        if self.muted {
            return;
        }
        if self.worker.is_none() && self.error.is_empty() {
            match Worker::instrument(ui.ctx(), Filter::Fretboard) {
                Ok(w) => self.worker = Some(w),
                Err(e) => self.error = e,
            }
        }

        let neck = &instrument.neck;
        let setup = (neck.clone(), board.frets, board.link_courses, reference);
        if self.setup.as_ref() != Some(&setup) {
            self.hands = Hands::default();
            self.pending = None;
            self.setup = Some(setup);
        }
        let before = self.hands.voices.len();
        self.receive(ui, neck, board);
        let changed =
            before != self.hands.voices.len() || self.hands.voices.iter().any(|v| !v.started);
        let group = board.group(neck.layout);
        for (i, v) in self.hands.voices.iter_mut().enumerate() {
            if changed {
                board.select(v.pos, i != 0, neck.layout);
            }
            let positions = (v.pos.wire..v.pos.wire + group).map(|wire| Position { wire, ..v.pos });
            v.audio.play(
                !v.started,
                positions,
                instrument,
                reference,
                f32::from(v.velocity) / 100.,
                output,
            );
            v.started = true;
        }
    }

    fn receive(&mut self, ui: &Ui, neck: &Neck, board: &Board) {
        let Some(worker) = &self.worker else { return };
        for info in worker.ports.try_iter() {
            self.ports = info.active;
            self.error = info.errors.join("\n");
            self.hands
                .voices
                .retain(|v| self.ports.contains(v.channel.0.as_ref()));
            self.hands
                .sustain
                .retain(|(d, _)| self.ports.contains(d.as_ref()));
            ui.ctx().request_repaint();
        }
        let dropped = worker.dropped.load(Relaxed);
        if dropped != self.dropped {
            self.pending = None;
            self.dropped = dropped;
            self.hands = Hands::default();
            for _ in worker.events.try_iter().take(4096) {}
            return;
        }
        for packet in self
            .pending
            .take()
            .into_iter()
            .chain(worker.events.try_iter())
            .take(4096)
        {
            if self.hands.fresh_release(&packet.device, &packet.bytes) {
                self.pending = Some(packet);
                ui.ctx().request_repaint();
                break;
            }
            self.hands.event(packet.device, &packet.bytes, neck, board);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_chord_steals_only_a_playable_string_and_ignores_late_off() {
        let mut hands = Hands::default();
        let neck = Neck::new(Layout {
            bass: false,
            count: 6,
        });
        let board = Board::default();
        let send = |h: &mut Hands, msg: [u8; 3]| h.event("keys".into(), &msg, &neck, &board);
        for key in [43, 47, 50, 55, 59, 67] {
            send(&mut hands, [0x90, key, 70]);
        }
        assert!(
            hands
                .voices
                .iter()
                .enumerate()
                .all(|(i, v)| v.pos.wire == i)
        );
        send(&mut hands, [0x90, 40, 122]);
        send(&mut hands, [0x80, 43, 0]);
        send(&mut hands, [0x90, 1, 100]);
        assert_eq!(hands.voices.len(), 6);
        assert_eq!(hands.voices.last().unwrap().key, 40);
        send(&mut hands, [0x90, 40, 0]);
        assert_eq!(hands.voices.len(), 5);
    }

    #[test]
    fn sustain_and_duplicate_pitches_are_scoped_by_device_and_channel() {
        let mut h = Hands::default();
        let neck = Neck::new(Layout {
            bass: false,
            count: 12,
        });
        let board = Board::default();
        let event =
            |h: &mut Hands, device: &str, msg: [u8; 3]| h.event(device.into(), &msg, &neck, &board);
        for (id, status) in [("a", 0x90), ("a", 0x91), ("b", 0x90)] {
            event(&mut h, id, [status, 64, 100]);
        }
        assert_eq!(h.voices.len(), 3);
        assert!(h.voices.iter().all(|v| v.pos.wire % 2 == 0));
        event(&mut h, "a", [0xb0, 64, 127]);
        event(&mut h, "a", [0x80, 64, 0]);
        event(&mut h, "b", [0xb0, 123, 0]);
        assert_eq!(h.voices.len(), 2);
        event(&mut h, "a", [0xb0, 64, 0]);
        assert_eq!(h.voices.len(), 1);
        assert_eq!(h.voices[0].channel.1, 1);
    }
}
