//! Receive-only multi-device MIDI diagnostics. Capturing is always opt-in.
mod decoder;
mod example;
mod input;
mod scope;
use decoder::{CLOCK, NOTES, Port, SYSEX, TYPES};
use egui::{Color32, RichText, ScrollArea, TextEdit, Ui, vec2};
use input::{Packet, Selection, Worker};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

const LIMIT: usize = 4096;
const VIEWS: [&str; 6] = [
    "Graphs",
    "Voices & MPE",
    "Controllers",
    "Timing",
    "Messages",
    "Inputs",
];
struct Entry {
    time: f64,
    source: Arc<str>,
    name: Arc<str>,
    decoded: decoder::Decoded,
    bytes: Box<[u8]>,
    size: usize,
}
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut text = String::with_capacity(bytes.len() * 3);
    for b in bytes {
        let _ = write!(text, "{b:02X} ");
    }
    text.pop();
    text
}
impl Entry {
    fn channel(&self) -> String {
        self.decoded
            .channel
            .map_or_else(|| "—".into(), |ch| (ch + 1).to_string())
    }
    fn raw(&self, limit: usize) -> String {
        let mut s = hex(&self.bytes[..limit.min(self.bytes.len())]);
        if self.size > limit {
            s.push_str(" …");
        }
        s
    }
    fn line(&self) -> String {
        format!(
            "{:.6}\t{}\t{}\t{}\t{}\t{}",
            self.time,
            self.name,
            self.channel(),
            TYPES[self.decoded.kind],
            self.decoded.text,
            self.raw(input::MAX_BYTES)
        )
    }
    fn includes(&self, q: &str) -> bool {
        q.is_empty()
            || self.name.to_lowercase().contains(q)
            || self.decoded.text.to_lowercase().contains(q)
            || TYPES[self.decoded.kind].to_lowercase().contains(q)
            || (q.starts_with("0x")
                && self
                    .raw(input::MAX_BYTES)
                    .to_ascii_lowercase()
                    .contains(&q[2..]))
    }
}

#[derive(Default)]
pub(super) struct State {
    worker: Option<Worker>,
    selection: Selection,
    known: BTreeMap<String, Arc<str>>,
    connected: BTreeSet<String>,
    ports: BTreeMap<String, Box<Port>>,
    error: String,
    events: VecDeque<Entry>,
    query: String,
    input_query: String,
    view: usize,
    filter: String,
    channel: Option<usize>,
    hide: [bool; 8],
    paused: bool,
    show_clock: bool,
    total: u64,
    dropped: u64,
    manual_mpe: bool,
    solo_key: Option<u8>,
    scope: scope::Scope,
    preview: Option<scope::Scope>,
    example: bool,
}

