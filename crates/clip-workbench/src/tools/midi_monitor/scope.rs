//! Bounded graph history, independent of log recording, search and clock filters.
mod desk;
mod plot;
use super::{State, View, decoder};
use crate::tools::view::value_slider;
use egui::Ui;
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
    Program,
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
            Self::Program => "Program".into(),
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
    zones: BTreeMap<Arc<str>, [u8; 2]>,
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
    fn control(&mut self, source: Arc<str>, ch: usize, t: f64, cc: u8, port: &decoder::Port) {
        let c = &port.channels[ch];
        if matches!(cc, 6 | 64 | 120 | 121 | 123..=127) {
            // Match the decoder's sounding keys, including notes held by CC64.
            for n in self
                .notes
                .iter_mut()
                .filter(|n| n.source == source && n.stop.is_none())
            {
                if port.channels[n.ch].keys[n.key as usize] == 0 {
                    n.stop = Some(t);
                }
            }
        }
        if cc == 121 {
            self.lanes.retain(|id, _| {
                id.source != source
                    || id.ch != Some(ch)
                    || matches!(id.kind, Kind::Keys | Kind::Velocity | Kind::Program)
            });
            return;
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
        if matches!(cc, 6 | 38 | 96 | 97)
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
    spacious: bool,
    recent: bool,
    control_query: String,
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
        if matches!(bytes, [0xb0 | 0xbf, 6 | 96 | 97, _]) {
            self.history.zones.insert(source.clone(), port.zones);
        }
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
            0x90 if bytes[2] != 0 => self.history.key(source.clone(), ch, t, bytes[1], bytes[2]),
            0x80 | 0x90 if c.keys[bytes[1] as usize] == 0 => {
                self.history.key(source.clone(), ch, t, bytes[1], 0)
            }
            0xa0 => push(Kind::Poly(bytes[1]), bytes[2] as f32),
            0xb0 => self.history.control(source.clone(), ch, t, bytes[1], port),
            0xc0 => push(Kind::Program, bytes[1] as f32),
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
        self.history.zones.remove(id);
    }
    fn now(&self) -> f64 {
        self.end + self.updated.map_or(0., |t| t.elapsed().as_secs_f64())
    }
    pub fn pause(&mut self) {
        self.end = self.now();
        self.updated = None;
    }
    pub fn stop(&mut self) {
        self.pause();
        for n in &mut self.history.notes {
            n.stop.get_or_insert(self.end);
        }
    }
    fn window(&mut self, ui: &mut Ui, view: View) -> plot::Window {
        let end = self.frozen.as_ref().map_or_else(|| self.now(), |(t, _)| *t);
        let span = SPANS[self.scale.unwrap_or(2)];
        if self.frozen.is_none() && self.updated.is_some() && end - self.end < span {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(30));
        }
        self.offset = self.offset.min((end - span).max(0.));
        if self.frozen.is_some() && end > span {
            ui.horizontal(|ui| {
                let label = ui.label("Look back");
                ui.spacing_mut().slider_width = (ui.available_width() - 130.).max(80.);
                value_slider(ui, "88888.88 s", &mut self.offset, 0., |val| {
                    egui::Slider::new(val, 0.0..=end - span)
                        .fixed_decimals(2)
                        .suffix(" s")
                })
                .labelled_by(label.id);
            });
        }
        plot::Window {
            end: end - self.offset,
            span,
            cursor: self.cursor.take().filter(|_| view != View::Controllers),
        }
    }
    pub fn controls(&mut self, ui: &mut Ui, view: View) {
        if view == View::Controllers {
            self.focus = None;
            ui.add(
                egui::TextEdit::singleline(&mut self.control_query)
                    .desired_width((ui.available_width() - 475.).clamp(130., 195.))
                    .hint_text("CC, bend, NRPN…"),
            )
            .on_hover_text("Find by name, CC number or parameter number");
            ui.weak("Range")
                .on_hover_text("Thin lines show the range over this interval.");
        }
        self.scale.get_or_insert(2);
        for (i, seconds) in SPANS.iter().enumerate() {
            ui.selectable_value(&mut self.scale, Some(i), format!("{seconds} s"));
        }
        ui.separator();
        let mut frozen = self.frozen.is_some();
        if ui
            .toggle_value(
                &mut frozen,
                if view == View::Controllers {
                    "Freeze"
                } else {
                    "Freeze graphs"
                },
            )
            .on_hover_text("Hold this view while incoming MIDI continues to be recorded")
            .changed()
        {
            self.frozen = frozen.then(|| (self.now(), self.history.clone()));
            self.offset = 0.;
        }
        if view == View::Graphs && self.focus.is_none() {
            ui.toggle_value(&mut self.spacious, "Large graphs")
                .on_hover_text(
                    "Give each trace more height. Click a trace to inspect it at full size.",
                );
        }
        if view != View::Timing && self.focus.is_none() {
            ui.toggle_value(&mut self.recent, "Recent only")
                .on_hover_text(
                    "Show controls touched in the displayed interval and notes sounding during it.",
                );
        }
        if self.focus.is_some() && ui.button("All graphs").clicked() {
            self.focus = None;
        }
    }
}
const SPANS: [f64; 4] = [1., 3., 6., 15.];

