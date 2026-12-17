//! Hotplug and ALSA connection lifetime stay off the UI thread.
//! Each device has a separate callback. Never wait for UI queue capacity.
use midir::{Ignore, MidiInput, MidiInputConnection};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};

pub const MAX_BYTES: usize = 4096;

/// ALSA names from midir include the address at the end and often repeat the
/// device name. Keep the address visible even when two long names truncate
/// identically. Only shorten for display, never for identity or log export.
pub(super) fn caption<'a>(id: &str, name: &'a str) -> std::borrow::Cow<'a, str> {
    let Some((label, suffix)) = name.rsplit_once(' ') else {
        return name.into();
    };
    if suffix != id || !id.contains(':') {
        return name.into();
    }
    let label = match label.split_once(':') {
        Some((client, port)) if port.starts_with(client) => port,
        _ => label,
    };
    format!("{id}   {label}").into()
}

#[test]
fn port_addresses_distinguish_identical_prefixes_in_narrow_columns() {
    assert_eq!(
        caption("21:0", "Keys:Keys MIDI 1 21:0"),
        "21:0   Keys MIDI 1"
    );
    assert_eq!(
        caption("21:1", "Keys:Keys MIDI 2 21:1"),
        "21:1   Keys MIDI 2"
    );
    assert_eq!(caption("7:4", "Pad:Knobs 7:4"), "7:4   Pad:Knobs");
    assert_eq!(caption("7:4", "Keys:Keys 7:5"), "Keys:Keys 7:5");
    assert_eq!(caption("example 0", "Expressive keys"), "Expressive keys");
}

pub struct Packet {
    pub device: Arc<str>,
    pub timestamp: u64,
    pub elapsed: f64,
    pub size: usize,
    pub bytes: Box<[u8]>,
}
#[derive(Clone, Default)]
pub struct Selection {
    pub all: bool,
    pub ids: BTreeSet<String>,
}
#[derive(Clone, PartialEq)]
pub struct Inventory {
    pub names: BTreeMap<String, String>,
    pub active: BTreeSet<String>,
    pub errors: Vec<String>,
}
#[derive(Clone, Copy)]
pub enum Filter {
    Monitor,
    Fretboard,
    Drums,
}

impl Filter {
    fn accepts(self, bytes: &[u8]) -> bool {
        match self {
            Self::Monitor => true,
            Self::Fretboard => matches!(
                bytes,
                [0x80..=0x9f, _, _] | [0xb0..=0xbf, 64 | 120 | 121 | 123, _] | [0xff]
            ),
            Self::Drums => matches!(
                bytes,
                [0x90..=0xaf, _, _] | [0xb0..=0xbf, 4 | 120 | 121 | 123, _] | [0xff]
            ),
        }
    }
}

#[test]
fn drum_controls_reach_the_kit_without_flooding_the_fretboard() {
    for status in [0x90, 0x99, 0x9f] {
        for v in [0, 64, 127] {
            let note = [status, 49, v];
            assert!(Filter::Drums.accepts(&note) && Filter::Fretboard.accepts(&note));
            for event in [[status + 16, 49, v], [status + 32, 4, v]] {
                assert!(Filter::Drums.accepts(&event));
                assert!(!Filter::Fretboard.accepts(&event));
            }
        }
    }
    assert!(Filter::Fretboard.accepts(&[0xb9, 64, 127]));
    assert!(!Filter::Drums.accepts(&[0xb9, 64, 127]));
    assert!(!Filter::Drums.accepts(&[0xf8]));
    assert!(Filter::Monitor.accepts(&[0xf8]));
}

/// Choose the representation before entering the MIDI callback. The
/// monitor retains arbitrary payloads, while a real-time instrument can
/// send small, owned values without allocating or retiring byte buffers.
pub(crate) trait InputEvent: Send + Sized + 'static {
    fn receive(id: u64, device: &Arc<str>, elapsed: f64, timestamp: u64, bytes: &[u8]) -> Self;
    fn disconnected(_id: u64, _elapsed: f64) -> Option<Self> {
        None
    }
}

impl InputEvent for Packet {
    fn receive(_: u64, device: &Arc<str>, elapsed: f64, timestamp: u64, bytes: &[u8]) -> Self {
        Self {
            device: device.clone(),
            timestamp,
            elapsed,
            size: bytes.len(),
            bytes: bytes[..MAX_BYTES.min(bytes.len())].into(),
        }
    }
}

pub struct Worker<E = Packet> {
    requests: Sender<Selection>,
    pub ports: Receiver<Inventory>,
    pub events: Receiver<E>,
    pub dropped: Arc<AtomicU64>,
}
impl<E: InputEvent> Worker<E> {
    /// Exercise the real bounded receive path without opening any MIDI devices.
    #[cfg(test)]
    pub(crate) fn injected() -> (Self, SyncSender<E>) {
        let (tx, events) = mpsc::sync_channel(4096);
        (
            Self {
                requests: mpsc::channel().0,
                ports: mpsc::channel().1,
                events,
                dropped: Arc::default(),
            },
            tx,
        )
    }

