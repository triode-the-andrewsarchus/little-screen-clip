//! Convert live channel messages into packets for an isolated instrument.

use super::{Member, Message, POLY_LIMIT, Stream};
use crate::{
    Sequence, Slot, Tuning,
    midi::{InputMode, file_event},
};
use midly::TrackEventKind;
use std::collections::VecDeque;

const BLOCK_MESSAGES: usize = 16_384;
// One input controller may expand to an RPN operation on 15 member channels.
const BLOCK_RESERVE: usize = 80;
const GATE_LIMIT: usize = 4096;

struct Gate {
    channel: u8,
    key: u8,
    output: Option<u8>,
}

/// A bounded MIDI stream for a live instrument slot.
pub struct LiveNotes {
    keys: [u8; 2],
    velocities: [u8; 2],
    input_master: Option<u8>,
    gates: VecDeque<Gate>,
    pending: Vec<Message>,
    tuned: Option<Box<Tuned>>,
}

impl LiveNotes {
    /// Creates a stream with the slot's key and velocity zones.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid instrument settings or tuning.
    pub fn new(s: &Sequence, slot: &Slot, mode: InputMode, range: u8) -> Result<Self, String> {
        if !slot.device.midi || !slot.valid() || !s.tuning.valid() {
            return Err("Invalid live MIDI instrument settings".into());
        }
        let master = match mode {
            InputMode::Midi => None,
            InputMode::Lower => Some(0),
            InputMode::Upper => Some(15),
        };
        let range = range.clamp(1, 96);
        let tuned = (!s.tuning.standard()).then(|| Box::new(Tuned::new(s, master, range)));
        let mut setup = Stream::default();
        if let Some(tuned) = &tuned {
            setup.zone(0., tuned.master, tuned.range)?;
        } else if let Some(channel) = master {
            setup.zone(0., channel, range)?;
        }
        Ok(Self {
            keys: slot.keys,
            velocities: slot.velocity,
            input_master: master,
            gates: VecDeque::new(),
            pending: setup
                .0
                .into_iter()
                .map(|e| (0, e.data[0], e.data[1], e.data[2]))
                .collect(),
            tuned,
        })
    }

    /// Queues one complete MIDI channel message.
    ///
    /// # Errors
    ///
    /// Returns an error for malformed input, exhausted MPE channels, pitches
    /// outside the configured range, or a full input buffer.
    pub fn push(&mut self, message: &[u8]) -> Result<(), String> {
        if message.len() > 3 || !matches!(file_event(message)?, TrackEventKind::Midi { .. }) {
            return Err("Only complete MIDI channel messages can be monitored".into());
        }
        if self.pending.len() + BLOCK_RESERVE > BLOCK_MESSAGES {
            return Err("Live MIDI block is full".into());
        }
        let status = message[0];
        let channel = status & 15;
        let a = message[1];
        let b = message.get(2).copied().unwrap_or(0);
        match (status & 0xf0, b) {
            (0x90, 1..) => self.attack(channel, a, b),
            (0x80, _) | (0x90, 0) => {
                self.release(channel, status, a, b);
                Ok(())
            }
            (0xb0, _) if matches!(a, 120 | 123..=127) => {
                let global = self.input_master == Some(channel);
                self.gates.retain(|g| !global && g.channel != channel);
                self.control(status, a, b)
            }
            _ => self.control(status, a, b),
        }
    }

    /// Appends queued messages at frame zero of the next block.
    ///
    /// # Errors
    ///
    /// Returns an error if the combined packet exceeds the plug-in block limit.
    pub fn flush(&mut self, out: &mut Vec<Message>) -> Result<(), String> {
        if out.len().saturating_add(self.pending.len()) > BLOCK_MESSAGES {
            return Err("Too many MIDI messages in the plug-in block".into());
        }
        out.append(&mut self.pending);
        Ok(())
    }

