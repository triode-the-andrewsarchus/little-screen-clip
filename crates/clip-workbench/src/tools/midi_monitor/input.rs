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
pub struct Inventory {
    pub names: BTreeMap<String, String>,
    pub active: BTreeSet<String>,
    pub errors: Vec<String>,
}
pub struct Worker {
    requests: Sender<Selection>,
    pub ports: Receiver<Inventory>,
    pub events: Receiver<Packet>,
    pub dropped: Arc<AtomicU64>,
}
impl Worker {
    pub fn start(selection: Selection) -> Result<Self, String> {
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
                loop {
                    let snapshot = refresh(&selected, &mut connections, &tx, &output, start);
                    if inventory.send(snapshot).is_err() {
                        break;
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
fn refresh(
    selected: &Selection,
    connections: &mut Links,
    tx: &SyncSender<Packet>,
    dropped: &Arc<AtomicU64>,
    start: Instant,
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
        match subscribe(p, tx.clone(), dropped.clone(), start) {
            Ok(c) => {
                connections.insert(id, (name, c));
            }
            Err(e) => snapshot.errors.push(format!("{name} · {e}")),
        }
    }
    snapshot.active = connections.keys().cloned().collect();
    snapshot
}
fn subscribe(
    port: midir::MidiInputPort,
    tx: SyncSender<Packet>,
    dropped: Arc<AtomicU64>,
    start: Instant,
) -> Result<MidiInputConnection<()>, String> {
    let mut input = MidiInput::new("Little Clip MIDI").map_err(|e| e.to_string())?;
    input.ignore(Ignore::None);
    let device: Arc<str> = Arc::from(port.id());
    input
        .connect(
            &port,
            "Monitor",
            move |timestamp, bytes, _| {
                let packet = Packet {
                    device: device.clone(),
                    timestamp,
                    elapsed: start.elapsed().as_secs_f64(),
                    size: bytes.len(),
                    bytes: bytes[..MAX_BYTES.min(bytes.len())].into(),
                };
                if tx.try_send(packet).is_err() {
                    dropped.fetch_add(1, Relaxed);
                }
            },
            (),
        )
        .map_err(|e| e.to_string())
}
