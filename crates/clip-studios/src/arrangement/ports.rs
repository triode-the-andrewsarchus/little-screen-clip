//! Explicit MIDI and loopback OSC connections for the arrangement. The worker
//! owns I/O. The shared state holds only requests, deadlines and status.
mod clock;
mod osc;
mod tap;
pub(super) use clock::Packets;
pub(super) use tap::MonitorTap;
mod worker;

#[cfg(test)]
mod tests;

use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
    },
    thread::{self, Thread},
    time::Instant,
};

const MAX_MESSAGE: usize = 4096;
const INPUT_CAPACITY: usize = 1024;
const OUTPUT_CAPACITY: usize = 16_384;
const OUTPUT_BYTES: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum InputPort {
    Midi(String),
    Osc(u16),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OutputPort {
    Midi(String),
    Osc(u16),
}

#[derive(Clone, Debug)]
pub(super) struct PortInfo {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default)]
pub(super) struct PortStatus {
    pub inputs: Vec<PortInfo>,
    pub outputs: Vec<PortInfo>,
    pub input: Option<InputPort>,
    pub output: Option<OutputPort>,
    pub error: Option<String>,
}

pub(super) struct InputEvent {
    pub at: Instant,
    pub bytes: Vec<u8>,
}

#[derive(Default)]
struct Requests {
    refresh: bool,
    input: Option<(usize, Option<InputPort>)>,
    output: Option<(usize, Option<OutputPort>)>,
}

#[derive(Default)]
struct State {
    requests: Requests,
    status: PortStatus,
    output_revision: usize,
    blocks: Option<clock::Incoming>,
    schedule: BinaryHeap<Reverse<OutputEvent>>,
    scheduled_bytes: usize,
    serial: usize,
}

#[derive(PartialOrd, Ord, PartialEq, Eq)]
struct OutputEvent {
    at: Instant,
    serial: usize,
    sysex_approval: Option<usize>,
    bytes: Box<[u8]>,
}

impl State {
    fn pop_due(&mut self, now: Instant) -> Result<OutputEvent, Option<Instant>> {
        let event = &self.schedule.peek().ok_or(None)?.0;
        if event.at > now {
            return Err(Some(event.at));
        }
        let event = self.schedule.pop().unwrap().0;
        self.scheduled_bytes -= event.bytes.len();
        Ok(event)
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    input_revision: AtomicUsize,
    monitor: Mutex<Option<tap::Writer>>,
    schedule_revision: AtomicUsize,
    // The low bit enables SysEx. A fresh revision prevents an event from
    // inheriting permission after approval is revoked and granted again.
    sysex_approval: AtomicUsize,
    dropped_input: AtomicUsize,
    closing: AtomicBool,
}

impl Shared {
    fn update_sysex_approval(&self, allowed: bool) {
        let current = self.sysex_approval.load(Ordering::Relaxed);
        let next = (current & !1).wrapping_add(2) | usize::from(allowed);
        self.sysex_approval.store(next, Ordering::Release);
    }

    fn clear_schedule(&self, state: &mut State) {
        state.blocks = None;
        state.schedule.clear();
        state.scheduled_bytes = 0;
        self.schedule_revision.fetch_add(1, Ordering::Release);
    }
}

pub(super) struct Ports {
    shared: Arc<Shared>,
    thread: Thread,
    input: Receiver<(usize, InputEvent)>,
}

impl Ports {
    pub fn new() -> Result<Self, String> {
        let shared = Arc::new(Shared::default());
        let (tx, input) = mpsc::sync_channel(INPUT_CAPACITY);
        let worker_shared = shared.clone();
        let thread = thread::Builder::new()
            .name("timeline-ports".into())
            .spawn(move || worker::run(worker_shared, tx))
            .map_err(|err| format!("Could not start MIDI/OSC worker: {err}"))?
            .thread()
            .clone();
        Ok(Self {
            shared,
            thread,
            input,
        })
    }

