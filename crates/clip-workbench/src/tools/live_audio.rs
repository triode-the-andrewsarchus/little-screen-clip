//! Live tools share a single explicitly started rig across all six views.
mod backend;
pub(super) mod capture;
mod effects;
mod engine;
mod meter;
mod music;
mod session;
mod views;

use effects::Choice;
use egui::{Color32, RichText, Ui};
use engine::Controls;
use session::{Command, Event, Session};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

pub(super) const TABS: &[&str] = &[
    "Live rig",
    "Tuner",
    "Spectrum",
    "Stereo & loudness",
    "Generator",
    "Music & tempo",
];
const LABELS: [&str; 8] = [
    "MIC1",
    "MIC2",
    "INSTRUMENT_IN",
    "HW_FX_RETURN_L",
    "HW_FX_RETURN_R",
    "MONITOR_L",
    "MONITOR_R",
    "HW_FX_SEND_MONO",
];
const ROUTES: [Route; 5] = [
    Route::Mic,
    Route::Pair,
    Route::Direct,
    Route::Pedals,
    Route::Tone,
];
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Mic,
    Pair,
    Direct,
    Pedals,
    Tone,
}
impl Route {
    fn name(self) -> &'static str {
        match self {
            Self::Mic => "Mic",
            Self::Pair => "Stereo mics",
            Self::Direct => "Instrument",
            Self::Pedals => "Pedal loop",
            Self::Tone => "Generator",
        }
    }
    fn instrument(self) -> bool {
        matches!(self, Self::Direct | Self::Pedals)
    }
    fn mapping(self) -> &'static [(usize, usize)] {
        match self {
            Self::Mic => &[(0, 0)],
            Self::Pair => &[(0, 0), (1, 1)],
            Self::Direct => &[(2, 2)],
            Self::Pedals => &[(2, 2), (7, 5), (3, 0), (4, 1)],
            Self::Tone => &[],
        }
    }
}
#[derive(Clone)]
struct Setup {
    route: Route,
    rate: u32,
    ports: [String; 8],
    amp: Choice,
    cab: Choice,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            route: Route::Mic,
            rate: 48000,
            ports: Default::default(),
            amp: Default::default(),
            cab: Default::default(),
        }
    }
}
impl Setup {
    fn monitors(&self) -> bool {
        self.ports[5..=6].iter().all(|s| !s.is_empty())
    }
    fn targets(&self) -> Result<[String; 6], String> {
        let mut targets: [String; 6] = Default::default();
        let need_outputs =
            self.route == Route::Tone || self.ports[5..=6].iter().any(|s| !s.is_empty());
        let monitors = if need_outputs {
            &[(5, 3), (6, 4)][..]
        } else {
            &[]
        };
        for &(source, target) in self.route.mapping().iter().chain(monitors) {
            let port = self.ports[source].trim();
            if port.is_empty() {
                return Err(format!("Choose {} on Live rig", LABELS[source]));
            }
            if targets.iter().any(|target| target == port) {
                return Err(format!("Choose a separate port for {}", LABELS[source]));
            }
            targets[target] = port.into();
        }
        Ok(targets)
    }
}