impl State {
    pub(super) fn suspend(&mut self) {
        self.worker = None;
        self.connected.clear();
        self.scope.stop();
    }
    fn reset(&mut self) {
        self.ports.clear();
        self.events.clear();
        self.scope = Default::default();
        self.filter.clear();
        self.channel = None;
        self.solo_key = None;
        self.example = false;
        self.paused = false;
        self.total = 0;
        self.dropped = 0;
        self.error.clear();
    }
    fn start(&mut self, all: bool) {
        if all {
            self.selection = Selection {
                all: true,
                ..Default::default()
            };
        }
        match Worker::start(self.selection.clone()) {
            Ok(worker) => {
                self.reset();
                self.known.clear();
                self.worker = Some(worker);
            }
            Err(e) => self.error = e,
        }
    }
    fn poll(&mut self) {
        let Some(w) = &self.worker else {
            return;
        };
        if let Some(info) = w.ports.try_iter().last() {
            let names: BTreeMap<String, Arc<str>> = info
                .names
                .into_iter()
                .map(|(id, name)| (id, Arc::from(name)))
                .collect();
            self.ports.retain(|id, _| {
                let keep = info.active.contains(id) && self.known.get(id) == names.get(id);
                if !keep {
                    self.scope.remove(id);
                }
                keep
            });
            self.known = names;
            self.connected = info.active;
            self.error = info.errors.join(" · ");
        }
        self.dropped = w.dropped.load(Relaxed);
        let packets = w.events.try_iter().take(2048).collect::<Vec<_>>();
        for packet in packets {
            self.ingest(packet);
        }
    }
    fn ingest(&mut self, packet: Packet) {
        let Packet {
            device,
            timestamp,
            elapsed,
            bytes,
            size,
        } = packet;
        let port = if let Some(port) = self.ports.get_mut(device.as_ref()) {
            port
        } else {
            self.ports.entry(device.to_string()).or_default()
        };
        let mut decoded = port.parse(&bytes, timestamp);
        self.scope
            .track(&device, elapsed, timestamp, &bytes, decoded.channel, port);
        self.total += 1;
        if self.paused || (!self.show_clock && decoded.kind == CLOCK) {
            return;
        }
        if size > bytes.len() {
            decoded.text = format!("SysEx · {size} bytes · first {} retained", bytes.len());
        }
        let name = self
            .known
            .get(device.as_ref())
            .cloned()
            .unwrap_or_else(|| device.clone());
        if self.events.len() >= LIMIT {
            self.events.pop_front();
        }
        self.events.push_back(Entry {
            time: elapsed,
            source: device,
            name,
            decoded,
            bytes,
            size,
        });
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        self.poll();
        if self.worker.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        ui.horizontal_wrapped(|ui| {
            for (i, name) in VIEWS.iter().enumerate() {
                ui.selectable_value(&mut self.view, i, *name);
            }
            if self.worker.is_some() || self.example || self.total > 0 || !self.known.is_empty() {
                ui.separator();
                self.session_bar(ui);
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if self.dropped > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!(
                    "{} events lost. Reset tracking if a note appears stuck.",
                    self.dropped
                ),
            );
        }
        ui.separator();
        if self.total == 0 && self.worker.is_none() && self.known.is_empty() {
            self.welcome(ui);
            return;
        }
        if self.view == 5 {
            self.inputs(ui);
            return;
        }
        self.filters(ui);
        match self.view {
            1 => self.voices(ui),
            2 => self.controllers(ui),
            3 => {
                self.transport(ui);
                self.dashboard(ui);
            }
            4 => self.messages(ui),
            _ => self.dashboard(ui),
        }
    }
    fn session_bar(&mut self, ui: &mut Ui) {
        if self.worker.is_some() {
            if ui.button("Disconnect").clicked() {
                self.suspend();
            }
            ui.label(format!(
                "{} inputs   {} events",
                self.connected.len(),
                self.total
            ));
        } else if self.example {
            ui.colored_label(ui.visuals().warn_fg_color, "Offline example");
            if ui.button("Exit example").clicked() {
                self.reset();
                self.known.clear();
            }
        } else if self.total > 0 || !self.known.is_empty() {
            ui.weak("Stopped");
            if ui
                .button("Reconnect")
                .on_hover_text("Start a new capture, replacing this history")
                .clicked()
            {
                self.start(false);
            }
        }
    }
    fn choose(&mut self) {
        self.selection = Default::default();
        self.start(false);
        self.view = 5;
    }
    fn welcome(&mut self, ui: &mut Ui) {
        let (title, detail) = match self.view {
            1 => (
                "Voices & MPE",
                "Follow every active key, bend, pressure and slide across channels.",
            ),
            2 => (
                "Controllers",
                "Inspect CC values, high-resolution pairs and parameter changes.",
            ),
            3 => (
                "Timing",
                "Compare clock intervals, jitter, tempo and transport across inputs.",
            ),
            4 => (
                "Messages",
                "Search, filter and copy timestamped MIDI events and raw hex.",
            ),
            5 => (
                "Inputs",
                "Pick specific devices or follow all inputs as they connect.",
            ),
            _ => (
                "MIDI graphs",
                "Trace notes, velocity, pitch, pressure and controllers for each input.",
            ),
        };
        ui.add_space((ui.available_height() * 0.09).clamp(5., 65.));
        ui.columns(2, |cols| {
            let left = &mut cols[0];
            left.add_space(44.);
            left.indent("midi-welcome", |ui| {
                ui.label(RichText::new(title).strong().size(27.));
                ui.add_space(10.);
                ui.label(detail);
                ui.add_space(18.);
                ui.horizontal_wrapped(|ui| {
                    if super::view::primary(ui, "Listen to all inputs", true) {
                        self.start(true);
                    }
                    if ui.button("Choose inputs").clicked() {
                        self.choose();
                    }
                });
                ui.add_space(12.);
                ui.horizontal(|ui| {
                    if ui.button("Explore offline example").clicked() {
                        self.example();
                    }
                });
            });
            let right = &mut cols[1];
            right.label("Example performance");
            let preview = self.preview.get_or_insert_with(|| {
                let mut data = State::default();
                data.example();
                std::mem::take(&mut data.scope)
            });
            if preview.preview(right) {
                self.example();
            }
        });
    }
    fn inputs(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.input_query).hint_text("Filter ports"));
            let all = ui
                .add_enabled(!self.example, egui::Button::new("All including new ports"))
                .clicked();
            if all
                || ui
                    .add_enabled(!self.example, egui::Button::new("None"))
                    .clicked()
            {
                self.selection = Selection {
                    all,
                    ..Default::default()
                };
                if let Some(w) = &self.worker {
                    w.select(self.selection.clone());
                }
            }
        });
        if self.known.is_empty() {
            ui.label("Waiting for MIDI inputs. Ports refresh every two seconds.");
        } else {
            ui.label("Choose a channel to inspect its graphs. Held notes are highlighted.");
        }
        let query = self.input_query.to_lowercase();
        ScrollArea::vertical()
            .id_salt("midi-inputs")
            .show(ui, |ui| {
                for (id, name) in &self.known {
                    if !query.is_empty() && !name.to_lowercase().contains(&query) {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        let mut checked =
                            self.example || self.selection.all || self.selection.ids.contains(id);
                        if ui
                            .add_enabled(!self.example, egui::Checkbox::without_text(&mut checked))
                            .changed()
                        {
                            self.selection.set(id, checked, self.known.keys());
                            if let Some(w) = &self.worker {
                                w.select(self.selection.clone());
                            }
                        }
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width() * 0.35, 26.),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(
                                    egui::Label::new(RichText::new(name.as_ref()).strong())
                                        .truncate(),
                                )
                                .on_hover_text(format!("{name}   ·   {id}"));
                            },
                        );
                        if let Some(p) = self.ports.get(id)
                            && let Some(ch) = channels(ui, p)
                        {
                            self.channel = Some(ch);
                            self.filter = id.clone();
                            self.view = 0;
                        }
                        ui.weak(id);
                        if self.connected.contains(id) {
                            ui.colored_label(
                                crate::tools::view::trace_color(
                                    ui,
                                    Color32::from_rgb(66, 190, 151),
                                ),
                                "Live",
                            );
                        }
                    });
                }
            });
    }
    fn filters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let name = self.known.get(&self.filter).map(|s| s.as_ref()).unwrap_or(
                if self.filter.is_empty() {
                    "All inputs"
                } else {
                    "Disconnected"
                },
            );
            egui::ComboBox::new("midi-device", "Input")
                .width(220.)
                .truncate()
                .selected_text(name)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter, String::new(), "All inputs");
                    for (id, name) in &self.known {
                        ui.selectable_value(&mut self.filter, id.clone(), name.as_ref());
                    }
                });
            if self.view != 3 {
                egui::ComboBox::new("midi-ch", "Channel")
                    .width(60.)
                    .selected_text(
                        self.channel
                            .map(|c| (c + 1).to_string())
                            .unwrap_or_else(|| "All".into()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.channel, None, "All");
                        for i in 0..16 {
                            ui.selectable_value(&mut self.channel, Some(i), format!("{}", i + 1));
                        }
                    });
            }
            if self.view == 4 {
                ui.add(
                    TextEdit::singleline(&mut self.query)
                        .hint_text("Search text or 0xB0 4A")
                        .desired_width(180.),
                );
                ui.toggle_value(&mut self.paused, "Freeze log")
                    .on_hover_text("Voices, controllers and clock continue tracking");
                if ui.button("Clear log").clicked() {
                    self.events.clear();
                }
            } else {
                if matches!(self.view, 0 | 3) {
                    self.scope.controls(ui);
                }
                if self.worker.is_some() && ui.button("Reset tracking").clicked() {
                    self.scope = Default::default();
                    self.ports.clear();
                    self.dropped = 0;
                    if let Some(w) = &self.worker {
                        w.dropped.store(0, Relaxed);
                    }
                }
            }
        });
    }
    fn visible_ports(&self) -> impl Iterator<Item = (&str, &Port)> {
        self.ports
            .iter()
            .filter(|(k, _)| self.filter.is_empty() || self.filter == k.as_str())
            .map(|(id, p)| {
                (
                    self.known.get(id).map_or(id.as_str(), |s| s.as_ref()),
                    p.as_ref(),
                )
            })
    }
    fn transport(&self, ui: &mut Ui) {
        let rows = self.visible_ports().filter(|(_, p)| {
            p.bpm.is_none() && (!p.timecode.is_empty() || p.playing || p.ticks > 0)
        });
        ScrollArea::vertical()
            .id_salt("midi-clocks")
            .max_height(80.)
            .show(ui, |ui| {
                for (name, p) in rows {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(name);
                        if let Some(bpm) = p.bpm {
                            ui.monospace(format!("{bpm:.2} BPM"));
                        }
                        ui.weak(if p.playing { "Playing" } else { "Stopped" });
                        ui.monospace(format!(
                            "{} beats + {} ticks   {}",
                            p.ticks / 24,
                            p.ticks % 24,
                            p.timecode
                        ));
                    });
                }
            });
    }
    fn visible_rows(&self) -> Vec<&Entry> {
        let query = self.query.trim().to_lowercase();
        self.events
            .iter()
            .filter(|e| {
                !self.hide[e.decoded.kind]
                    && (e.decoded.kind != CLOCK || self.show_clock)
                    && (self.filter.is_empty() || self.filter == e.source.as_ref())
                    && (self.channel.is_none() || self.channel == e.decoded.channel)
                    && e.includes(&query)
            })
            .collect()
    }
    fn messages(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, label) in TYPES.iter().enumerate() {
                if i == CLOCK {
                    ui.toggle_value(&mut self.show_clock, "Log clock & sensing");
                    continue;
                }
                if ui.selectable_label(!self.hide[i], *label).clicked() {
                    self.hide[i] = !self.hide[i];
                }
            }
        });
        let rows = self.visible_rows();
        ui.horizontal(|ui| {
            ui.weak(format!("{} / {LIMIT} rows", rows.len()));
            if ui
                .add_enabled(!rows.is_empty(), egui::Button::new("Copy table"))
                .clicked()
            {
                let text = rows.iter().map(|e| e.line()).collect::<Vec<_>>().join("\n");
                ui.ctx()
                    .copy_text(format!("Seconds\tInput\tChannel\tType\tEvent\tHex\n{text}"));
            }
        });
        if rows.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.weak(if self.worker.is_some() {
                    "Waiting for matching events"
                } else {
                    "Choose inputs or listen to all ports to begin"
                });
            });
            return;
        }
        let row_height = ui.spacing().interact_size.y;
        let widths = widths(ui.available_width());
        ui.horizontal(|ui| {
            for (w, title) in widths
                .into_iter()
                .zip(["Seconds", "Source", "Ch", "Type", "Event", "Raw hex"])
            {
                cell(ui, w, row_height, RichText::new(title).strong());
            }
        });
        ScrollArea::vertical()
            .id_salt("midi-log")
            .stick_to_bottom(!self.paused)
            .show_rows(ui, row_height, rows.len(), |ui, range| {
                for &e in &rows[range] {
                    let d = &e.decoded;
                    let color = match d.kind {
                        NOTES => Color32::from_rgb(76, 193, 148),
                        SYSEX => Color32::from_rgb(222, 137, 74),
                        _ => ui.visuals().text_color(),
                    };
                    ui.horizontal(|ui| {
                        let [a, b, c, f, g, h] = widths;
                        cell(
                            ui,
                            a,
                            row_height,
                            RichText::new(format!("{:.3}", e.time)).monospace(),
                        );
                        cell(ui, b, row_height, RichText::new(e.name.as_ref()))
                            .on_hover_text(e.name.as_ref());
                        cell(ui, c, row_height, RichText::new(e.channel()));
                        cell(ui, f, row_height, RichText::new(TYPES[d.kind]).color(color));
                        cell(ui, g, row_height, RichText::new(&d.text)).on_hover_text(&d.text);
                        let raw = cell(ui, h, row_height, RichText::new(e.raw(7)).monospace());
                        if raw.clicked() {
                            ui.ctx().copy_text(e.raw(input::MAX_BYTES));
                        }
                        raw.on_hover_ui(|ui| {
                            ui.monospace(e.raw(256));
                            ui.weak("Click to copy retained hex");
                        });
                    });
                }
            });
    }
}
fn widths(w: f32) -> [f32; 6] {
    let usable = (w - 65.).max(200.);
    [0.09, 0.19, 0.04, 0.12, 0.37, 0.19].map(|x| x * usable)
}
fn cell(ui: &mut Ui, w: f32, h: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(
        vec2(w, h),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            ui.add(
                egui::Label::new(text)
                    .truncate()
                    .sense(egui::Sense::click()),
            )
        },
    )
    .inner
}

