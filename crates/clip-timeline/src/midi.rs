//! Imports and exports Standard MIDI Files without device access.

use std::sync::atomic::{AtomicBool, Ordering};

use midly::live::LiveEvent;
use midly::{MidiMessage, TrackEventKind, num::u4};

mod expression;
mod read;
mod write;

pub use read::{Capture, InputMode, RecordedPart, import};
pub use write::export;

const FILE_LIMIT: usize = 32 * 1024 * 1024;
const EVENT_LIMIT: usize = 200_000;
const SYSEX_LIMIT: usize = (1 << 20) + 2;

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("MIDI file operation cancelled".into());
    }
    Ok(())
}

fn channel_bytes(channel: u4, message: MidiMessage) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(3);
    LiveEvent::Midi { channel, message }
        .write_std(&mut bytes)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn framed_sysex(data: &[u8]) -> bool {
    matches!(data, [0xf0, payload @ .., 0xf7] if payload.iter().all(|b| *b < 0x80))
}

pub(crate) fn file_event(data: &[u8]) -> Result<TrackEventKind<'_>, String> {
    if data.len() <= SYSEX_LIMIT && framed_sysex(data) {
        return Ok(TrackEventKind::SysEx(&data[1..]));
    }
    if let [status @ 0x80..=0xef, rest @ ..] = data {
        let expected = match status >> 4 {
            0xc | 0xd => 1,
            _ => 2,
        };
        if rest.len() == expected
            && rest.iter().all(|byte| *byte < 0x80)
            && let Ok(LiveEvent::Midi { channel, message }) = LiveEvent::parse(data)
        {
            return Ok(TrackEventKind::Midi { channel, message });
        }
    }
    Err("Invalid or unsupported MIDI event".into())
}

#[cfg(test)]
mod tests;
