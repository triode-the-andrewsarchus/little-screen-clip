//! Receive-only multi-device MIDI diagnostics. Listen on entry until disconnected.
mod chord;
mod decoder;
mod example;
pub(super) mod input;
mod mode;
mod scope;
use decoder::{CLOCK, NOTES, Port, SYSEX, TYPES};
use egui::{Color32, RichText, ScrollArea, TextEdit, Ui, vec2};
use input::{Packet, Selection, Worker};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, atomic::Ordering::Relaxed},
};

const LIMIT: usize = 4096;
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum View {
    #[default]
    Graphs,
    Voices,
    Controllers,
    Timing,
    Messages,
    Inputs,
}
const VIEWS: [(View, &str); 6] = [
    (View::Graphs, "Graphs"),
    (View::Voices, "Voices & MPE"),
    (View::Controllers, "Controllers"),
    (View::Timing, "Timing"),
    (View::Messages, "Messages"),
    (View::Inputs, "Inputs"),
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
    entered: bool,
    worker: Option<Worker>,
    selection: Selection,
    known: BTreeMap<String, Arc<str>>,
    connected: BTreeSet<String>,
    ports: BTreeMap<String, Box<Port>>,
    error: String,
    events: VecDeque<Entry>,
    query: String,
    input_query: String,
    view: View,
    filter: String,
    channel: Option<usize>,
    hide: [bool; 8],
    paused: bool,
    show_clock: bool,
    total: u64,
    dropped: u64,
    pub(super) modes: mode::Modes,
    solo_key: Option<u8>,
    scope: scope::Scope,
    preview: Option<scope::Scope>,
    example: bool,
}