    fn attack(&mut self, channel: u8, key: u8, velocity: u8) -> Result<(), String> {
        if self.gates.len() >= GATE_LIMIT {
            return Err("Too many held live MIDI gates".into());
        }
        let route = if !(self.keys[0]..=self.keys[1]).contains(&key)
            || !(self.velocities[0]..=self.velocities[1]).contains(&velocity)
        {
            Ok(None)
        } else if let Some(tuned) = &mut self.tuned {
            tuned
                .attack(&mut self.pending, channel, key, velocity)
                .map(Some)
        } else {
            self.pending.push((0, 0x90 | channel, key, velocity));
            Ok(Some(channel))
        };
        self.gates.push_back(Gate {
            channel,
            key,
            output: route.as_ref().copied().unwrap_or(None),
        });
        route.map(|_| ())
    }

    fn release(&mut self, channel: u8, status: u8, key: u8, velocity: u8) {
        let Some(index) = self
            .gates
            .iter()
            .position(|gate| gate.channel == channel && gate.key == key)
        else {
            return;
        };
        if let Some(output) = self.gates.remove(index).and_then(|gate| gate.output) {
            if let Some(tuned) = &mut self.tuned {
                tuned.release(&mut self.pending, output, velocity);
            } else {
                self.pending.push((0, status, key, velocity));
            }
        }
    }

    fn control(&mut self, status: u8, a: u8, b: u8) -> Result<(), String> {
        if let Some(tuned) = &mut self.tuned {
            tuned.message(&mut self.pending, status, a, b)
        } else {
            self.pending.push((0, status, a, b));
            Ok(())
        }
    }
}

#[derive(Clone, Copy)]
struct Controls {
    wheel: f64,
    range: [u8; 2],
    rpn: [u8; 2],
    pressure: u8,
    timbre: u8,
    sustain: bool,
}

impl Controls {
    fn new(range: u8) -> Self {
        Self {
            wheel: 0.,
            range: [range, 0],
            rpn: [127; 2],
            pressure: 0,
            timbre: 64,
            sustain: false,
        }
    }

    fn bend(self) -> f64 {
        self.wheel * (f64::from(self.range[0]) + f64::from(self.range[1]) / 100.)
    }
}

struct Voice {
    source: (u8, u8),
    member: Member,
    lift: Option<u8>,
}

struct Tuned {
    tuning: Tuning,
    input_master: Option<u8>,
    master: u8,
    range: u8,
    controls: [Controls; 16],
    voices: [Option<Voice>; 16],
}

impl Tuned {
    fn new(s: &Sequence, input_master: Option<u8>, range: u8) -> Self {
        let member_range = if input_master.is_some() { range } else { 2 };
        let mut controls = [Controls::new(member_range); 16];
        if let Some(master) = input_master {
            controls[usize::from(master)] = Controls::new(2);
        }
        Self {
            tuning: s.tuning.clone(),
            input_master,
            master: input_master.unwrap_or(0),
            // Leave room for the input master and the nearest-key residual.
            range: s.bend_range.clamp(1, 96).max(member_range + 3),
            controls,
            voices: std::array::from_fn(|_| None),
        }
    }

    fn attack(
        &mut self,
        out: &mut Vec<Message>,
        channel: u8,
        key: u8,
        velocity: u8,
    ) -> Result<u8, String> {
        let member = (0..16)
            .find(|&c| c != self.master && self.voices[usize::from(c)].is_none())
            .ok_or(POLY_LIMIT)?;
        let controls = self.controls[usize::from(channel)];
        let voice = Voice {
            source: (channel, key),
            member: Member::new(member, key, &self.tuning, self.range),
            lift: None,
        };
        self.wheel(out, &voice)?;
        out.extend([
            (0, 0xd0 | member, controls.pressure, 0),
            (0, 0xb0 | member, 74, controls.timbre),
            (0, 0x90 | member, voice.member.key, velocity),
        ]);
        self.voices[usize::from(member)] = Some(voice);
        Ok(member)
    }

    fn release(&mut self, out: &mut Vec<Message>, member: u8, velocity: u8) {
        let index = usize::from(member);
        if let Some(voice) = &self.voices[index] {
            if self.pedal(voice.source.0) {
                if let Some(voice) = &mut self.voices[index] {
                    voice.lift = Some(velocity);
                }
            } else {
                out.push((0, 0x80 | member, voice.member.key, velocity));
                self.voices[index] = None;
            }
        }
    }