impl History {
    fn retain_recent(&self, sources: &mut BTreeMap<&str, Vec<&Lane>>, window: plot::Window) {
        let start = window.end - window.span;
        sources.retain(|_, lanes| {
            lanes.retain(|lane| {
                let samples = &self.lanes[lane];
                let first = samples.partition_point(|(t, _)| *t < start);
                if samples.get(first).is_some_and(|(t, _)| *t <= window.end) {
                    return true;
                }
                lane.kind == Kind::Keys
                    && self.notes.iter().any(|n| {
                        n.source == lane.source
                            && Some(n.ch) == lane.ch
                            && n.start <= window.end
                            && n.stop.is_none_or(|end| end > start)
                    })
            });
            !lanes.is_empty()
        });
    }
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
        let window = scope.window(ui, self.view);
        let history = scope
            .frozen
            .as_ref()
            .map_or(&scope.history, |(_, history)| history);
        let display = match self.view {
            View::Controllers => desk::Display::Meters {
                filtered: !scope.control_query.trim().is_empty(),
            },
            View::Timing => desk::Display::Timing,
            _ if scope.spacious || scope.focus.is_some() => desk::Display::Large,
            _ => desk::Display::Compact,
        };
        let mut sources = history.by_device(&self.filter, self.channel, self.view == View::Timing);
        if self.view == View::Controllers {
            let query = scope.control_query.to_lowercase().replace(' ', "");
            sources.retain(|_, lanes| {
                lanes.retain(|lane| lane.kind.matches_control(&query));
                !lanes.is_empty()
            });
        }
        scope.focus = scope.focus.take().filter(|id| {
            sources
                .get(id.source.as_ref())
                .is_some_and(|lanes| lanes.contains(&id))
        });
        if self.view != View::Timing && scope.recent && scope.focus.is_none() {
            history.retain_recent(&mut sources, window);
        }
        if sources.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(match display {
                    desk::Display::Meters { filtered: true } => "No matching controls",
                    desk::Display::Meters { filtered: false } => {
                        "Move a controller to see its value and range"
                    }
                    desk::Display::Timing => "Waiting for MIDI clock (F8)",
                    _ => "Waiting for matching notes, controls or clock",
                });
            });
            return;
        }
        let focused = scope.focus.as_ref();
        let mut panel = desk::Panel {
            inks: plot::Inks::new(ui),
            display,
            history,
            window,
            focused,
            height: ui.available_height(),
            cursor: None,
            clicked: None,
        };
        panel.render(
            ui,
            sources,
            desk::Inputs {
                known: &self.known,
                ports: &self.ports,
                filter: &mut self.filter,
                modes: &mut self.modes,
                channel: &mut self.channel,
            },
        );
        scope.cursor = panel.cursor;
        if scope.cursor != window.cursor {
            ui.ctx().request_repaint();
        }
        if let Some(id) = panel.clicked {
            scope.focus = if focused.is_some() { None } else { Some(id) };
            if self.view == View::Controllers {
                self.view = View::Graphs;
            }
        }
    }
}

