//! Recognition and decoding of MIDI Polyphonic Expression member channels.

use midly::{MidiMessage, TrackEventKind};

use crate::{Event, Note, Point, Shape};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Zone {
    pub master: u8,
    members: u16,
}

impl Zone {
    pub fn from_size(master: u8, count: u8) -> Option<Self> {
        if !(1..=15).contains(&count) {
            return None;
        }
        let members = (1_u16 << count) - 1;
        Some(Self {
            master,
            members: if master == 0 {
                members << 1
            } else {
                members << (15 - count)
            },
        })
    }

    pub fn part(self, channel: u8) -> u8 {
        if self.member(channel) {
            self.master
        } else {
            channel
        }
    }

    pub fn member(self, channel: u8) -> bool {
        self.members & (1 << channel) != 0
    }
}

#[derive(Clone, Copy)]
struct RegisteredParameter {
    number: [u8; 2],
    selectors: [Option<usize>; 2],
    discard_null: bool,
}

impl Default for RegisteredParameter {
    fn default() -> Self {
        Self {
            number: [127; 2],
            selectors: [None; 2],
            discard_null: false,
        }
    }
}

impl RegisteredParameter {
    fn select(&mut self, controller: u8, value: u8, event: usize) -> bool {
        match controller {
            101 | 100 => {
                let discard = self.discard_null && value == 127;
                let byte = usize::from(101 - controller);
                self.number[byte] = value;
                self.selectors[byte] = (!discard).then_some(event);
                self.discard_null = discard && self.number != [127; 2];
                discard
            }
            99 | 98 => {
                *self = Self::default();
                false
            }
            _ => false,
        }
    }
}

pub(super) fn find_zone<'a>(
    events: impl IntoIterator<Item = TrackEventKind<'a>>,
) -> Result<Option<Zone>, &'static str> {
    let mut registrations = [RegisteredParameter::default(); 16];
    let mut notes = [0_u128; 16];
    let mut overlap = 0_u16;
    let mut used_channels = 0_u16;
    let mut zones = [None; 2];
    let mut changing = false;
    for kind in events {
        let TrackEventKind::Midi { channel, message } = kind else {
            continue;
        };
        let ch = usize::from(channel.as_int());
        match message {
            MidiMessage::Controller { controller, value } if matches!(ch, 0 | 15) => {
                let controller = controller.as_int();
                let rpn = &mut registrations[ch];
                if controller == 6 && rpn.number == [0, 6] {
                    let previous: Option<Zone> = zones[ch / 15];
                    let next = Zone::from_size(channel.as_int(), value.as_int());
                    let members = previous.map_or(0, |z| z.members) | next.map_or(0, |z| z.members);
                    changing |= previous != next && members & used_channels != 0;
                    zones[ch / 15] = next;
                }
                rpn.select(controller, value.as_int(), 0);
            }
            MidiMessage::NoteOn { key, vel } if vel.as_int() != 0 => {
                if notes[ch] > 0 {
                    overlap |= 1 << ch;
                }
                notes[ch] |= 1 << key.as_int();
                used_channels |= 1 << ch;
            }
            MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. } => {
                notes[ch] &= !(1 << key.as_int());
            }
            _ => {}
        }
    }
    if changing || zones.iter().flatten().count() > 1 {
        return Err("Changing or simultaneous MPE zones were retained as channel MIDI");
    }
    let zone = zones.into_iter().flatten().next();
    if zone.is_some_and(|z| z.members & overlap != 0) {
        return Err("Overlapping notes on an MPE member channel were retained as channel MIDI");
    }
    Ok(zone)
}

#[derive(Clone, Copy)]
struct Member {
    rpn: RegisteredParameter,
    range: u8,
    fine_range: u8,
    values: [Option<f32>; 3],
    note: Option<usize>,
}

impl Default for Member {
    fn default() -> Self {
        Self {
            rpn: RegisteredParameter::default(),
            range: 48,
            fine_range: 0,
            values: [None; 3],
            note: None,
        }
    }
}