impl State {
    fn voices(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.manual_mpe, "Assume MPE member range ±48");
            if let Some(k) = self.solo_key {
                if ui
                    .button(format!("Show all keys   ·   {} isolated", decoder::note(k)))
                    .clicked()
                {
                    self.solo_key = None;
                }
            } else {
                ui.label("Click a key to isolate it")
                    .on_hover_text("RPN 6 detects zones. RPN 0 sets bend range per channel.");
            }
        });
        self.keyboard(ui);
        ui.add_space(8.);
        let width = (ui.available_width() - 798.).clamp(158., 350.);
        ScrollArea::both().id_salt("midi-voices").show(ui, |ui| {
            let mut any = false;
            egui::Grid::new("midi-voices-table")
                .striped(true)
                .spacing(vec2(13., 5.))
                .show(ui, |ui| {
                    for col in [
                        "Input",
                        "Ch",
                        "Note",
                        "Key",
                        "Velocity",
                        "Bend · st",
                        "Pressure",
                        "CC 74",
                        "Gate",
                    ] {
                        ui.strong(col);
                    }
                    ui.end_row();
                    for (name, p) in self.visible_ports() {
                        any |= self.port_voices(ui, width, name, p);
                    }
                });
            if !any {
                ui.label("Play notes to see per-channel pitch, pressure and slide.");
            }
            for (name, p) in self.visible_ports().filter(|(_, p)| p.zones != [0, 0]) {
                ui.label(format!(
                    "{name}   MPE   lower {} · upper {} members",
                    p.zones[0], p.zones[1]
                ));
            }
        });
    }
    fn port_voices(&self, ui: &mut Ui, width: f32, name: &str, p: &Port) -> bool {
        let mut any = false;
        for (ch, c) in p
            .channels
            .iter()
            .enumerate()
            .filter(|(ch, _)| self.channel.is_none_or(|i| i == *ch))
        {
            let bend = p.bend(ch, self.manual_mpe);
            for (k, v) in
                c.keys.iter().copied().enumerate().filter(|(k, v)| {
                    *v != 0 && self.solo_key.is_none_or(|solo| solo as usize == *k)
                })
            {
                any = true;
                cell(ui, width, 30., RichText::new(name)).on_hover_text(name);
                ui.monospace(format!("{:2}", ch + 1));
                ui.strong(decoder::note(k as u8));
                ui.monospace(k.to_string());
                bar(ui, Some(v), Color32::from_rgb(88, 223, 189));
                ui.monospace(format!("{bend:+.2}"));
                bar(
                    ui,
                    c.poly[k].or(c.pressure),
                    Color32::from_rgb(185, 157, 255),
                );
                bar(ui, c.controllers[74], Color32::from_rgb(255, 134, 142));
                ui.label(if c.held[k] { "Down" } else { "Sustain" });
                ui.end_row();
            }
        }

        any
    }
    fn controllers(&mut self, ui: &mut Ui) {
        let mut focus = None;
        ScrollArea::vertical()
            .id_salt("midi-controls")
            .show(ui, |ui| {
                let mut any = false;
                for (id, p) in self
                    .ports
                    .iter()
                    .filter(|(id, _)| self.filter.is_empty() || self.filter == id.as_str())
                {
                    let name = self.known.get(id).map_or(id.as_str(), |n| n.as_ref());
                    for (ch, c) in p
                        .channels
                        .iter()
                        .enumerate()
                        .filter(|(ch, _)| self.channel.is_none_or(|filter| filter == *ch))
                    {
                        let active = c
                            .controllers
                            .iter()
                            .enumerate()
                            .filter_map(|(i, v)| v.map(|v| (i, v)))
                            .collect::<Vec<_>>();
                        if active.is_empty()
                            && c.program.is_none()
                            && c.bend == 0
                            && c.pressure.is_none()
                        {
                            continue;
                        }
                        any = true;
                        controller_header(ui, name, ch, c);
                        let columns = ((ui.available_width() / 295.).floor().clamp(1., 5.)
                            as usize)
                            .min(active.len().max(1));
                        for row in active.chunks(columns) {
                            ui.columns(columns, |cols| {
                                for (ui, &(n, _)) in cols.iter_mut().zip(row) {
                                    if self.scope.cc(ui, id, ch, n as u8).clicked() {
                                        focus = Some((id.clone(), ch, n as u8));
                                    }
                                    if n < 32
                                        && let Some(value) = c.combined(n)
                                    {
                                        ui.monospace(format!(
                                            "CC {n}+{}    {value:5} / 16383",
                                            n + 32
                                        ));
                                    }
                                }
                            });
                        }
                        ui.add_space(7.);
                    }
                }
                if !any {
                    ui.label("Move a controller to see its values and 14-bit pairs.");
                }
            });
        if let Some((id, ch, n)) = focus {
            self.scope.focus_cc(&id, ch, n);
            self.view = 0;
        }
    }
}
fn controller_header(ui: &mut Ui, name: &str, ch: usize, c: &decoder::Channel) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(name);
        ui.label(format!("Channel {}", ch + 1));
        if let Some(program) = c.program {
            ui.label(format!("Program {program}"));
        }
        if c.bend != 0 {
            ui.monospace(format!("Pitch {:+}", c.bend));
        }
        if let Some(v) = c.pressure {
            ui.label(format!("Pressure {v}"));
        }
        if let Some((nrpn, n, v)) = c.parameter() {
            ui.monospace(format!("{} {n}    {v}", if nrpn { "NRPN" } else { "RPN" }));
        }
    });
}
fn channels(ui: &mut Ui, p: &Port) -> Option<usize> {
    let mut selected = None;
    ui.spacing_mut().item_spacing.x = 3.;
    for (index, c) in p.channels.iter().enumerate() {
        let active = c.keys.iter().any(|v| *v > 0);
        let touched = c.pressure.is_some()
            || c.bend != 0
            || c.controllers.iter().any(Option::is_some)
            || c.program.is_some();
        let text = RichText::new(format!("{}", index + 1))
            .monospace()
            .size(12.);
        let label = if touched || active {
            text.strong()
        } else {
            text.weak()
        };
        if ui
            .selectable_label(active, label)
            .on_hover_text(format!("Inspect channel {}", index + 1))
            .clicked()
        {
            selected = Some(index);
        }
    }
    selected
}
fn bar(ui: &mut Ui, v: Option<u8>, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(118., 22.), egui::Sense::hover());
    let rail = egui::Rect::from_min_size(r.left_center() - vec2(0., 4.), vec2(79., 8.));
    let p = ui.painter();
    p.rect_filled(rail, 3., ui.visuals().faint_bg_color);
    if let Some(value) = v {
        p.rect_filled(
            egui::Rect::from_min_size(rail.min, vec2(rail.width() * value as f32 / 127., 8.)),
            3.,
            color,
        );
    }
    p.text(
        r.right_center(),
        egui::Align2::RIGHT_CENTER,
        v.map_or_else(|| "—".to_owned(), |v| v.to_string()),
        egui::FontId::monospace(14.),
        ui.visuals().text_color(),
    );
}