impl Scope {
    pub(super) fn preview(&self, ui: &mut Ui) -> bool {
        let inks = plot::Inks::new(ui);
        let mut open = false;
        let h = ((ui.available_height() - 44.) / 4.).clamp(49., 85.);
        let window = plot::Window {
            end: self.end,
            span: 6.,
            cursor: None,
        };
        for lane in self.history.lanes.keys().filter(|l| {
            l.source.as_ref() == "example 0"
                && l.ch == Some(1)
                && matches!(
                    l.kind,
                    Kind::Keys | Kind::Bend | Kind::Pressure | Kind::Slide
                )
        }) {
            let response = plot::Graph {
                inks: &inks,
                history: &self.history,
                lane,
                peers: &[],
                merged: false,
                compact: false,
                window,
            }
            .render(ui, h);
            open |= response.clicked();
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::midi_monitor::Packet;

    #[test]
    fn a_frozen_mpe_meter_opens_the_same_chord_history_and_can_return_to_the_filter() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut s = State {
            view: View::Controllers,
            ..State::default()
        };
        s.example();
        s.scope.control_query = "CC 74".to_owned();
        let mut h = Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([930., 450.])
            .build_ui_state(|ui, state| state.show(ui), s);
        h.get_by_label("Freeze").click();
        h.run();
        let when = h.state().scope.frozen.as_ref().unwrap().0;
        let label = "example 0 · CC 74 · Slide";
        let meter = h.get_by_label(label);
        assert!(meter.rect().height() <= 35.);
        meter.click();
        h.run();
        assert!(h.state().view == View::Graphs);
        assert_eq!(h.state().scope.focus.as_ref().unwrap().kind, Kind::Slide);
        assert!(h.get_by_label(label).rect().height() > 160.);
        h.get_by_label("Controllers").click();
        h.run();
        assert!(h.state().scope.focus.is_none());
        assert_eq!(h.state().scope.frozen.as_ref().unwrap().0, when);
        assert_eq!(h.state().scope.control_query, "CC 74");
        assert!(h.get_by_label(label).rect().height() <= 35.);
    }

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
    fn inventory_keeps_early_mpe_setup_but_drops_a_replaced_port() {
        let mut s = State::default();
        for bytes in [[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 4], [0x91, 60, 90]] {
            send(&mut s, "9:1", 0.1, &bytes);
        }
        let info = |name: &str| crate::tools::midi_monitor::input::Inventory {
            names: [("9:1".into(), name.into())].into(),
            active: ["9:1".into()].into(),
            errors: vec![],
        };
        s.inventory(info("Keyboard"));
        assert_eq!(s.ports["9:1"].zones, [4, 0]);
        assert!(!s.scope.history.lanes.is_empty());
        s.inventory(info("Other"));
        assert!(s.ports.is_empty() && s.scope.history.lanes.is_empty());
    }
    #[test]
    fn a_wide_desk_keeps_eight_instruments_in_view_and_more_can_wrap() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut s = State::default();
        for i in 0..16 {
            let id = format!("port-{i:02}");
            s.known.insert(id.clone(), format!("Instrument {i}").into());
            send(&mut s, &id, i as f64 * 0.01, &[0x90, 48 + i, 80]);
            for cc in [1, 7, 10, 74] {
                send(&mut s, &id, i as f64 * 0.01, &[0xb0, cc, 60]);
            }
        }
        s.scope.pause();
        let mut h = Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([2355., 1220.])
            .build_ui_state(|ui, state| state.show(ui), s);
        h.run();
        let first = h.get_by_label("Instrument 0").rect();
        let eighth = h.get_by_label("Instrument 7").rect();
        let last = h.get_by_label("Instrument 15").rect();
        assert_eq!(first.top(), eighth.top());
        assert!(eighth.left() > first.right());
        assert!(last.top() > eighth.bottom() && last.bottom() + 250. < 1220.);
    }

    #[test]
    fn recent_lanes_include_held_notes_and_ignore_future_and_idle_controls() {
        let mut s = State::default();
        send(&mut s, "synth", 0., &[0x92, 65, 82]);
        send(&mut s, "synth", 1., &[0xb2, 10, 22]);
        send(&mut s, "synth", 3., &[0xb2, 11, 45]);
        send(&mut s, "other", 4., &[0x91, 48, 50]);
        send(&mut s, "synth", 5., &[0x82, 65, 0]);
        let h = &s.scope.history;
        let mut sources = h.by_device("", None, false);
        h.retain_recent(
            &mut sources,
            plot::Window {
                end: 3.5,
                span: 1.,
                cursor: None,
            },
        );
        assert_eq!(sources.len(), 1);
        let kinds: Vec<_> = sources["synth"].iter().map(|l| l.kind).collect();
        assert_eq!(kinds, [Kind::Keys, Kind::Cc(11)]);
    }

    #[test]
    fn frozen_mpe_history_preserves_the_zone_when_the_input_changes_mode() {
        let mut s = State::default();
        s.example();
        let snapshot = s.scope.history.clone();
        for msg in [[0xb0, 101, 0], [0xb0, 100, 6], [0xb0, 6, 0]] {
            send(&mut s, "example 0", 8.1, &msg);
        }
        assert_eq!(snapshot.zones["example 0"], [3, 0]);
        assert_eq!(s.scope.history.zones["example 0"], [0, 0]);
        assert!(!snapshot.zones.contains_key("example 1"));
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