impl State {
    pub(super) fn suspend(&mut self) {
        self.entered = false;
        self.disconnect();
    }
    fn disconnect(&mut self) {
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
    fn start(&mut self, all: bool, ctx: &egui::Context) {
        if all {
            self.selection = Selection {
                all: true,
                ..Default::default()
            };
        }
        match Worker::start(self.selection.clone(), ctx) {
            Ok(worker) => {
                self.reset();
                self.modes.connect();
                self.known.clear();
                self.worker = Some(worker);
            }
            Err(e) => self.error = e,
        }
    }
    fn poll(&mut self, ctx: &egui::Context) {
        let Some(w) = &self.worker else {
            return;
        };
        let info = w.ports.try_iter().last();
        self.dropped = w.dropped.load(Relaxed);
        let packets = w.events.try_iter().take(2048).collect::<Vec<_>>();
        if let Some(info) = info {
            self.inventory(info);
        }
        if packets.len() == 2048 {
            ctx.request_repaint();
        }
        for packet in packets {
            self.ingest(packet);
        }
    }
    fn inventory(&mut self, info: input::Inventory) {
        let names: BTreeMap<String, Arc<str>> = info
            .names
            .into_iter()
            .map(|(id, name)| (id, Arc::from(name)))
            .collect();
        self.ports.retain(|id, _| {
            // A subscription can deliver its first events before its first inventory.
            let keep = info.active.contains(id)
                && self
                    .known
                    .get(id)
                    .is_none_or(|old| Some(old) == names.get(id));
            if !keep {
                self.scope.remove(id);
            }
            keep
        });
        self.known = names;
        self.connected = info.active;
        self.error = info.errors.join(" · ");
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
    fn has_session(&self) -> bool {
        // A disconnected input list or captured take can still be inspected.
        self.worker.is_some() || self.total > 0 || !self.known.is_empty()
    }

    // Only the live workbench owns subscriptions. Rendering a captured
    // performance for review must not start a new session or clear its data.
    pub(super) fn enter(&mut self, ctx: &egui::Context) {
        if !self.entered && !self.example {
            self.entered = true;
            self.start(true, ctx);
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        self.poll(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            for (view, name) in VIEWS {
                ui.selectable_value(&mut self.view, view, name);
            }
            if self.has_session() {
                ui.separator();
                self.session_bar(ui);
            }
        });
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        if !self.example
            && let Some(error) = &self.modes.error
        {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("MIDI mode changes will last this session only. {error}"),
            );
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
        if !self.has_session() {
            self.welcome(ui);
            return;
        }
        if self.view != View::Inputs {
            self.filters(ui);
        }
        match self.view {
            View::Voices => self.voices(ui),
            View::Timing => {
                self.transport(ui);
                self.dashboard(ui);
            }
            View::Messages => self.messages(ui),
            View::Graphs | View::Controllers => self.dashboard(ui),
            View::Inputs => self.inputs(ui),
        }
    }
    fn session_bar(&mut self, ui: &mut Ui) {
        if self.worker.is_some() {
            if ui.button("Disconnect").clicked() {
                self.disconnect();
            }
            if self.total == 0 && ui.button("Offline performance").clicked() {
                self.disconnect();
                self.example();
            }
            ui.label(format!(
                "{} inputs   {} events",
                self.connected.len(),
                self.total
            ));
        } else if self.example {
            ui.colored_label(ui.visuals().warn_fg_color, "Offline playback");
            if ui.button("Close").clicked() {
                self.start(true, ui.ctx());
            }
        } else {
            ui.weak("Stopped");
            if ui
                .button("Reconnect")
                .on_hover_text("Start a new capture, replacing this history")
                .clicked()
            {
                self.start(false, ui.ctx());
            }
        }
    }
    fn choose(&mut self, ctx: &egui::Context) {
        self.selection = Default::default();
        self.start(false, ctx);
        self.view = View::Inputs;
    }
    fn welcome(&mut self, ui: &mut Ui) {
        let (title, detail) = match self.view {
            View::Voices => (
                "Voices & MPE",
                "Follow every active key, bend, pressure and slide across channels.",
            ),
            View::Controllers => (
                "Controllers",
                "Inspect CC values, high-resolution pairs and parameter changes.",
            ),
            View::Timing => (
                "Timing",
                "Compare clock intervals, jitter, tempo and transport across inputs.",
            ),
            View::Messages => (
                "Messages",
                "Search, filter and copy timestamped MIDI events and raw hex.",
            ),
            View::Inputs => (
                "Inputs",
                "Pick specific devices or follow all inputs as they connect.",
            ),
            View::Graphs => (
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
                        self.start(true, ui.ctx());
                    }
                    if ui.button("Choose inputs").clicked() {
                        self.choose(ui.ctx());
                    }
                });
            });
            let right = &mut cols[1];
            right.weak("Offline performance · Click a trace to inspect");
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
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.input_query).hint_text("Filter ports"));
            if !self.example {
                for (all, label) in [(true, "Listen to all"), (false, "None")] {
                    let selected = self.selection.all == all && self.selection.ids.is_empty();
                    let hint = if all {
                        "Include inputs that connect later"
                    } else {
                        "Stop listening to every input"
                    };
                    if ui
                        .selectable_label(selected, label)
                        .on_hover_text(hint)
                        .clicked()
                    {
                        self.selection = Selection {
                            all,
                            ..Default::default()
                        };
                        changed = true;
                    }
                }
            }
        });
        // A bulk selection also changes whether newly attached ports are
        // subscribed, even while the inventory is still empty.
        changed |= self.input_rows(ui);
        if changed && let Some(w) = &self.worker {
            w.select(self.selection.clone());
        }
    }
    fn input_rows(&mut self, ui: &mut Ui) -> bool {
        if self.known.is_empty() {
            ui.label("Waiting for MIDI inputs. Ports refresh every two seconds.");
            return false;
        }
        let query = self.input_query.to_lowercase();
        let mut rows = self
            .known
            .iter()
            .filter(|(_, name)| query.is_empty() || name.to_lowercase().contains(&query))
            .peekable();
        if rows.peek().is_none() {
            ui.weak("No matching inputs");
            return false;
        }
        let width = (ui.available_width() - 664.).clamp(180., 520.);
        let heading = match (self.example, self.worker.is_some()) {
            (true, _) => "Instrument",
            (_, true) => "Listen to input",
            (_, false) => "Listen on reconnect",
        };
        ui.horizontal(|ui| {
            for (w, label) in [(width, heading), (116., "Display")] {
                super::view::aligned(ui, w, 22., egui::Label::new(RichText::new(label).weak()));
            }
            if !self.ports.is_empty() {
                ui.weak("Channels · click to inspect");
            }
        });
        let mut changed = false;
        ScrollArea::vertical()
            .id_salt("midi-inputs")
            .show(ui, |ui| {
                for (id, name) in rows {
                    ui.horizontal(|ui| {
                        changed |= self.selection.input(
                            ui,
                            width,
                            id,
                            name,
                            self.known.keys(),
                            self.example,
                        );
                        self.modes.select(
                            ui,
                            id,
                            name,
                            self.ports.get(id).map_or([0; 2], |p| p.zones),
                        );
                        if let Some(p) = self.ports.get(id)
                            && let Some(ch) = channels(ui, p)
                        {
                            self.channel = Some(ch);
                            self.filter = id.clone();
                            self.view = View::Graphs;
                        }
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
        changed
    }
    fn filters(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let name = match self.known.get(&self.filter) {
                Some(name) => input::caption(&self.filter, name),
                None if self.filter.is_empty() => "All inputs".into(),
                None => "Disconnected".into(),
            };
            egui::ComboBox::from_id_salt("midi-device")
                .width(187.)
                .truncate()
                .selected_text(name.as_ref())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter, String::new(), "All inputs");
                    for (id, name) in &self.known {
                        ui.selectable_value(
                            &mut self.filter,
                            id.clone(),
                            input::caption(id, name).as_ref(),
                        )
                        .on_hover_text(name.as_ref());
                    }
                })
                .response
                .accessible_name("MIDI input");
            if self.view != View::Timing {
                egui::ComboBox::from_id_salt("midi-ch")
                    .width(134.)
                    .selected_text(
                        self.channel
                            .map(|c| format!("Channel {}", c + 1))
                            .unwrap_or_else(|| "All channels".into()),
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.channel, None, "All channels");
                        for i in 0..16 {
                            ui.selectable_value(
                                &mut self.channel,
                                Some(i),
                                format!("Channel {}", i + 1),
                            );
                        }
                    })
                    .response
                    .accessible_name("MIDI channel");
            }
            if self.view == View::Messages {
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
                if matches!(self.view, View::Graphs | View::Controllers | View::Timing) {
                    ui.separator();
                    self.scope.controls(ui, self.view);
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
    fn visible_ports(&self) -> impl Iterator<Item = (&str, &str, &Port)> {
        self.ports
            .iter()
            .filter(|(k, _)| self.filter.is_empty() || self.filter == k.as_str())
            .map(|(id, p)| {
                (
                    id.as_str(),
                    self.known.get(id).map_or(id.as_str(), |s| s.as_ref()),
                    p.as_ref(),
                )
            })
    }
    fn transport(&self, ui: &mut Ui) {
        let rows = self.visible_ports().filter(|(_, _, p)| {
            p.bpm.is_none() && (!p.timecode.is_empty() || p.playing || p.ticks > 0)
        });
        ScrollArea::vertical()
            .id_salt("midi-clocks")
            .max_height(80.)
            .show(ui, |ui| {
                for (_, name, p) in rows {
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
                        cell(
                            ui,
                            b,
                            row_height,
                            RichText::new(input::caption(&e.source, &e.name)),
                        )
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
            if let Some(name) = self.known.get(&self.filter) {
                self.modes.select(
                    ui,
                    &self.filter,
                    name,
                    self.ports.get(&self.filter).map_or([0; 2], |p| p.zones),
                );
            }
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
        self.voice_chords(ui);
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
                    for (id, name, p) in self.visible_ports() {
                        any |= self.port_voices(
                            ui,
                            width,
                            &input::caption(id, name),
                            p,
                            self.modes.get(id, name),
                        );
                    }
                });
            if !any {
                ui.label("Play notes to see per-channel pitch, pressure and slide.");
            }
            for (_, name, p) in self.visible_ports().filter(|(_, _, p)| p.zones != [0, 0]) {
                ui.label(format!(
                    "{name}   MPE   lower {} · upper {} members",
                    p.zones[0], p.zones[1]
                ));
            }
        });
    }
    fn port_voices(&self, ui: &mut Ui, width: f32, name: &str, p: &Port, mode: mode::Mode) -> bool {
        let mut any = false;
        for (ch, c) in p
            .channels
            .iter()
            .enumerate()
            .filter(|(ch, _)| self.channel.is_none_or(|i| i == *ch))
        {
            let bend = p.bend(ch, mode);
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
}
fn channels(ui: &mut Ui, p: &Port) -> Option<usize> {
    let mut selected = None;
    ui.spacing_mut().item_spacing.x = 3.;
    ui.spacing_mut().button_padding.x = 4.;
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
            .add_sized([25., 26.], egui::Button::selectable(active, label))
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
    fn input<'a>(
        &mut self,
        ui: &mut Ui,
        width: f32,
        id: &String,
        name: &str,
        ids: impl Iterator<Item = &'a String>,
        example: bool,
    ) -> bool {
        let label = RichText::new(input::caption(id, name)).strong();
        if example {
            super::view::aligned(ui, width, 26., egui::Label::new(label).truncate())
                .on_hover_text(name);
            return false;
        }
        let mut checked = self.all || self.ids.contains(id);
        let response = ui
            .allocate_ui(vec2(width, 26.), |ui| {
                ui.set_width(width);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                ui.checkbox(&mut checked, label)
            })
            .inner;
        if response.on_hover_text(name).changed() {
            self.set(id, checked, ids);
            true
        } else {
            false
        }
    }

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

#[test]
fn selecting_one_of_two_similarly_named_ports_leaves_the_other_alone() {
    use egui_kittest::{Harness, kittest::Queryable};
    let mut state = State::default();
    for port in ["21:0", "21:1"] {
        state
            .known
            .insert(port.into(), format!("Keys:Keys MIDI {port}").into());
    }
    let mut h = Harness::builder()
        .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
        .with_size([930., 450.])
        .build_ui_state(|ui, state| state.inputs(ui), state);
    h.get_by_label("21:1   Keys MIDI").click();
    h.run();
    assert_eq!(h.state().selection.ids, BTreeSet::from(["21:1".to_owned()]));
    h.get_by_label("Listen to all").click();
    h.run();
    assert!(h.state().selection.all);
    h.get_by_label("21:1   Keys MIDI").click();
    h.run();
    assert!(!h.state().selection.all);
    assert_eq!(h.state().selection.ids, BTreeSet::from(["21:0".to_owned()]));
    h.get_by_label("None").click();
    h.run();
    assert!(h.state().selection.ids.is_empty());
}

impl State {
    fn keyboard(&mut self, ui: &mut Ui) {
        let mut velocities = [0u8; 128];
        for (_, _, p) in self.visible_ports() {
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