    pub fn start(selection: Selection, ctx: &egui::Context) -> Result<Self, String> {
        Self::listen(selection, ctx.clone(), Filter::Monitor)
    }
    pub fn instrument(ctx: &egui::Context, filter: Filter) -> Result<Self, String> {
        Self::listen(
            Selection {
                all: true,
                ..Default::default()
            },
            ctx.clone(),
            filter,
        )
    }
    fn listen(selection: Selection, ctx: egui::Context, filter: Filter) -> Result<Self, String> {
        let (requests, rx) = mpsc::channel();
        let (inventory, ports) = mpsc::channel();
        let (tx, events) = mpsc::sync_channel(4096);
        let dropped = Arc::new(AtomicU64::default());
        let output = dropped.clone();
        thread::Builder::new()
            .name("midi-monitor".into())
            .spawn(move || {
                let start = Instant::now();
                let mut selected = selection;
                let mut connections = BTreeMap::new();
                let mut previous = None;
                loop {
                    let snapshot = refresh(
                        &selected,
                        &mut connections,
                        &tx,
                        &output,
                        start,
                        &ctx,
                        filter,
                    );
                    if previous.as_ref() != Some(&snapshot) {
                        if inventory.send(snapshot.clone()).is_err() {
                            break;
                        }
                        previous = Some(snapshot);
                        ctx.request_repaint();
                    }
                    match rx.recv_timeout(Duration::from_secs(2)) {
                        Ok(s) => selected = rx.try_iter().last().unwrap_or(s),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            requests,
            ports,
            events,
            dropped,
        })
    }
    pub fn select(&self, selection: Selection) {
        let _ = self.requests.send(selection);
    }
}

type Links = BTreeMap<String, (String, MidiInputConnection<()>)>;
fn refresh<E: InputEvent>(
    selected: &Selection,
    connections: &mut Links,
    tx: &SyncSender<E>,
    dropped: &Arc<AtomicU64>,
    start: Instant,
    ctx: &egui::Context,
    filter: Filter,
) -> Inventory {
    let mut snapshot = Inventory {
        names: Default::default(),
        active: Default::default(),
        errors: Vec::new(),
    };
    let input = match MidiInput::new("Clip MIDI inventory") {
        Ok(input) => input,
        Err(e) => {
            snapshot.errors.push(e.to_string());
            return snapshot;
        }
    };
    let ports = input.ports();
    for p in &ports {
        let id = p.id();
        let name = input.port_name(p).unwrap_or_else(|_| id.clone());
        snapshot.names.insert(id, name);
    }
    connections.retain(|id, (name, _)| {
        snapshot.names.get(id) == Some(name) && (selected.all || selected.ids.contains(id))
    });
    for p in ports {
        let id = p.id();
        if connections.contains_key(&id) || (!selected.all && !selected.ids.contains(&id)) {
            continue;
        }
        let name = snapshot.names[&id].clone();
        match subscribe(p, tx.clone(), dropped.clone(), start, ctx.clone(), filter) {
            Ok(c) => {
                connections.insert(id, (name, c));
            }
            Err(e) => snapshot.errors.push(format!("{name} · {e}")),
        }
    }
    snapshot.active = connections.keys().cloned().collect();
    snapshot
}
struct Connection<E: InputEvent> {
    id: u64,
    tx: SyncSender<E>,
    dropped: Arc<AtomicU64>,
    start: Instant,
}

impl<E: InputEvent> Connection<E> {
    fn send(&self, event: E) {
        if self.tx.try_send(event).is_err() {
            self.dropped.fetch_add(1, Relaxed);
        }
    }
}

// A new device can reuse the old port name. Order the release with
// that connection's last note and tag it with its own lifetime.
impl<E: InputEvent> Drop for Connection<E> {
    fn drop(&mut self) {
        if let Some(end) = E::disconnected(self.id, self.start.elapsed().as_secs_f64()) {
            self.send(end);
        }
    }
}

fn subscribe<E: InputEvent>(
    port: midir::MidiInputPort,
    tx: SyncSender<E>,
    dropped: Arc<AtomicU64>,
    start: Instant,
    ctx: egui::Context,
    filter: Filter,
) -> Result<MidiInputConnection<()>, String> {
    let mut input = MidiInput::new("Little Clip MIDI").map_err(|e| e.to_string())?;
    input.ignore(Ignore::None);
    let device: Arc<str> = Arc::from(port.id());
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let output = Connection {
        id: NEXT.fetch_add(1, Relaxed),
        tx,
        dropped,
        start,
    };
    input
        .connect(
            &port,
            "Monitor",
            move |timestamp, bytes, _| {
                if !filter.accepts(bytes) {
                    return;
                }
                output.send(E::receive(
                    output.id,
                    &device,
                    start.elapsed().as_secs_f64(),
                    timestamp,
                    bytes,
                ));
                // The armed drum renderer polls this queue directly. Its
                // meter refresh also covers pad feedback. Taking the UI
                // lock here would hold up the next strike in a fast roll.
                if !matches!(filter, Filter::Drums) {
                    ctx.request_repaint();
                }
            },
            (),
        )
        .map_err(|e| e.to_string())
}