pub(super) struct Expression {
    zone: Zone,
    channels: [Member; 16],
    pub bend_range: u8,
}

impl Expression {
    pub fn new(zone: Zone) -> Self {
        Self {
            zone,
            channels: [Member::default(); 16],
            bend_range: 48,
        }
    }

    pub fn set_initial_range(&mut self, range: u8) {
        self.bend_range = range.clamp(1, 96);
        for channel in &mut self.channels {
            channel.range = self.bend_range;
        }
    }

    pub fn note_on(&mut self, note: &mut Note, index: usize) {
        if self.zone.member(note.channel) {
            let member = &mut self.channels[usize::from(note.channel)];
            member.note = Some(index);
            for (index, value) in member.values.into_iter().enumerate() {
                if let Some(value) = value {
                    add_point(note, index, note.beat, value);
                }
            }
        }
    }

    pub fn export_channel(&self, channel: u8) -> u8 {
        if channel == self.zone.master {
            0
        } else {
            channel
        }
    }

    pub fn note_off(&mut self, channel: u8) {
        self.channels[usize::from(channel)].note = None;
    }

    pub fn event(
        &mut self,
        channel: u8,
        message: MidiMessage,
        beat: f64,
        notes: &mut [Note],
        events: &mut [Event],
    ) -> bool {
        if let MidiMessage::Controller { controller, value } = message
            && self.rpn_event(channel, controller.as_int(), value.as_int(), events)
        {
            return true;
        }
        let member = &mut self.channels[usize::from(channel)];
        if !self.zone.member(channel) {
            return false;
        }
        let (index, value) = match message {
            MidiMessage::PitchBend { bend } => (
                0,
                bend.as_f32() * (f32::from(member.range) * 100.0 + f32::from(member.fine_range)),
            ),
            MidiMessage::ChannelAftertouch { vel } => (1, f32::from(vel.as_int()) / 127.0),
            MidiMessage::Controller { controller, value } if controller.as_int() == 74 => {
                (2, f32::from(value.as_int()) / 127.0)
            }
            _ => return false,
        };
        member.values[index] = Some(value);
        if let Some(note) = member.note {
            add_point(&mut notes[note], index, beat, value);
        }
        true
    }
    fn rpn_event(&mut self, channel: u8, controller: u8, value: u8, events: &mut [Event]) -> bool {
        let member = &mut self.channels[usize::from(channel)];
        if member.rpn.select(controller, value, events.len()) {
            return true;
        }
        let member_range = member.rpn.number == [0, 0] && self.zone.member(channel);
        let zone_setup = member.rpn.number == [0, 6] && channel == self.zone.master;
        if !matches!(controller, 6 | 38) || !(member_range || zone_setup) {
            return false;
        }
        if member_range {
            if controller == 6 {
                member.range = value;
            } else {
                member.fine_range = value;
            }
            let range = member.range.saturating_add(u8::from(member.fine_range > 0));
            self.bend_range = self.bend_range.max(range);
        }
        for index in member.rpn.selectors.into_iter().flatten() {
            if let Some(event) = events.get_mut(index) {
                event.data.clear();
            }
        }
        // The exporter writes its own RPN reset after rebuilding this setup.
        member.rpn.discard_null = true;
        true
    }
}

fn add_point(note: &mut Note, lane: usize, beat: f64, value: f32) {
    let curve = match lane {
        0 => &mut note.pitch,
        1 => &mut note.pressure,
        _ => &mut note.timbre,
    };
    curve.shape = Shape::Hold;
    if curve.points.is_empty() && beat > note.beat {
        let default = if lane == 2 { 0.5 } else { 0.0 };
        curve.points.push(Point::new(note.beat, default));
    }
    if let Some(point) = curve.points.last_mut().filter(|p| p.time == beat) {
        point.value = value;
    } else {
        curve.points.push(Point::new(beat, value));
    }
}
