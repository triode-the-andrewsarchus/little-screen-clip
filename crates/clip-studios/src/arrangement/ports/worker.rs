use super::{InputEvent, InputPort, InputSink, OutputEvent, OutputPort, PortInfo, Shared, osc};
use midir::{MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use std::{
    io::ErrorKind,
    mem,
    net::UdpSocket,
    sync::{Arc, atomic::Ordering, mpsc::SyncSender},
    thread,
    time::{Duration, Instant},
};

const CLIENT: &str = "Little Screen Clip";
const RECEIVE_INTERVAL: Duration = Duration::from_millis(2);
const BURST: usize = 64;

pub(super) fn run(shared: Arc<Shared>, tx: SyncSender<(usize, InputEvent)>) {
    let mut worker = Worker {
        shared,
        tx,
        input: None,
        output: None,
        schedule_revision: 0,
        output_revision: 0,
    };
    while !worker.closing() {
        let (requests, revision) = {
            let mut state = worker.shared.state.lock().unwrap();
            let revision = worker.shared.schedule_revision.load(Ordering::Acquire);
            (mem::take(&mut state.requests), revision)
        };
        if worker.schedule_revision != revision {
            worker.silence();
            worker.schedule_revision = revision;
        }
        if let Some((revision, port)) = requests.output {
            worker.set_output(revision, port);
        }
        if let Some((revision, port)) = requests.input {
            worker.set_input(revision, port);
        }
        if requests.refresh && !worker.closing() {
            worker.refresh();
        }
        let next_audio = worker.sync_blocks();
        let next_output = worker.send_due();
        let next_input = worker.receive();
        match [next_audio, next_output, next_input]
            .into_iter()
            .flatten()
            .min()
        {
            Some(next) => thread::park_timeout(next.saturating_duration_since(Instant::now())),
            None => thread::park(),
        }
    }
    worker.silence();
}

struct Worker {
    shared: Arc<Shared>,
    tx: SyncSender<(usize, InputEvent)>,
    input: Option<Input>,
    output: Option<Output>,
    schedule_revision: usize,
    output_revision: usize,
}

impl Worker {
    fn closing(&self) -> bool {
        self.shared.closing.load(Ordering::Acquire)
    }

    fn refresh(&self) {
        let inputs = list_inputs();
        let outputs = list_outputs();
        let error = inputs.as_ref().err().or_else(|| outputs.as_ref().err());
        let mut state = self.shared.state.lock().unwrap();
        if let Some(error) = error {
            state.status.error = Some(error.clone());
        }
        state.status.inputs = inputs.unwrap_or_default();
        state.status.outputs = outputs.unwrap_or_default();
    }

    fn set_input(&mut self, revision: usize, port: Option<InputPort>) {
        self.input = None;
        if self.closing() || self.shared.input_revision.load(Ordering::Acquire) != revision {
            return;
        }
        let connection = port.as_ref().map(|port| {
            Input::open(
                port,
                InputSink {
                    shared: self.shared.clone(),
                    tx: self.tx.clone(),
                    revision,
                },
            )
        });
        let mut state = self.shared.state.lock().unwrap();
        if self.shared.input_revision.load(Ordering::Acquire) == revision {
            match connection {
                Some(Ok(input)) => {
                    self.input = Some(input);
                    state.status.input = port;
                }
                Some(Err(error)) => state.status.error = Some(error),
                None => {}
            }
        }
    }

    fn set_output(&mut self, revision: usize, port: Option<OutputPort>) {
        self.output = None;
        if self.closing() || self.shared.state.lock().unwrap().output_revision != revision {
            return;
        }
        let connection = port.as_ref().map(Output::open);
        let mut state = self.shared.state.lock().unwrap();
        if state.output_revision == revision {
            match connection {
                Some(Ok(output)) => {
                    self.output = Some(output);
                    self.output_revision = revision;
                    state.status.output = port;
                }
                Some(Err(error)) => state.status.error = Some(error),
                None => {}
            }
        }
    }

    fn silence(&mut self) {
        if let Some(output) = &mut self.output {
            output.silence();
        }
    }

    fn pop_due(&self) -> Result<OutputEvent, Option<Instant>> {
        let mut state = self.shared.state.lock().unwrap();
        if self.shared.schedule_revision.load(Ordering::Acquire) != self.schedule_revision {
            return Err(Some(Instant::now()));
        }
        state.pop_due(Instant::now())
    }

    fn sync_blocks(&mut self) -> Option<Instant> {
        loop {
            let batch = {
                let mut state = self.shared.state.lock().unwrap();
                let incoming = state.blocks.as_mut()?;
                if let Some(batch) = incoming.next() {
                    batch
                } else if incoming.closed() {
                    state.blocks = None;
                    return None;
                } else {
                    return Some(Instant::now() + Duration::from_micros(500));
                }
            };
            if let Err(error) = batch.send(self.shared.clone()) {
                self.output_failed(error);
                return None;
            }
        }
    }

    fn send_due(&mut self) -> Option<Instant> {
        for _ in 0..BURST {
            if self.closing() {
                return None;
            }
            let event = match self.pop_due() {
                Ok(event) => event,
                Err(next) => return next,
            };
            if self.shared.schedule_revision.load(Ordering::Acquire) != self.schedule_revision {
                return Some(Instant::now());
            }
            if event.sysex_approval.is_some_and(|approval| {
                approval != self.shared.sysex_approval.load(Ordering::Acquire)
            }) {
                continue;
            }
            if let Some(output) = &mut self.output
                && let Err(error) = output.send(&event.bytes)
            {
                self.output_failed(error);
                return None;
            }
        }
        Some(Instant::now())
    }

    fn output_failed(&mut self, error: String) {
        self.silence();
        self.output = None;
        let mut state = self.shared.state.lock().unwrap();
        if state.output_revision == self.output_revision {
            self.shared.update_sysex_approval(false);
            self.shared.clear_schedule(&mut state);
            state.status.output = None;
            state.status.error = Some(error);
        }
    }

    fn receive(&mut self) -> Option<Instant> {
        let Some(Input::Osc { socket, sink }) = &self.input else {
            return None;
        };
        let Err(error) = osc::receive(socket, sink, BURST) else {
            return Some(Instant::now() + RECEIVE_INTERVAL);
        };
        let revision = sink.revision;
        self.input = None;
        let mut state = self.shared.state.lock().unwrap();
        if self.shared.input_revision.load(Ordering::Acquire) == revision {
            state.status.input = None;
            state.status.error = Some(format!("OSC input: {error}"));
        }
        None
    }
}

enum Input {
    Midi {
        _connection: MidiInputConnection<InputSink>,
    },
    Osc {
        socket: UdpSocket,
        sink: InputSink,
    },
}

impl Input {
    fn open(port: &InputPort, sink: InputSink) -> Result<Self, String> {
        match port {
            InputPort::Midi(id) => {
                let input = MidiInput::new(CLIENT).map_err(|err| format!("MIDI input: {err}"))?;
                let port = input
                    .find_port_by_id(id)
                    .ok_or_else(|| "Selected MIDI input is unavailable".to_string())?;
                let mut clock_origin = None;
                let connection = input
                    .connect(
                        &port,
                        "timeline input",
                        move |micros, bytes, sink| {
                            let now = Instant::now();
                            let (first, origin) = *clock_origin.get_or_insert((micros, now));
                            let passed = Duration::from_micros(micros.saturating_sub(first));
                            let at = origin.checked_add(passed).unwrap_or(now).min(now);
                            sink.receive(at, bytes);
                        },
                        sink,
                    )
                    .map_err(|err| format!("MIDI input: {err}"))?;
                Ok(Self::Midi {
                    _connection: connection,
                })
            }
            InputPort::Osc(port) => {
                let socket = osc::bind(*port).map_err(|err| format!("OSC input: {err}"))?;
                Ok(Self::Osc { socket, sink })
            }
        }
    }
}

enum Output {
    Midi(MidiOutputConnection),
    Osc(UdpSocket),
}

impl Output {
    fn open(port: &OutputPort) -> Result<Self, String> {
        match port {
            OutputPort::Midi(id) => {
                let output =
                    MidiOutput::new(CLIENT).map_err(|err| format!("MIDI output: {err}"))?;
                let port = output
                    .find_port_by_id(id)
                    .ok_or_else(|| "Selected MIDI output is unavailable".to_string())?;
                output
                    .connect(&port, "timeline output")
                    .map(Self::Midi)
                    .map_err(|err| format!("MIDI output: {err}"))
            }
            OutputPort::Osc(port) => osc::connect(*port)
                .map(Self::Osc)
                .map_err(|err| format!("OSC output: {err}")),
        }
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        match self {
            Self::Midi(connection) => connection
                .send(bytes)
                .map_err(|err| format!("MIDI output: {err}")),
            Self::Osc(socket) => match osc::send(socket, bytes) {
                Ok(()) => Ok(()),
                // An OSC receiver can come and go independently of a sender.
                Err(err) if err.kind() == ErrorKind::ConnectionRefused => Ok(()),
                Err(err) => Err(format!("OSC output: {err}")),
            },
        }
    }

    fn silence(&mut self) {
        for channel in 0..16 {
            for control in [120, 64, 66, 123] {
                let _ = self.send(&[0xb0 | channel, control, 0]);
            }
        }
    }
}

fn list_inputs() -> Result<Vec<PortInfo>, String> {
    let input = MidiInput::new(CLIENT).map_err(|err| format!("MIDI discovery: {err}"))?;
    Ok(input
        .ports()
        .into_iter()
        .filter_map(|port| {
            let name = input.port_name(&port).ok()?;
            Some(PortInfo {
                id: port.id(),
                name,
            })
        })
        .collect())
}

fn list_outputs() -> Result<Vec<PortInfo>, String> {
    let output = MidiOutput::new(CLIENT).map_err(|err| format!("MIDI discovery: {err}"))?;
    Ok(output
        .ports()
        .into_iter()
        .filter_map(|port| {
            let name = output.port_name(&port).ok()?;
            Some(PortInfo {
                id: port.id(),
                name,
            })
        })
        .collect())
}