struct Signal {
    level: f32,
    send: f32,
    matching: bool,
    monitor: bool,
    wave: usize,
    start: f32,
    end: f32,
    seconds: f32,
}
impl Default for Signal {
    fn default() -> Self {
        Self {
            level: -24.,
            send: -12.,
            matching: false,
            monitor: false,
            wave: 0,
            start: 440.,
            end: 18000.,
            seconds: 10.,
        }
    }
}
impl Signal {
    fn publish(&self, c: &Controls) {
        c.monitor.store(self.monitor, Relaxed);
        c.matching.store(self.matching, Relaxed);
        c.wave.store(self.wave as u32, Relaxed);
        for (slot, x) in [
            (&c.level, 10f32.powf(self.level / 20.)),
            (&c.send, 10f32.powf(self.send / 20.)),
            (&c.frequency, self.start),
            (&c.end, self.end),
            (&c.seconds, self.seconds),
        ] {
            slot.store(x.to_bits(), Relaxed);
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    config: BTreeMap<String, String>,
    setup: Setup,
    signal: Signal,
    ports: backend::Ports,
    controls: Arc<Controls>,
    session: Option<Session>,
    scanning: bool,
    started: bool,
    meter: meter::Meter,
    trace: views::tuner::Trace,
    record_path: String,
    recording: Option<(String, Instant)>,
    saved: String,
    error: String,
    music: music::Music,
    texture: Option<egui::TextureHandle>,
    history: VecDeque<Vec<f32>>,
    freeze: bool,
    routing_open: bool,
    hide_hold: bool,
    previous: Option<usize>,
}
impl State {
    pub(super) fn configure(&mut self, config: &BTreeMap<String, String>) {
        if config == &self.config || self.session.is_some() {
            return;
        }
        self.config.clone_from(config);
        self.setup.ports = LABELS.map(|key| config.get(key).cloned().unwrap_or_default());
        for (choice, key, count) in [
            (&mut self.setup.amp, "NAM", effects::AMPS.len()),
            (&mut self.setup.cab, "IR", effects::CABS.len()),
        ] {
            choice.file = config.get(key).cloned().unwrap_or_default();
            choice.index = if choice.file.is_empty() { 0 } else { count - 1 };
        }
    }
    pub(super) fn suspend(&mut self) {
        self.controls.stop.store(true, Relaxed);
        self.signal.monitor = false;
        self.poll();
    }
    pub(super) fn stop_for_close(&mut self) -> bool {
        self.suspend();
        self.session.is_some()
    }

    fn spawn(&mut self, scan: bool) {
        if self.session.is_some() {
            return;
        }
        self.controls = Default::default();
        self.error.clear();
        self.scanning = scan;
        self.started = false;
        self.signal.publish(&self.controls);
        if !scan {
            self.meter = Default::default();
            self.trace.clear();
            self.history.clear();
            self.freeze = false;
        }
        match Session::spawn((!scan).then(|| self.setup.clone()), self.controls.clone()) {
            Ok(session) => self.session = Some(session),
            Err(error) => self.error = error,
        }
    }
    fn poll(&mut self) {
        let Some(s) = &self.session else {
            return;
        };
        let done = s.handle.is_finished();
        for event in s.events.try_iter() {
            match event {
                Event::Ports(p) => {
                    self.ports = p;
                    if self.ports.iter().all(Vec::is_empty) {
                        self.error = "PipeWire has no visible audio ports".into();
                    }
                }
                Event::Started => self.started = true,
                Event::Take(path) => self.recording = path.map(|p| (p, Instant::now())),
                Event::Saved(path) => {
                    self.saved = path.display().to_string();
                    self.record_path.clear();
                }
                Event::Error(e) => self.error = e,
            }
        }
        if let Ok(m) = s.levels.try_recv()
            && !self.freeze
        {
            if !m.bins.is_empty() {
                self.history
                    .push_back(views::spectrum_row(&m.bins, self.setup.rate));
                if self.history.len() > 120 {
                    self.history.pop_front();
                }
            }
            self.trace.push(&m);
            self.meter = m;
        }
        if done && let Some(session) = self.session.take() {
            self.started = false;
            if !self.scanning {
                self.signal.monitor = false;
            }
            self.scanning = false;
            self.recording = None;
            if let Err(e) = session
                .handle
                .join()
                .unwrap_or_else(|_| Err("Audio worker stopped unexpectedly".into()))
            {
                self.error = e;
            }
        }
    }
    fn command(&self, cmd: Command) {
        if let Some(s) = &self.session {
            let _ = s.cmd.send(cmd);
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize) {
        self.poll();
        if self.previous != Some(index) {
            self.freeze = false;
            self.routing_open = false;
            if index == 4 && self.session.is_none() {
                self.setup.route = Route::Tone;
                self.signal.monitor = false;
            }
            self.previous = Some(index);
        }
        if self.session.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(35));
        }
        if index != 5 || self.session.is_some() {
            self.toolbar(ui, index);
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        }
        let dropped = self.controls.dropped.load(Relaxed);
        if dropped > 0 {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("{dropped} frames dropped from meters and recording"),
            );
        }
        egui::ScrollArea::vertical()
            .id_salt(("live", index))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.routing_open && matches!(index, 1..=3) {
                    self.routing(ui);
                    ui.add_space(10.);
                }
                match index {
                    1 => self.tuner(ui),
                    2 => self.spectrum(ui),
                    3 => self.stereo(ui),
                    4 => self.generator(ui),
                    5 => self.music.show(ui, self.setup.rate),
                    _ => self.rig(ui),
                }
            });
        self.signal.publish(&self.controls);
    }
    fn transport(&mut self, ui: &mut Ui, index: usize) {
        let idle = self.session.is_none();
        let locked = index == 4 && idle;
        if idle && !locked {
            ui.label("Source");
            egui::ComboBox::from_id_salt("source")
                .selected_text(self.setup.route.name())
                .width(145.)
                .show_ui(ui, |ui| {
                    for src in ROUTES {
                        if ui
                            .selectable_value(&mut self.setup.route, src, src.name())
                            .changed()
                        {
                            self.signal.monitor = false;
                        }
                    }
                });
        } else {
            ui.strong(self.setup.route.name());
        }
        if !idle {
            if ui.button("Stop").clicked() {
                self.suspend();
            }
            if !self.started {
                ui.spinner();
                ui.label(if self.scanning {
                    "Scanning…"
                } else {
                    "Opening…"
                });
            } else {
                ui.label(format!("{} Hz", self.setup.rate));
            }
            return;
        }
        let issue = self.setup.targets().err();
        if matches!(index, 1..=3) {
            ui.toggle_value(&mut self.routing_open, "Routing");
        }
        let start = ui.add_enabled(
            issue.is_none(),
            egui::Button::new(RichText::new("Start").strong()),
        );
        if let Some(detail) = issue {
            let short = detail.replace(
                "on Live rig",
                if self.routing_open || matches!(index, 0 | 4) {
                    "below"
                } else {
                    "in Routing"
                },
            );
            ui.label(short);
        } else if start.clicked() {
            self.routing_open = false;
            self.spawn(false);
        }
    }
    fn toolbar(&mut self, ui: &mut Ui, index: usize) {
        ui.horizontal_wrapped(|ui| {
            self.transport(ui, index);
            if self.setup.monitors() {
                ui.separator();
                ui.checkbox(&mut self.signal.monitor, "Monitor");
                ui.add(egui::Slider::new(&mut self.signal.level, -60.0..=0.).suffix(" dB"));
            }
            if let Some((_, start)) = &self.recording {
                ui.colored_label(
                    Color32::LIGHT_RED,
                    format!("REC  {:.1} s", start.elapsed().as_secs_f32()),
                );
                if ui.button("Finish WAV").clicked() {
                    self.command(Command::Finish);
                }
            }
            if self.started && matches!(index, 1..=3) {
                ui.toggle_value(&mut self.freeze, "Freeze");
                if ui.button("Reset").clicked() {
                    self.command(Command::Reset);
                    self.history.clear();
                    self.trace.clear();
                    self.freeze = false;
                }
            }
        });
        ui.separator();
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.controls.stop.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_roles_resolve_to_distinct_pedal_channels_and_muted_monitors() {
        let mut state = State::default();
        let cfg = LABELS
            .into_iter()
            .map(|s| (s.to_owned(), format!("interface:{s}")))
            .collect();
        state.configure(&cfg);
        state.setup.route = Route::Pedals;
        let targets = state.setup.targets().unwrap();
        assert_eq!(
            targets,
            [3, 4, 2, 5, 6, 7].map(|i| state.setup.ports[i].clone())
        );
        assert!(!state.signal.monitor);
        state.setup.ports[7] = state.setup.ports[5].clone();
        assert!(state.setup.targets().is_err());
    }
    #[test]
    fn microphone_analysis_needs_no_monitor_or_right_input() {
        let mut setup = Setup::default();
        setup.ports[0] = "Card:input 1".to_owned();
        assert!(setup.targets().is_ok());
        setup.route = Route::Pair;
        assert!(setup.targets().is_err());
    }
}
