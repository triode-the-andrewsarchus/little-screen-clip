//! Native panels have their own processing instance, so editor timers,
//! crashes and window lifetimes are independent of the audible processor.
//! Mirror a bounded interval of input for meters, scopes and keyboard LEDs.
//! The producer never waits for the editor or allocates a packet.
use super::{Authorized, Id, Location};
use base64::prelude::*;
use serde::Serialize;
use std::{
    ops::Range,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

type Event = (u32, u8, u8, u8);
const BLOCKS: usize = 64;
const EVENTS: usize = 2048;

#[derive(Default, Debug)]
pub(super) struct Feed(Mutex<Weak<Inbox>>);

struct Inbox {
    slot: Id,
    queue: Mutex<Batch>,
    missed: AtomicBool,
}

pub(super) struct Monitor {
    inbox: Arc<Inbox>,
    spare: Batch,
}

struct Batch {
    chunks: Vec<Chunk>,
    pcm: Vec<[f32; 2]>,
    events: Vec<Event>,
}

struct Chunk {
    rate: u32,
    frames: Range<usize>,
    events: Range<usize>,
    location: Location,
    tempo: f64,
    reset: bool,
}

#[derive(Serialize)]
pub(super) struct Block<'a> {
    rate: u32,
    audio: String,
    midi: &'a [Event],
    location: Location,
    tempo: f64,
    reset: bool,
}

impl Feed {
    pub(super) fn listen(&self, slot: Id) -> Monitor {
        let inbox = Arc::new(Inbox {
            slot,
            queue: Mutex::new(Batch::new()),
            missed: AtomicBool::new(false),
        });
        if let Ok(mut listener) = self.0.lock() {
            *listener = Arc::downgrade(&inbox);
        }
        Monitor {
            inbox,
            spare: Batch::new(),
        }
    }

    fn deliver(&self, slot: Id, send: impl FnOnce(&mut Batch, bool)) {
        let Some(inbox) = self.0.try_lock().ok().and_then(|s| s.upgrade()) else {
            return;
        };
        if inbox.slot != slot {
            return;
        }
        if let Ok(mut queue) = inbox.queue.try_lock() {
            send(&mut queue, inbox.missed.swap(false, Ordering::Relaxed));
        } else {
            inbox.missed.store(true, Ordering::Relaxed);
        }
    }
}

impl Authorized {
    pub fn preview_input(
        &self,
        id: Id,
        rate: u32,
        audio: &[[f32; 2]],
        midi: &[Event],
        location: Location,
        tempo: f64,
    ) {
        self.feed.deliver(id, |q, reset| {
            q.append(rate, audio, midi, location, tempo, reset)
        });
    }
}

impl Batch {
    fn new() -> Self {
        Self {
            chunks: Vec::with_capacity(BLOCKS),
            pcm: Vec::with_capacity(BLOCKS * 512),
            events: Vec::with_capacity(EVENTS),
        }
    }

    fn clear(&mut self) {
        self.chunks.clear();
        self.pcm.clear();
        self.events.clear();
    }

    fn append(
        &mut self,
        rate: u32,
        audio: &[[f32; 2]],
        midi: &[Event],
        location: Location,
        tempo: f64,
        mut reset: bool,
    ) {
        if self.chunks.len() == BLOCKS || self.events.len() + midi.len() > EVENTS {
            self.clear();
            reset = true;
        }
        // No bank/program changes, MIDI-learn CCs or automation. Those
        // would modify the settings a subsequent editor gesture saves.
        let first = self.events.len();
        if midi.len() <= 512 {
            self.events
                .extend(
                    midi.iter()
                        .copied()
                        .filter(|&(_, status, cc, _)| match status & 0xf0 {
                            0x80 | 0x90 | 0xa0 | 0xd0 | 0xe0 => true,
                            0xb0 => matches!(cc, 64 | 74 | 120 | 123),
                            _ => false,
                        }),
                );
        } else {
            reset = true;
        }
        let start = self.pcm.len();
        self.pcm.extend_from_slice(audio);
        self.chunks.push(Chunk {
            rate,
            frames: start..self.pcm.len(),
            events: first..self.events.len(),
            location,
            tempo,
            reset,
        });
    }
}

impl Monitor {
    pub(super) fn take(&mut self) -> Vec<Block<'_>> {
        let q = &mut self.spare;
        q.clear();
        if let Ok(mut next) = self.inbox.queue.lock() {
            std::mem::swap(q, &mut next);
        }
        // Convert and encode *after* releasing the queue.
        for pair in &mut q.pcm {
            *pair = pair.map(|x| f32::from_bits(x.to_bits().to_le()));
        }
        q.chunks
            .iter()
            .map(|chunk| Block {
                rate: chunk.rate,
                audio: BASE64_STANDARD.encode(bytemuck::cast_slice(&q.pcm[chunk.frames.clone()])),
                midi: &q.events[chunk.events.clone()],
                location: chunk.location,
                tempo: chunk.tempo,
                reset: chunk.reset,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn send(feed: &Feed, slot: Id, at: i64) {
        let pos = Location {
            frame: at,
            beat: 0.,
            bar: 1,
            downbeat: 0.,
            meter: [4, 4],
            cycle: None,
            recording: false,
            playing: None,
        };
        feed.deliver(slot, |q, reset| {
            q.append(
                48000,
                &[[0.5, -0.25]; 8],
                &[(0, 0xc0, 1, 0), (0, 0x90, 60, 90), (5, 0xe1, 12, 63)],
                pos,
                120.,
                reset,
            )
        });
    }

    #[test]
    fn late_paint_recovers_with_latest_data_and_releases_stale_keys() {
        let feed = Feed::default();
        let mut monitor = feed.listen(2);
        send(&feed, 1, -1);
        assert!(monitor.take().is_empty());
        for at in 0..=BLOCKS {
            send(&feed, 2, at as i64);
        }
        let latest = monitor.take();
        assert_eq!(latest.len(), 1);
        assert!(latest[0].reset);
        assert_eq!(latest[0].location.frame, BLOCKS as i64);
        assert_eq!(latest[0].midi, &[(0, 0x90, 60, 90), (5, 0xe1, 12, 63)]);
        let bytes = BASE64_STANDARD.decode(&latest[0].audio).unwrap();
        assert_eq!(bytes.len(), 64);
        assert_eq!(&bytes[4..8], &(-0.25f32).to_le_bytes());
        assert!(monitor.take().is_empty());
    }

    #[test]
    fn producer_never_waits_for_ui_and_reopening_supersedes_a_closing_window() {
        let feed = Feed::default();
        let mut old = feed.listen(3);
        let mut monitor = feed.listen(3);
        let guard = monitor.inbox.queue.lock().unwrap();
        send(&feed, 3, 8);
        drop(guard);
        send(&feed, 3, 16);
        assert!(old.take().is_empty());
        assert!(monitor.take()[0].reset);
        send(&feed, 3, 24);
        assert!(!monitor.take()[0].reset);
        drop(monitor);
        assert!(feed.0.lock().unwrap().upgrade().is_none());
    }
}
