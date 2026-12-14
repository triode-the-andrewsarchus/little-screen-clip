//! Bounded graph history, independent of log recording, search and clock filters.
mod plot;
use super::{State, decoder};
use egui::{Color32, RichText, Ui};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::Instant,
};

const MAX_LANES: usize = 512;
const MAX_NOTES: usize = 4096;
const MAX_POINTS: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Keys,
    Velocity,
    Bend,
    Pressure,
    Poly(u8),
    Slide,
    Parameter(bool, u16),
    Pair(u8),
    Cc(u8),
    Clock,
}
impl Kind {
    fn name(self) -> String {
        match self {
            Self::Keys => "Notes".into(),
            Self::Velocity => "Velocity".into(),
            Self::Bend => "Pitch bend".into(),
            Self::Pressure => "Pressure".into(),
            Self::Poly(k) => format!("{} pressure", decoder::note(k)),
            Self::Slide => "CC 74 · Slide".into(),
            Self::Parameter(n, i) => format!("{} {i}", if n { "NRPN" } else { "RPN" }),
            Self::Pair(i) => format!("CC {i}+{}", i + 32),
            Self::Cc(i) => format!("CC {i} · {}", decoder::controller(i)),
            Self::Clock => "Clock interval".into(),
        }
    }
    fn range(self) -> (f32, f32) {
        match self {
            Self::Bend => (-8192., 8191.),
            Self::Parameter(..) | Self::Pair(_) => (0., 16383.),
            _ => (0., 127.),
        }
    }
}
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Lane {
    source: Arc<str>,
    ch: Option<usize>,
    kind: Kind,
}
#[derive(Clone)]
struct Note {
    source: Arc<str>,
    ch: usize,
    key: u8,
    velocity: u8,
    start: f64,
    stop: Option<f64>,
}
#[derive(Default, Clone)]
struct History {
    lanes: BTreeMap<Lane, VecDeque<(f64, f32)>>,
    notes: VecDeque<Note>,
    clocks: BTreeMap<Arc<str>, u64>,
}
impl History {
    fn point(&mut self, lane: Lane, time: f64, value: f32) {
        if self.lanes.len() >= MAX_LANES
            && !self.lanes.contains_key(&lane)
            && let Some(stale) = self
                .lanes
                .iter()
                .min_by(|a, b| a.1.back().unwrap().0.total_cmp(&b.1.back().unwrap().0))
                .map(|(lane, _)| lane.clone())
        {
            self.lanes.remove(&stale);
        }
        let points = self.lanes.entry(lane).or_default();
        if points.len() >= MAX_POINTS {
            points.pop_front();
        }
        points.push_back((time, value));
    }
    fn key(&mut self, source: Arc<str>, ch: usize, time: f64, key: u8, v: u8) {
        if let Some(prev) = self
            .notes
            .iter_mut()
            .rev()
            .find(|n| n.ch == ch && n.key == key && n.source == source && n.stop.is_none())
        {
            prev.stop = Some(time);
        }
        if v > 0 {
            if self.notes.len() >= MAX_NOTES {
                self.notes.pop_front();
            }
            self.notes.push_back(Note {
                source: source.clone(),
                ch,
                key,
                velocity: v,
                start: time,
                stop: None,
            });
            for (kind, value) in [(Kind::Keys, key), (Kind::Velocity, v)] {
                self.point(
                    Lane {
                        source: source.clone(),
                        ch: Some(ch),
                        kind,
                    },
                    time,
                    value as f32,
                );
            }
        }
    }
    fn control(&mut self, source: Arc<str>, ch: usize, t: f64, cc: u8, c: &decoder::Channel) {
        if cc == 121 {
            self.lanes.retain(|id, _| {
                id.source != source
                    || id.ch != Some(ch)
                    || matches!(id.kind, Kind::Keys | Kind::Velocity)
            });
            return;
        }
        if matches!(cc, 120 | 123..=127) {
            for n in self
                .notes
                .iter_mut()
                .filter(|n| n.source == source && n.ch == ch && n.stop.is_none())
            {
                n.stop = Some(t);
            }
        }
        let mut record = |kind, v| {
            self.point(
                Lane {
                    source: source.clone(),
                    ch: Some(ch),
                    kind,
                },
                t,
                v,
            )
        };
        if let Some(v) = c.controllers[cc as usize] {
            record(if cc == 74 { Kind::Slide } else { Kind::Cc(cc) }, v as f32);
        }
        if cc < 64
            && let Some(v) = c.combined((cc % 32) as usize)
        {
            record(Kind::Pair(cc % 32), v as f32);
        }
        if matches!(cc, 6 | 38)
            && let Some((n, i, v)) = c.parameter()
        {
            record(Kind::Parameter(n, i), v as f32);
        }
    }
    fn clock(&mut self, source: Arc<str>, t: f64, micros: u64) {
        if let Some(prev) = self.clocks.insert(source.clone(), micros)
            && let Some(dt @ 1..=500_000) = micros.checked_sub(prev)
        {
            self.point(
                Lane {
                    source,
                    ch: None,
                    kind: Kind::Clock,
                },
                t,
                dt as f32 / 1000.,
            );
        }
    }
}
#[derive(Default)]
pub(super) struct Scope {
    history: History,
    end: f64,
    updated: Option<Instant>,
    frozen: Option<(f64, History)>,
    scale: Option<usize>,
    focus: Option<Lane>,
    cursor: Option<f64>,
    offset: f64,
}
impl Scope {
    pub fn track(
        &mut self,
        source: &Arc<str>,
        elapsed: f64,
        timestamp: u64,
        bytes: &[u8],
        ch: Option<usize>,
        port: &decoder::Port,
    ) {
        let t = elapsed.max(self.end);
        self.end = t;
        self.updated = Some(Instant::now());
        let Some(ch) = ch else {
            match bytes {
                [0xf8] => self.history.clock(source.clone(), t, timestamp),
                [0xff] => self.remove(source),
                _ => {}
            }
            return;
        };
        let c = &port.channels[ch];
        let mut push = |kind, v| {
            self.history.point(
                Lane {
                    source: source.clone(),
                    ch: Some(ch),
                    kind,
                },
                t,
                v,
            )
        };
        match bytes[0] & 0xf0 {
            0x80 => self.history.key(source.clone(), ch, t, bytes[1], 0),
            0x90 => self.history.key(source.clone(), ch, t, bytes[1], bytes[2]),
            0xa0 => push(Kind::Poly(bytes[1]), bytes[2] as f32),
            0xb0 => self.history.control(source.clone(), ch, t, bytes[1], c),
            0xd0 => push(Kind::Pressure, bytes[1] as f32),
            0xe0 => push(Kind::Bend, c.bend as f32),
            _ => {}
        }
    }
    pub fn remove(&mut self, id: &str) {
        self.history
            .lanes
            .retain(|lane, _| lane.source.as_ref() != id);
        self.history.notes.retain(|n| n.source.as_ref() != id);
        self.history.clocks.remove(id);
    }
    fn now(&self) -> f64 {
        self.end + self.updated.map_or(0., |t| t.elapsed().as_secs_f64())
    }
    pub fn stop(&mut self) {
        self.end = self.now();
        self.updated = None;
        for n in &mut self.history.notes {
            n.stop.get_or_insert(self.end);
        }
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        let mut frozen = self.frozen.is_some();
        if ui
            .toggle_value(&mut frozen, "Freeze graphs")
            .on_hover_text("Hold this view while incoming MIDI continues to be recorded")
            .changed()
        {
            self.frozen = frozen.then(|| (self.now(), self.history.clone()));
            self.offset = 0.;
        }
        self.scale.get_or_insert(2);
        for (i, seconds) in SPANS.iter().enumerate() {
            ui.selectable_value(&mut self.scale, Some(i), format!("{seconds} s"));
        }
        if self.focus.is_some() && ui.button("All graphs").clicked() {
            self.focus = None;
        }
    }
}
const SPANS: [f64; 4] = [1., 3., 6., 15.];

