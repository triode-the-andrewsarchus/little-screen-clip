//! Receive-only multi-device MIDI diagnostics. Capturing is always opt-in.
mod decoder;
mod input;
use decoder::{CLOCK, NOTES, Port, SYSEX, TYPES};
use egui::{Color32, RichText, ScrollArea, TextEdit, Ui, vec2};
use input::{Packet, Selection, Worker};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Duration,
};

const LIMIT: usize = 4096;
const VIEWS: [&str; 4] = ["Messages", "Voices & MPE", "Controllers", "Inputs"];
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
}

impl State {
    pub(super) fn suspend(&mut self) {
        self.worker = None;
        self.connected.clear();
        self.ports.clear();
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
                self.worker = Some(worker);
                self.error.clear();
                self.paused = false;
                self.total = 0;
                self.events.clear();
                self.dropped = 0;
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
            self.ports
                .retain(|id, _| info.active.contains(id) && self.known.get(id) == names.get(id));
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
            if self.worker.is_some() {
                if ui.button("Disconnect").clicked() {
                    self.suspend();
                }
                ui.weak(format!(
                    "{} inputs    {} messages",
                    self.connected.len(),
                    self.total
                ));
            } else {
                if ui.button("Listen to all").clicked() {
                    self.start(true);
                }
                if ui.button("Choose inputs").clicked() {
                    self.selection = Default::default();
                    self.start(false);
                    self.view = 3;
                }
            }
            ui.separator();
            for (i, name) in VIEWS.iter().enumerate() {
                ui.selectable_value(&mut self.view, i, *name);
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
        if self.view == 3 {
            self.inputs(ui);
            return;
        }
        self.filters(ui);
        self.transport(ui);
        match self.view {
            1 => self.voices(ui),
            2 => self.controllers(ui),
            _ => self.messages(ui),
        }
    }
    fn inputs(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(TextEdit::singleline(&mut self.input_query).hint_text("Filter ports"));
            let all = ui.button("All including new ports").clicked();
            if all || ui.button("None").clicked() {
                self.selection = Selection {
                    all,
                    ..Default::default()
                };
                if let Some(w) = &self.worker {
                    w.select(self.selection.clone());
                }
            }
            if self.worker.is_none() && ui.button("Connect selected").clicked() {
                self.start(false);
            }
        });
        if self.known.is_empty() {
            ui.weak("Choose inputs to scan. Connected ports refresh every two seconds.");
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
                        let mut checked = self.selection.all || self.selection.ids.contains(id);
                        if ui.checkbox(&mut checked, name.as_ref()).changed() {
                            self.selection.set(id, checked, self.known.keys());
                            if let Some(w) = &self.worker {
                                w.select(self.selection.clone());
                            }
                        }
                        ui.weak(id);
                        if self.connected.contains(id) {
                            ui.colored_label(Color32::from_rgb(66, 190, 151), "Live");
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
            if self.view == 0 {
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
            } else if ui.button("Reset tracking").clicked() {
                self.ports.clear();
                self.dropped = 0;
                if let Some(w) = &self.worker {
                    w.dropped.store(0, Relaxed);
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
        let rows = self
            .visible_ports()
            .filter(|(_, p)| p.bpm.is_some() || !p.timecode.is_empty() || p.playing || p.ticks > 0);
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
            ui.weak("RPN 6 detects zones. RPN 0 sets bend range per channel.");
        });
        self.keyboard(ui);
        ScrollArea::both().id_salt("midi-voices").show(ui, |ui| {
            let mut any = false;
            for (id, (name, p)) in self.visible_ports().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(name);
                    if p.zones != [0, 0] {
                        ui.weak(format!(
                            "MPE   lower {} · upper {} members",
                            p.zones[0], p.zones[1]
                        ));
                    }
                });
                egui::Grid::new(("voices", id))
                    .striped(true)
                    .spacing(vec2(15., 5.))
                    .show(ui, |ui| {
                        for col in [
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
                        for (ch, c) in p
                            .channels
                            .iter()
                            .enumerate()
                            .filter(|(ch, _)| self.channel.is_none_or(|i| i == *ch))
                        {
                            let bend = p.bend(ch, self.manual_mpe);
                            for (k, v) in
                                c.keys.iter().copied().enumerate().filter(|(_, v)| *v != 0)
                            {
                                any = true;
                                ui.monospace(format!("{:2}", ch + 1));
                                ui.strong(decoder::note(k as u8));
                                ui.monospace(k.to_string());
                                bar(ui, Some(v));
                                ui.monospace(format!("{bend:+.2}"));
                                bar(ui, c.poly[k].or(c.pressure));
                                bar(ui, c.controllers[74]);
                                ui.weak(if c.held[k] { "Down" } else { "Sustain" });
                                ui.end_row();
                            }
                        }
                    });
                ui.separator();
            }
            if !any {
                ui.weak("Play notes to see per-channel pitch, pressure and slide.");
            }
        });
    }
    fn controllers(&self, ui: &mut Ui) {
        ScrollArea::both().id_salt("midi-controls").show(ui, |ui| {
            let mut any = false;
            for (id, (name, p)) in self.visible_ports().enumerate() {
                for (ch, c) in p
                    .channels
                    .iter()
                    .enumerate()
                    .filter(|(ch, _)| self.channel.is_none_or(|i| i == *ch))
                {
                    if c.controllers.iter().all(Option::is_none)
                        && c.pressure.is_none()
                        && c.bend == 0
                        && c.program.is_none()
                    {
                        continue;
                    }
                    any = true;
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(name);
                        ui.strong(format!("Channel {}", ch + 1));
                        if let Some(program) = c.program {
                            ui.label(format!("Program {program}"));
                        }
                        ui.monospace(format!("Pitch {:+}", c.bend));
                        if let Some(v) = c.pressure {
                            ui.label(format!("Pressure {v}"));
                        }
                    });
                    egui::Grid::new(("controllers", id, ch))
                        .striped(true)
                        .spacing(vec2(14., 5.))
                        .show(ui, |ui| {
                            for (n, v) in c.controllers.iter().enumerate() {
                                let Some(v) = *v else {
                                    continue;
                                };
                                ui.monospace(format!("CC {n:3}"));
                                ui.label(decoder::controller(n as u8));
                                bar(ui, Some(v));
                                if n < 32
                                    && let Some(value) = c.combined(n)
                                {
                                    ui.monospace(format!("CC {n}+{}    {value:5} / 16383", n + 32));
                                }
                                ui.end_row();
                            }
                        });
                    ui.separator();
                }
            }
            if !any {
                ui.weak("Move a controller to see its current value and 14-bit pairs.");
            }
        });
    }
}
fn bar(ui: &mut Ui, v: Option<u8>) {
    if let Some(value) = v {
        ui.add(
            egui::ProgressBar::new(value as f32 / 127.)
                .desired_width(112.)
                .text(value.to_string()),
        );
    } else {
        ui.weak("—");
    }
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
    fn keyboard(&self, ui: &mut Ui) {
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
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 92.), egui::Sense::hover());
        let w = rect.width() / 75.;
        let mut hover = None;
        for black in [false, true] {
            let mut n = 0;
            for (i, v) in velocities.into_iter().enumerate() {
                let sharp = matches!(i % 12, 1 | 3 | 6 | 8 | 10);
                let x = rect.left() + n as f32 * w;
                n += usize::from(!sharp);
                if sharp != black {
                    continue;
                }
                let (x, min_w, h, base) = if sharp {
                    (x - w * 0.32, w * 0.64, 53., Color32::from_gray(27))
                } else {
                    (x, w - 1., 90., Color32::from_gray(209))
                };
                let key = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(min_w, h));
                let color = if v > 0 {
                    Color32::from_rgb(53, 100 + v, 195)
                } else {
                    base
                };
                ui.painter().rect_filled(key, 2., color);
                if i % 12 == 0 {
                    ui.painter().text(
                        key.center_bottom() - vec2(0., 3.),
                        egui::Align2::CENTER_BOTTOM,
                        decoder::note(i as u8),
                        egui::FontId::monospace(9.),
                        Color32::BLACK,
                    );
                }
                if response.hover_pos().is_some_and(|p| key.contains(p)) {
                    hover = Some((i, v));
                }
            }
        }
        if let Some((k, v)) = hover {
            response.on_hover_text(format!(
                "{}   MIDI {k}   Velocity {v}",
                decoder::note(k as u8)
            ));
        }
    }
}