impl Selection {
    fn set<'a>(&mut self, id: &String, checked: bool, all_ids: impl Iterator<Item = &'a String>) {
        if self.all {
            self.ids = all_ids.cloned().collect();
            self.all = false;
        }
        if checked {
            self.ids.insert(id.clone());
        } else {
            self.ids.remove(id);
        }
    }
}

impl State {
    fn keyboard(&mut self, ui: &mut Ui) {
        let mut velocities = [0u8; 128];
        for (_, p) in self.visible_ports() {
            for (ch, c) in p.channels.iter().enumerate() {
                if self.channel.is_none_or(|filter| filter == ch) {
                    for (val, vel) in velocities.iter_mut().zip(c.keys) {
                        *val = (*val).max(vel);
                    }
                }
            }
        }
        let keyboard = crate::tools::keyboard::Piano::new(0, 127);
        let hit = keyboard.draw_with_hover(
            ui,
            84.,
            |k| {
                let v = velocities[k as usize];
                if self.solo_key == Some(k) {
                    Some(Color32::from_rgb(255, 180, 92))
                } else {
                    (v > 0).then_some(Color32::from_rgb(53, 100 + v, 195))
                }
            },
            |k| {
                format!(
                    "{}   ·   MIDI {k}   ·   Velocity {}",
                    decoder::note(k),
                    velocities[k as usize]
                )
            },
        );
        if let Some(k) = hit {
            self.solo_key = Some(k);
        }
    }
}