struct Panel<'a> {
    history: &'a History,
    window: plot::Window,
    timing: bool,
    focused: Option<&'a Lane>,
    height: f32,
    cursor: Option<f64>,
    clicked: Option<Lane>,
}
impl Panel<'_> {
    fn lane_height(&self, ui: &Ui, lanes: &[&Lane], title_height: f32) -> f32 {
        let gap = ui.spacing().item_spacing.y;
        let room = self.height - title_height;
        if self.timing {
            let available = room - ui.spacing().interact_size.y - gap;
            return if self.focused.is_some() {
                available.max(135.)
            } else {
                available.clamp(108., 295.)
            };
        }
        if self.focused.is_some() {
            return (room - ui.text_style_height(&egui::TextStyle::Body) - gap).max(130.);
        }
        // Clock lanes have no channel. Each subsequent group has a channel heading.
        let headers = lanes
            .chunk_by(|a, b| a.ch == b.ch)
            .filter(|g| g[0].ch.is_some())
            .count();
        let charts = room - headers as f32 * (ui.text_style_height(&egui::TextStyle::Body) + gap);
        (charts / lanes.len() as f32 - gap).clamp(52., 165.)
    }
    fn lanes(
        &mut self,
        ui: &mut Ui,
        lanes: &[&Lane],
        port: Option<&decoder::Port>,
        title_height: f32,
    ) {
        let h = self.lane_height(ui, lanes, title_height);
        let mut channel = None;
        for &lane in lanes {
            if self.focused.is_some_and(|f| f != lane) {
                continue;
            }
            if channel != lane.ch {
                channel = lane.ch;
                if let Some(ch) = channel {
                    let program = port.and_then(|p| p.channels[ch].program);
                    let extra = program.map_or_else(String::new, |p| format!("    Program {p}"));
                    ui.label(
                        RichText::new(format!("CHANNEL {}{extra}", ch + 1))
                            .monospace()
                            .size(13.)
                            .color(plot::DIM),
                    );
                }
            }
            let graph = plot::Graph {
                history: self.history,
                lane,
                window: self.window,
            };
            if self.timing {
                graph.clock_summary(ui);
            }
            let response = graph.render(ui, h);
            if let Some(t) = graph.hover(&response) {
                self.cursor = Some(t);
            }
            if response.clicked() {
                self.clicked = Some(lane.clone());
            }
        }
    }
    fn render(
        &mut self,
        ui: &mut Ui,
        sources: BTreeMap<&str, Vec<&Lane>>,
        known: &BTreeMap<String, Arc<str>>,
        ports: &BTreeMap<String, Box<decoder::Port>>,
        filter: &mut String,
    ) {
        let cols = if self.focused.is_some() || self.timing {
            1
        } else {
            (ui.available_width() / 337.).floor().clamp(1., 4.) as usize
        }
        .min(sources.len());
        egui::ScrollArea::vertical()
            .id_salt(("midi-scopes", self.timing, self.focused.is_some()))
            .show(ui, |ui| {
                ui.columns(cols, |columns| {
                    for (index, (source, lanes)) in sources.into_iter().enumerate() {
                        if self.focused.is_some_and(|f| f.source.as_ref() != source) {
                            continue;
                        }
                        let ui = &mut columns[index % cols];
                        if index >= cols && self.focused.is_none() {
                            ui.add_space(10.);
                        }
                        let title = known.get(source).map_or(source, |s| s.as_ref());
                        let port = ports.get(source).map(|p| p.as_ref());
                        ui.push_id(source, |ui| {
                            let top = ui.cursor().top();
                            let label = ui.add(
                                egui::Label::new(RichText::new(title).strong().size(18.))
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            );
                            if label
                                .on_hover_text(format!("{title}  ·  Click to isolate or show all"))
                                .clicked()
                            {
                                *filter = if filter == source {
                                    String::new()
                                } else {
                                    source.to_owned()
                                };
                            }
                            if let Some(p) = port
                                && let Some(bpm) = p.bpm
                            {
                                ui.monospace(format!(
                                    "{}    {bpm:.2} BPM    {} + {}/24   {}",
                                    if p.playing { "Play" } else { "Stop" },
                                    p.ticks / 24,
                                    p.ticks % 24,
                                    p.timecode
                                ));
                            }
                            self.lanes(ui, &lanes, port, ui.cursor().top() - top);
                        });
                    }
                });
            });
    }
}
impl History {
    fn by_device(
        &self,
        filter: &str,
        channel: Option<usize>,
        timing: bool,
    ) -> BTreeMap<&str, Vec<&Lane>> {
        let mut sources = BTreeMap::<&str, Vec<&Lane>>::new();
        for lane in self.lanes.keys() {
            let allowed = filter.is_empty() || filter == lane.source.as_ref();
            let matching = if timing {
                lane.kind == Kind::Clock
            } else {
                channel.is_none() || channel == lane.ch
            };
            if allowed && matching {
                sources.entry(&lane.source).or_default().push(lane);
            }
        }
        sources
    }
}
impl State {
    pub(super) fn dashboard(&mut self, ui: &mut Ui) {
        let scope = &mut self.scope;
        let (end, history) = scope
            .frozen
            .as_ref()
            .map_or((scope.now(), &scope.history), |(t, h)| (*t, h));
        let span = SPANS[scope.scale.unwrap_or(2)];
        scope.offset = scope.offset.min((end - span).max(0.));
        if scope.frozen.is_some() && end > span {
            ui.horizontal(|ui| {
                ui.label("Look back");
                ui.spacing_mut().slider_width = (ui.available_width() - 130.).max(80.);
                ui.add(
                    egui::Slider::new(&mut scope.offset, 0.0..=end - span)
                        .fixed_decimals(2)
                        .suffix(" s"),
                );
            });
        }
        let window = plot::Window {
            end: end - scope.offset,
            span,
            cursor: scope.cursor.take(),
        };
        let timing = self.view == 3;
        let sources = history.by_device(&self.filter, self.channel, timing);
        if sources.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(if timing {
                    "Waiting for MIDI clock (F8)"
                } else {
                    "Waiting for matching notes, controls or clock"
                });
            });
            return;
        }
        let focused = scope.focus.as_ref().filter(|id| {
            sources
                .get(id.source.as_ref())
                .is_some_and(|lanes| lanes.contains(id))
        });
        let mut panel = Panel {
            history,
            window,
            timing,
            focused,
            height: ui.available_height(),
            cursor: None,
            clicked: None,
        };
        panel.render(ui, sources, &self.known, &self.ports, &mut self.filter);
        scope.cursor = panel.cursor;
        if scope.cursor != window.cursor {
            ui.ctx().request_repaint();
        }
        if let Some(id) = panel.clicked {
            scope.focus = if focused.is_some() { None } else { Some(id) };
        }
    }
}

