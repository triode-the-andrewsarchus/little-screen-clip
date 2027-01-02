//! Pair packets produced ahead of time with the monotonic instant at which
//! the device starts reading each block. No MIDI heap storage, locks or
//! thread wake-ups pass through the device callback.
use super::{OutputLease, Shared};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(in super::super) type Packets = Vec<(u32, Vec<u8>)>;
const CAPACITY: usize = 16;

pub(super) struct Incoming {
    stamps: Consumer<Instant>,
    blocks: Consumer<Packets>,
    revision: usize,
    approval: usize,
    rate: u32,
}

impl OutputLease {
    pub fn attach(&self, rate: u32) -> Result<(Producer<Instant>, Producer<Packets>), String> {
        let (read, stamps) = RingBuffer::new(CAPACITY);
        let (queued, blocks) = RingBuffer::new(CAPACITY);
        let mut state = self.shared.state.lock().map_err(|e| e.to_string())?;
        if state.status.output.is_none()
            || self
                .shared
                .schedule_revision
                .load(std::sync::atomic::Ordering::Acquire)
                != self.revision
        {
            return Err("The MIDI connection has changed".into());
        }
        state.blocks = Some(Incoming {
            stamps,
            blocks,
            revision: self.revision,
            approval: self.approval,
            rate,
        });
        drop(state);
        self.thread.unpark();
        Ok((read, queued))
    }
}

impl Incoming {
    pub(super) fn closed(&self) -> bool {
        self.stamps.is_abandoned() && self.stamps.is_empty()
    }
    pub(super) fn next(&mut self) -> Option<Batch> {
        let at = self.stamps.pop().ok()?;
        // The render worker publishes the packet list before its audio block.
        let events = self.blocks.pop().expect("missing MIDI packet list");
        Some(Batch {
            at,
            events,
            rate: self.rate,
            revision: self.revision,
            approval: self.approval,
        })
    }
}

pub(super) struct Batch {
    at: Instant,
    events: Packets,
    rate: u32,
    revision: usize,
    approval: usize,
}
impl Batch {
    pub(super) fn send(self, shared: Arc<Shared>) -> Result<(), String> {
        if self.events.is_empty() {
            return Ok(());
        }
        let lease = OutputLease {
            shared,
            thread: std::thread::current(),
            revision: self.revision,
            approval: self.approval,
        };
        let allowed = lease.sysex_allowed();
        let batch = self
            .events
            .into_iter()
            .filter(|(_, data)| allowed || data[0] != 0xf0)
            .map(|(offset, bytes)| {
                (
                    self.at + Duration::from_secs_f64(offset as f64 / self.rate as f64),
                    bytes,
                )
            })
            .collect();
        let result = lease.schedule(batch);
        // Stop or a port switch can race a deadline. Never tear down the new port.
        if lease
            .shared
            .schedule_revision
            .load(std::sync::atomic::Ordering::Acquire)
            != self.revision
        {
            return Ok(());
        }
        result
    }
}