    fn pedal(&self, channel: u8) -> bool {
        self.controls[usize::from(channel)].sustain
            || self
                .input_master
                .is_some_and(|master| self.controls[usize::from(master)].sustain)
    }

    fn release_pedal(&mut self, out: &mut Vec<Message>) {
        for member in 0..16 {
            if let Some(voice) = &self.voices[member]
                && let Some(velocity) = voice.lift
                && !self.pedal(voice.source.0)
            {
                out.push((0, 0x80 | voice.member.channel, voice.member.key, velocity));
                self.voices[member] = None;
            }
        }
    }

    fn wheel(&self, out: &mut Vec<Message>, voice: &Voice) -> Result<(), String> {
        let channel = voice.source.0;
        let master = self
            .input_master
            .filter(|&master| master != channel)
            .map_or(0., |master| self.controls[usize::from(master)].bend());
        let bend = voice
            .member
            .bend(master + self.controls[usize::from(channel)].bend())?;
        out.push((
            0,
            0xe0 | voice.member.channel,
            (bend & 127) as u8,
            (bend >> 7) as u8,
        ));
        Ok(())
    }

    fn affects(&self, channel: u8, voice: &Voice) -> bool {
        self.input_master == Some(channel) || voice.source.0 == channel
    }

    fn retune_with(
        &mut self,
        out: &mut Vec<Message>,
        channel: u8,
        controls: Controls,
    ) -> Result<(), String> {
        let previous = std::mem::replace(&mut self.controls[usize::from(channel)], controls);
        let start = out.len();
        let result = self
            .voices
            .iter()
            .flatten()
            .filter(|voice| self.affects(channel, voice))
            .try_for_each(|voice| self.wheel(out, voice));
        if result.is_err() {
            self.controls[usize::from(channel)] = previous;
            out.truncate(start);
        }
        result
    }