    pub fn refresh(&self) -> Result<(), String> {
        self.request(|state| state.requests.refresh = true)
    }

    pub fn set_input(&self, port: Option<InputPort>) -> Result<(), String> {
        if matches!(port, Some(InputPort::Osc(0))) {
            return Err("Choose an OSC input port from 1 to 65535".into());
        }
        self.request(|state| {
            let revision = self
                .shared
                .input_revision
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            state.status.input = None;
            state.requests.input = Some((revision, port));
        })
    }

    pub fn set_output(&self, port: Option<OutputPort>) -> Result<(), String> {
        if matches!(port, Some(OutputPort::Osc(0))) {
            return Err("Choose an OSC output port from 1 to 65535".into());
        }
        self.request(|state| {
            self.shared.update_sysex_approval(false);
            self.shared.clear_schedule(state);
            state.status.output = None;
            state.output_revision = state.output_revision.wrapping_add(1);
            state.requests.output = Some((state.output_revision, port));
        })
    }

    fn request(&self, change: impl FnOnce(&mut State)) -> Result<(), String> {
        {
            let mut state = self.shared.state.lock().map_err(|err| err.to_string())?;
            change(&mut state);
            state.status.error = None;
        }
        self.thread.unpark();
        Ok(())
    }

    pub fn status(&self) -> PortStatus {
        self.shared.state.lock().unwrap().status.clone()
    }

    pub fn drain_input(&self) -> Vec<InputEvent> {
        let revision = self.shared.input_revision.load(Ordering::Acquire);
        self.input
            .try_iter()
            .take(INPUT_CAPACITY)
            .filter_map(|(epoch, event)| (epoch == revision).then_some(event))
            .collect()
    }

    pub fn take_dropped_input(&self) -> usize {
        self.shared.dropped_input.swap(0, Ordering::Relaxed)
    }

    pub fn lease(&self) -> OutputLease {
        OutputLease {
            shared: self.shared.clone(),
            thread: self.thread.clone(),
            revision: self.shared.schedule_revision.load(Ordering::Acquire),
            approval: self.shared.sysex_approval.load(Ordering::Acquire),
        }
    }
    pub fn schedule(&self, batch: Vec<(Instant, Vec<u8>)>) -> Result<(), String> {
        self.lease().schedule(batch)
    }
    pub fn silence(&self) {
        self.lease().silence()
    }
    pub fn sysex_allowed(&self) -> bool {
        self.shared.sysex_approval.load(Ordering::Acquire) & 1 != 0
    }

    pub fn set_sysex_allowed(&self, allowed: bool) {
        let mut state = self.shared.state.lock().unwrap();
        let allowed = allowed && state.status.output.is_some();
        if allowed == self.sysex_allowed() {
            return;
        }
        self.shared.update_sysex_approval(allowed);
        if !allowed {
            let State {
                schedule,
                scheduled_bytes,
                ..
            } = &mut *state;
            schedule.retain(|event| {
                if event.0.sysex_approval.is_some() {
                    *scheduled_bytes -= event.0.bytes.len();
                    return false;
                }
                true
            });
        }
        self.thread.unpark();
    }
}

/// Each transport run gets a lease. Late render results can neither enqueue
/// messages on the next connection nor silence a more recent take.
#[derive(Clone)]
pub(super) struct OutputLease {
    shared: Arc<Shared>,
    thread: Thread,
    revision: usize,
    approval: usize,
}
impl OutputLease {
    pub fn sysex_allowed(&self) -> bool {
        self.approval & 1 != 0
            && self.shared.sysex_approval.load(Ordering::Acquire) == self.approval
    }