impl Scope {
    pub(super) fn preview(&self, ui: &mut Ui) -> bool {
        let mut open = false;
        let h = ((ui.available_height() - 44.) / 4.).clamp(49., 85.);
        let window = plot::Window {
            end: self.end,
            span: 6.,
            cursor: None,
        };
        for lane in self
            .history
            .lanes
            .keys()
            .filter(|l| l.source.as_ref() == "example 0" && !matches!(l.kind, Kind::Velocity))
        {
            let response = plot::Graph {
                history: &self.history,
                lane,
                window,
            }
            .render(ui, h);
            open |= response.clicked();
        }
        open
    }
    pub(super) fn cc(&self, ui: &mut Ui, source: &str, ch: usize, n: u8) -> egui::Response {
        let kind = if n == 74 { Kind::Slide } else { Kind::Cc(n) };
        let id = Lane {
            source: source.into(),
            ch: Some(ch),
            kind,
        };
        if let Some((lane, _)) = self.history.lanes.get_key_value(&id) {
            let window = plot::Window {
                end: self.now(),
                span: 6.,
                cursor: None,
            };
            let graph = plot::Graph {
                history: &self.history,
                lane,
                window,
            };
            return graph.render(ui, 87.);
        }
        ui.weak("No history")
    }
    pub(super) fn focus_cc(&mut self, source: &str, ch: usize, n: u8) {
        self.focus = Some(Lane {
            source: source.into(),
            ch: Some(ch),
            kind: if n == 74 { Kind::Slide } else { Kind::Cc(n) },
        });
        self.frozen = None;
        self.offset = 0.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::midi_monitor::Packet;
    fn send(s: &mut State, id: &str, t: f64, bytes: &[u8]) {
        s.ingest(Packet {
            device: id.into(),
            timestamp: (t * 1e6).round() as u64,
            elapsed: t,
            bytes: bytes.into(),
            size: bytes.len(),
        });
    }
    #[test]
    fn note_durations_are_separate_for_port_channel_and_retrigger() {
        let mut s = State::default();
        send(&mut s, "a", 0., &[0x90, 60, 100]);
        send(&mut s, "b", 0.1, &[0x90, 60, 70]);
        send(&mut s, "a", 0.2, &[0x91, 60, 40]);
        send(&mut s, "a", 0.3, &[0x90, 60, 20]);
        send(&mut s, "a", 0.4, &[0x90, 60, 0]);
        send(&mut s, "b", 0.5, &[0xb0, 123, 0]);
        let stops = s
            .scope
            .history
            .notes
            .iter()
            .map(|n| n.stop)
            .collect::<Vec<_>>();
        assert_eq!(stops, [Some(0.3), Some(0.5), None, Some(0.4)]);
        assert_eq!(s.scope.history.by_device("a", Some(1), false)["a"].len(), 2);
    }
    #[test]
    fn high_resolution_parameter_and_signed_pitch_are_not_truncated() {
        let mut s = State::default();
        for msg in [
            [0xb2, 99, 2],
            [0xb2, 98, 6],
            [0xb2, 6, 93],
            [0xb2, 38, 4],
            [0xe2, 1, 0],
        ] {
            send(&mut s, "a", 0.1, &msg);
        }
        let last = |kind| {
            s.scope.history.lanes[&Lane {
                source: "a".into(),
                ch: Some(2),
                kind,
            }]
                .back()
                .unwrap()
                .1
        };
        assert_eq!(last(Kind::Parameter(true, 262)), 11908.);
        assert_eq!(last(Kind::Pair(6)), 11908.);
        assert_eq!(last(Kind::Bend), -8191.);
    }
    #[test]
    fn clock_capture_survives_hidden_and_frozen_log_without_crossing_devices() {
        let mut s = State {
            paused: true,
            ..State::default()
        };
        for (source, time) in [("a", 0.), ("b", 0.005), ("a", 0.021), ("b", 0.025)] {
            send(&mut s, source, time, &[0xf8]);
        }
        assert!(s.events.is_empty());
        let times = s
            .scope
            .history
            .lanes
            .values()
            .map(|points| points[0].1)
            .collect::<Vec<_>>();
        assert_eq!(times, [21., 20.]);
        s.scope.remove("a");
        assert_eq!(s.scope.history.lanes.len(), 1);
    }
    #[test]
    fn graph_history_is_bounded_and_frozen_views_are_independent() {
        let mut s = State::default();
        for i in 0..MAX_POINTS + 4 {
            send(&mut s, "keys", i as f64 / 500., &[0xd0, 63]);
        }
        let snap = s.scope.history.clone();
        send(&mut s, "keys", 9., &[0xb0, 121, 0]);
        assert!(s.scope.history.lanes.is_empty());
        let points = snap.lanes.values().next().unwrap();
        assert_eq!(points.len(), MAX_POINTS);
        assert_eq!(points[0].0, 0.008);
    }
    #[test]
    fn example_is_offline_and_reset_removes_history() {
        let mut s = State::default();
        s.example();
        assert!(s.worker.is_none() && s.example);
        assert_eq!(s.scope.history.by_device("", None, false).len(), 3);
        assert_eq!(s.scope.history.by_device("", None, true).len(), 1);
        s.reset();
        assert!(s.events.is_empty() && s.scope.history.lanes.is_empty());
    }
}
