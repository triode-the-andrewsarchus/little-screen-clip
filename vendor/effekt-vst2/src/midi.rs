// SPDX-License-Identifier: MIT OR Apache-2.0
//
// Original to Effekt and offered under MIT OR Apache-2.0. The MIDI-list
// layout was informed by DISTRHO/DPF distrho/src/DistrhoPluginVST2.cpp (ISC,
// Copyright (C) 2012-2024 Filipe Coelho) and 115dkk/vst-audio (MIT OR
// Apache-2.0, Copyright (c) 2026 115dkk). This is a fundamentally different
// implementation; the original authors' attribution is preserved in the
// repository NOTICE.

//! Translation between the core MIDI model and the VST 2 event buffer.
//!
//! VST 2 keeps channel-voice messages in a fixed [`MidiEvent`] and longer
//! payloads in a [`SysExEvent`] that points at bytes owned by the caller. This
//! module encodes outgoing events, decodes incoming ones, and links both kinds
//! into an [`EventList`].

use crate::abi::{self, EventList as VstEventList, MAX_EVENTS, MidiEvent, SysExEvent};
use effekt_core::events::MidiData;

/// Encoded MIDI bytes plus how many of them are meaningful.
pub(crate) struct RawMidi {
    pub(crate) len: u8,
    pub(crate) data: [u8; 8],
}

impl RawMidi {
    /// Builds a channel-voice message from a status nibble and payload bytes.
    fn voice(status: u8, channel: u8, payload: &[u8]) -> Self {
        let mut data = [0u8; 8];
        data[0] = status | (channel & 0x0F);
        data[1..=payload.len()].copy_from_slice(payload);
        Self {
            len: 1 + payload.len() as u8,
            data,
        }
    }
}

/// Encodes a core MIDI value into raw status/data bytes.
///
/// Empty raw messages have nothing to transmit and yield `None`.
pub(crate) fn midi_to_bytes(midi: MidiData) -> Option<RawMidi> {
    let encoded = match midi {
        MidiData::NoteOn {
            channel,
            note,
            velocity,
        } => RawMidi::voice(0x90, channel, &[note, velocity]),
        MidiData::NoteOff {
            channel,
            note,
            velocity,
        } => RawMidi::voice(0x80, channel, &[note, velocity]),
        MidiData::PolyAftertouch {
            channel,
            note,
            pressure,
        } => RawMidi::voice(0xA0, channel, &[note, pressure]),
        MidiData::ControlChange {
            channel,
            controller,
            value,
        } => RawMidi::voice(0xB0, channel, &[controller, value]),
        MidiData::ProgramChange { channel, program } => RawMidi::voice(0xC0, channel, &[program]),
        MidiData::ChannelAftertouch { channel, pressure } => {
            RawMidi::voice(0xD0, channel, &[pressure])
        }
        MidiData::PitchBend { channel, value } => {
            let lsb = (value & 0x7F) as u8;
            let msb = ((value >> 7) & 0x7F) as u8;
            RawMidi::voice(0xE0, channel, &[lsb, msb])
        }
        MidiData::Raw { len, data } => RawMidi {
            len: len.min(8),
            data,
        },
    };

    (encoded.len > 0).then_some(encoded)
}

/// Decodes the four bytes stored in a VST 2 [`MidiEvent`].
///
/// A note-on with zero velocity is reported as note-off, matching the MIDI
/// convention plugins expect.
pub(crate) fn midi_body(bytes: [u8; 4]) -> MidiData {
    let status = bytes[0] & 0xF0;
    let channel = bytes[0] & 0x0F;
    let first = bytes[1];
    let second = bytes[2];

    match status {
        0x80 => MidiData::NoteOff {
            channel,
            note: first,
            velocity: second,
        },
        0x90 if second == 0 => MidiData::NoteOff {
            channel,
            note: first,
            velocity: 0,
        },
        0x90 => MidiData::NoteOn {
            channel,
            note: first,
            velocity: second,
        },
        0xA0 => MidiData::PolyAftertouch {
            channel,
            note: first,
            pressure: second,
        },
        0xB0 => MidiData::ControlChange {
            channel,
            controller: first,
            value: second,
        },
        0xC0 => MidiData::ProgramChange {
            channel,
            program: first,
        },
        0xD0 => MidiData::ChannelAftertouch {
            channel,
            pressure: first,
        },
        0xE0 => MidiData::PitchBend {
            channel,
            value: u16::from(first) | (u16::from(second) << 7),
        },
        _ => MidiData::Raw {
            len: 3,
            data: [bytes[0], first, second, 0, 0, 0, 0, 0],
        },
    }
}

/// Claims the next free event slot, or `None` when the list is full.
fn reserve(list: &mut VstEventList) -> Option<usize> {
    let slot = usize::try_from(list.num_events).ok()?;
    (slot < MAX_EVENTS).then_some(slot)
}

/// Reads a non-negative frame offset, saturating instead of wrapping.
fn frame_offset(offset: u32) -> i32 {
    i32::try_from(offset).unwrap_or(i32::MAX)
}

/// Points the list at `event` and advances the count.
fn link<T>(list: &mut VstEventList, slot: usize, event: *const T) {
    list.events[slot] = event.cast();
    list.num_events += 1;
}

/// Appends a channel-voice event at `offset` frames.
pub(crate) fn push_midi_event(
    list: &mut VstEventList,
    events: &mut [MidiEvent; MAX_EVENTS],
    offset: u32,
    bytes: &[u8; 8],
) {
    let Some(slot) = reserve(list) else {
        return;
    };
    let mut event = MidiEvent {
        kind: abi::VST_MIDI_TYPE,
        byte_size: (std::mem::size_of::<MidiEvent>() - 8) as i32,
        delta_frames: frame_offset(offset),
        ..MidiEvent::default()
    };
    event.midi_data.copy_from_slice(&bytes[..4]);
    events[slot] = event;
    link(list, slot, &raw const events[slot]);
}

/// Appends a `SysEx` event, copying up to eight payload bytes.
pub(crate) fn push_sysex_event(
    list: &mut VstEventList,
    events: &mut [SysExEvent; MAX_EVENTS],
    bytes: &mut [[u8; 8]; MAX_EVENTS],
    offset: u32,
    data: &[u8],
) {
    let Some(slot) = reserve(list) else {
        return;
    };
    let length = data.len().min(8);
    bytes[slot][..length].copy_from_slice(&data[..length]);
    events[slot] = SysExEvent {
        kind: abi::VST_SYSEX_TYPE,
        byte_size: (std::mem::size_of::<SysExEvent>() - 8) as i32,
        delta_frames: frame_offset(offset),
        dump_bytes: length as i32,
        sysex_dump: bytes[slot].as_mut_ptr(),
        ..SysExEvent::default()
    };
    link(list, slot, &raw const events[slot]);
}