    /// Queue complete messages for monotonic deadlines in the given order for
    /// equal timestamps. Admission of a batch is atomic.
    pub fn schedule(&self, batch: Vec<(Instant, Vec<u8>)>) -> Result<(), String> {
        if batch.is_empty() {
            return Ok(());
        }
        if batch.len() > OUTPUT_CAPACITY {
            return Err("Too many MIDI/OSC events in one batch".into());
        }
        if batch.iter().any(|(_, bytes)| !valid_message(bytes)) {
            return Err("MIDI output requires complete messages of at most 4096 bytes".into());
        }
        let bytes: usize = batch.iter().map(|(_, bytes)| bytes.len()).sum();
        if bytes > OUTPUT_BYTES {
            return Err("MIDI/OSC batch exceeds the output queue size".into());
        }
        let has_sysex = batch.iter().any(|(_, bytes)| bytes[0] == 0xf0);
        let batch = batch
            .into_iter()
            .map(|(at, bytes)| (at, bytes.into_boxed_slice()))
            .collect::<Vec<_>>();
        {
            let mut state = self.shared.state.lock().map_err(|err| err.to_string())?;
            if self.shared.schedule_revision.load(Ordering::Acquire) != self.revision
                || self.shared.closing.load(Ordering::Acquire)
            {
                return Err("MIDI output has been stopped".into());
            }
            if state.status.output.is_none() {
                return Err("Connect a MIDI or OSC output first".into());
            }
            let approval = self.shared.sysex_approval.load(Ordering::Acquire);
            if has_sysex && !self.sysex_allowed() {
                return Err("Enable SysEx for the connected output first".into());
            }
            if state.schedule.len() + batch.len() > OUTPUT_CAPACITY
                || state.scheduled_bytes + bytes > OUTPUT_BYTES
            {
                return Err("MIDI/OSC output queue is full".into());
            }
            state.scheduled_bytes += bytes;
            for (at, bytes) in batch {
                let serial = state.serial;
                state.serial = serial.wrapping_add(1);
                state.schedule.push(Reverse(OutputEvent {
                    at,
                    serial,
                    sysex_approval: (bytes[0] == 0xf0).then_some(approval),
                    bytes,
                }));
            }
        }
        self.thread.unpark();
        Ok(())
    }

    /// Discard queued messages and ask the worker to silence the output. This
    /// signal does not compete with scheduled messages for queue capacity.
    pub fn silence(&self) {
        {
            let mut state = self.shared.state.lock().unwrap();
            if self.shared.schedule_revision.load(Ordering::Acquire) != self.revision {
                return;
            }
            self.shared.clear_schedule(&mut state);
        }
        self.thread.unpark();
    }
}

impl Drop for Ports {
    fn drop(&mut self) {
        self.shared.closing.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

struct InputSink {
    shared: Arc<Shared>,
    tx: SyncSender<(usize, InputEvent)>,
    revision: usize,
}

impl InputSink {
    fn receive(&self, at: Instant, bytes: &[u8]) {
        if self.shared.input_revision.load(Ordering::Acquire) != self.revision {
            return;
        }
        if bytes.len() > MAX_MESSAGE {
            self.dropped();
            return;
        }
        if !valid_message(bytes) {
            return;
        }
        // The monitor and recorder have independent lifetimes and queues.
        // A stalled UI must never delay a note played into an instrument.
        if bytes[0] < 0xf0
            && let Ok(mut slot) = self.shared.monitor.try_lock()
            && let Some(tap) = slot.as_mut()
        {
            tap.receive(self.revision, bytes);
        }
        let event = InputEvent {
            at,
            bytes: bytes.to_vec(),
        };
        if matches!(
            self.tx.try_send((self.revision, event)),
            Err(TrySendError::Full(_))
        ) {
            self.dropped();
        }
    }

    fn dropped(&self) {
        self.shared.dropped_input.fetch_add(1, Ordering::Relaxed);
    }
}

fn valid_message(bytes: &[u8]) -> bool {
    match bytes {
        [0x80..=0xbf | 0xe0..=0xef, a, b] => a | b < 128,
        [0xc0..=0xdf, a] => *a < 128,
        [0xf0, data @ .., 0xf7] => bytes.len() <= MAX_MESSAGE && data.iter().all(|&b| b < 128),
        _ => false,
    }
}
