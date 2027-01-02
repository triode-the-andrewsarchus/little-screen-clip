//! A bounded, single-writer MIDI tap for one armed instrument. Each arm
//! starts empty. Changing ports invalidates already queued channel data.
use super::{Arc, AtomicBool, INPUT_CAPACITY, Ordering, Ports, Shared};
use rtrb::{Consumer, Producer, RingBuffer};

pub(super) struct Writer {
    revision: usize,
    overflow: Arc<AtomicBool>,
    tx: Producer<[u8; 3]>,
}

impl Writer {
    pub fn receive(&mut self, revision: usize, bytes: &[u8]) {
        if revision != self.revision || self.tx.is_abandoned() {
            return;
        }
        let packet = [bytes[0], bytes[1], bytes.get(2).copied().unwrap_or(0)];
        if self.tx.push(packet).is_err() {
            self.overflow.store(true, Ordering::Release);
        }
    }
}

pub(in crate::arrangement) struct MonitorTap {
    shared: Arc<Shared>,
    revision: usize,
    overflow: Arc<AtomicBool>,
    rx: Consumer<[u8; 3]>,
}

impl Ports {
    pub fn input_revision(&self) -> Option<usize> {
        let state = self.shared.state.lock().ok()?;
        state.status.input.as_ref()?;
        Some(self.shared.input_revision.load(Ordering::Acquire))
    }

    pub fn monitor_tap(&self) -> Result<MonitorTap, String> {
        let revision = self
            .input_revision()
            .ok_or("Connect a MIDI or OSC input first")?;
        let (tx, rx) = RingBuffer::new(INPUT_CAPACITY);
        let overflow = Arc::new(AtomicBool::new(false));
        *self
            .shared
            .monitor
            .lock()
            .map_err(|_| "Input monitor unavailable")? = Some(Writer {
            revision,
            overflow: overflow.clone(),
            tx,
        });
        Ok(MonitorTap {
            shared: self.shared.clone(),
            revision,
            overflow,
            rx,
        })
    }
}

impl MonitorTap {
    /// End the stream on overflow instead of risking a stuck voice after
    /// a lost release. The original capture queue remains untouched.
    pub fn drain(
        &mut self,
        mut feed: impl FnMut(&[u8]) -> Result<(), String>,
    ) -> Result<bool, String> {
        if self.rx.is_abandoned()
            || self.shared.closing.load(Ordering::Acquire)
            || self.shared.input_revision.load(Ordering::Acquire) != self.revision
        {
            return Ok(false);
        }
        if self.overflow.load(Ordering::Acquire) {
            return Err(
                "Live input overflow. Monitoring stopped. Re-enable Monitor to resume.".into(),
            );
        }
        for _ in 0..self.rx.slots() {
            let Ok(msg) = self.rx.pop() else { break };
            let size = if matches!(msg[0], 0xc0..=0xdf) { 2 } else { 3 };
            feed(&msg[..size])?;
        }
        Ok(true)
    }
}