    fn message(&mut self, out: &mut Vec<Message>, status: u8, a: u8, b: u8) -> Result<(), String> {
        let channel = status & 15;
        let controls = &mut self.controls[usize::from(channel)];
        match status & 0xf0 {
            0xa0 => {
                for voice in self
                    .voices
                    .iter()
                    .flatten()
                    .filter(|v| v.source == (channel, a))
                {
                    out.push((0, 0xd0 | voice.member.channel, b, 0));
                }
            }
            0xb0 => self.controller(out, channel, a, b)?,
            0xc0 => out.push((0, 0xc0 | self.master, a, b)),
            0xd0 => {
                controls.pressure = a;
                self.forward(out, channel, 0xd0, a, b, false);
            }
            0xe0 => {
                let wheel = (f64::from(a) + 128. * f64::from(b) - 8192.) / 8192.;
                let updated = Controls { wheel, ..*controls };
                self.retune_with(out, channel, updated)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn forward(
        &self,
        out: &mut Vec<Message>,
        channel: u8,
        status: u8,
        a: u8,
        b: u8,
        fallback: bool,
    ) {
        if self.input_master == Some(channel) {
            out.push((0, status | self.master, a, b));
            return;
        }
        let start = out.len();
        for voice in self
            .voices
            .iter()
            .flatten()
            .filter(|v| v.source.0 == channel)
        {
            out.push((0, status | voice.member.channel, a, b));
        }
        if fallback && out.len() == start {
            out.push((0, status | self.master, a, b));
        }
    }

    fn controller(
        &mut self,
        out: &mut Vec<Message>,
        channel: u8,
        cc: u8,
        value: u8,
    ) -> Result<(), String> {
        let controls = &mut self.controls[usize::from(channel)];
        match cc {
            0 | 32 => out.push((0, 0xb0 | self.master, cc, value)),
            6 | 38 | 96..=101 => self.parameter(out, channel, cc, value)?,
            64 => {
                controls.sustain = value >= 64;
                self.forward(out, channel, 0xb0, cc, value, false);
                self.release_pedal(out);
            }
            74 => {
                controls.timbre = value;
                self.forward(out, channel, 0xb0, cc, value, false);
            }
            120 | 123..=127 => self.clear(out, channel, cc, value),
            121 => {
                let updated = Controls {
                    range: controls.range,
                    ..Controls::new(2)
                };
                let start = out.len();
                self.forward(out, channel, 0xb0, cc, value, false);
                if let Err(error) = self.retune_with(out, channel, updated) {
                    out.truncate(start);
                    return Err(error);
                }
                self.release_pedal(out);
            }
            _ => self.forward(out, channel, 0xb0, cc, value, true),
        }
        Ok(())
    }

    fn parameter(
        &mut self,
        out: &mut Vec<Message>,
        channel: u8,
        cc: u8,
        value: u8,
    ) -> Result<(), String> {
        let controls = &mut self.controls[usize::from(channel)];
        match cc {
            101 | 100 => controls.rpn[usize::from(101 - cc)] = value,
            98 | 99 => {
                controls.rpn = [127; 2];
                self.forward(out, channel, 0xb0, cc, value, true);
            }
            6 | 38 if controls.rpn == [0, 0] => {
                let mut updated = *controls;
                if cc == 6 {
                    updated.range[0] = value;
                } else {
                    updated.range[1] = value.min(99);
                }
                self.retune_with(out, channel, updated)?;
            }
            // The output member range and zone are set when the stream opens.
            _ if matches!(controls.rpn, [0, 0 | 6]) => {}
            _ if controls.rpn != [127; 2] => {
                let [msb, lsb] = controls.rpn;
                for (cc, value) in [(101, msb), (100, lsb), (cc, value), (101, 127), (100, 127)] {
                    self.forward(out, channel, 0xb0, cc, value, true);
                }
            }
            _ => self.forward(out, channel, 0xb0, cc, value, true),
        }
        Ok(())
    }

    fn clear(&mut self, out: &mut Vec<Message>, channel: u8, cc: u8, value: u8) {
        for member in 0..16 {
            let Some(voice) = &self.voices[member] else {
                continue;
            };
            if !self.affects(channel, voice) {
                continue;
            }
            if cc == 120 {
                let status = 0xb0 | voice.member.channel;
                out.extend([(0, status, cc, value), (0, status, 64, 0)]);
                self.voices[member] = None;
            } else if voice.lift.is_none() {
                self.release(out, voice.member.channel, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Device;

    fn slot() -> Slot {
        Slot::new(
            1,
            Device {
                name: "Instrument".into(),
                inputs: 0,
                outputs: 2,
                midi: true,
                ara: false,
                parameters: vec![],
                latency: 0,
            },
            "CLAP".into(),
            String::new(),
        )
    }

    #[test]
    fn direct_midi_pairs_filtered_retriggers_and_preserves_other_messages() {
        let mut slot = slot();
        std::sync::Arc::make_mut(&mut slot.device).inputs = 2;
        slot.keys = [60, 72];
        slot.velocity = [80, 127];
        let mut live = LiveNotes::new(&Sequence::default(), &slot, InputMode::Midi, 48).unwrap();
        for message in [
            &[0x93, 68, 20][..],
            &[0x93, 68, 90],
            &[0x93, 50, 90],
            &[0x83, 68, 70],
            &[0xe3, 0, 96],
            &[0xc3, 5],
            &[0x83, 68, 40],
            &[0x83, 50, 0],
        ] {
            live.push(message).unwrap();
        }
        let mut out = vec![(1, 0xb3, 7, 127)];
        live.flush(&mut out).unwrap();
        assert_eq!(
            out,
            [
                (1, 0xb3, 7, 127),
                (0, 0x93, 68, 90),
                (0, 0xe3, 0, 96),
                (0, 0xc3, 5, 0),
                (0, 0x83, 68, 40),
            ]
        );
    }

    #[test]
    fn direct_mpe_sets_up_the_selected_zone_once() {
        for (mode, master, member) in [(InputMode::Lower, 0, 15), (InputMode::Upper, 15, 0)] {
            let mut live = LiveNotes::new(&Sequence::default(), &slot(), mode, 12).unwrap();
            live.push(&[0x90 | member, 68, 80]).unwrap();
            let mut out = Vec::new();
            live.flush(&mut out).unwrap();
            assert_eq!(out[1], (0, 0xb0 | master, 100, 6));
            assert!(out.contains(&(0, 0xb0 | member, 6, 12)));
            assert_eq!(out.last(), Some(&(0, 0x90 | member, 68, 80)));
            out.clear();
            live.push(&[0xb0 | master, 123, 0]).unwrap();
            live.push(&[0x80 | member, 68, 0]).unwrap();
            live.flush(&mut out).unwrap();
            assert_eq!(out, [(0, 0xb0 | master, 123, 0)]);
        }
    }

    #[test]
    fn reanchoring_equal_temperament_retunes_both_live_and_sequenced_midi() {
        use crate::{Kind, Note, Track};
        let mut track = Track::new(1, Kind::Instrument, "Reanchored");
        track.sequence.tuning.root = 60;
        track.sequence.notes.push(Note::new(2, 0., 1., 60, 1.));
        assert_eq!(track.sequence.tuning.pitch(60), 69.);
        let events = crate::performance::messages(&track).unwrap();
        assert!(events.iter().any(|e| e.data == [0x91, 69, 127]));
        let mut live = LiveNotes::new(&track.sequence, &slot(), InputMode::Midi, 2).unwrap();
        live.push(&[0x90, 60, 127]).unwrap();
        let mut out = Vec::new();
        live.flush(&mut out).unwrap();
        assert!(out.contains(&(0, 0x91, 69, 127)));
    }

    #[test]
    fn tuned_bends_keep_residual_and_expression_follows_output_member() {
        let s = Sequence {
            tuning: Tuning::equal(24),
            bend_range: 2,
            ..Sequence::default()
        };
        let mut live = LiveNotes::new(&s, &slot(), InputMode::Upper, 12).unwrap();
        // In 24-EDO these inputs sound at MIDI pitches 69.5 and 70.
        // Both map to key 70, so the first member keeps a -50 cent residual.
        live.push(&[0x99, 70, 100]).unwrap();
        live.push(&[0x99, 71, 75]).unwrap();
        live.push(&[0xe9, 0, 96]).unwrap();
        live.push(&[0xef, 0, 96]).unwrap();
        live.push(&[0xd9, 66]).unwrap();
        live.push(&[0xb9, 74, 88]).unwrap();
        live.push(&[0xa9, 71, 33]).unwrap();
        let mut out = Vec::new();
        live.flush(&mut out).unwrap();
        let bend = |semitones: f64, channel: u8| {
            let word = ((1. + semitones / 15.) * 8192.).round() as u16;
            (0, 0xe0 | channel, (word & 127) as u8, (word >> 7) as u8)
        };
        assert_eq!(out[96], bend(-0.5, 0));
        assert_eq!(out[99], (0, 0x90, 70, 100));
        assert_eq!(out[103], (0, 0x91, 70, 75));
        assert_eq!(
            out[104..108],
            [bend(5.5, 0), bend(6., 1), bend(6.5, 0), bend(7., 1)]
        );
        assert_eq!(
            out[108..],
            [
                (0, 0xd0, 66, 0),
                (0, 0xd1, 66, 0),
                (0, 0xb0, 74, 88),
                (0, 0xb1, 74, 88),
                (0, 0xd1, 33, 0),
            ]
        );
    }

    #[test]
    fn sustained_members_are_reserved_and_release_velocity_survives() {
        let s = Sequence {
            tuning: Tuning::equal(19),
            ..Sequence::default()
        };
        let mut live = LiveNotes::new(&s, &slot(), InputMode::Midi, 48).unwrap();
        live.push(&[0xb3, 64, 127]).unwrap();
        for _ in 0..15 {
            live.push(&[0x93, 69, 110]).unwrap();
        }
        live.push(&[0x83, 69, 51]).unwrap();
        assert_eq!(live.push(&[0x93, 70, 110]).unwrap_err(), POLY_LIMIT);
        let mut out = Vec::new();
        live.flush(&mut out).unwrap();
        assert!(!out.iter().any(|e| e.1 & 0xf0 == 0x80));
        out.clear();
        live.push(&[0xb3, 64, 0]).unwrap();
        live.push(&[0x83, 70, 0]).unwrap();
        live.push(&[0x93, 71, 110]).unwrap();
        live.flush(&mut out).unwrap();
        let release = out.iter().position(|e| *e == (0, 0x81, 69, 51)).unwrap();
        assert!(out[release + 1..].iter().any(|e| e.1 == 0x91));
    }
}
