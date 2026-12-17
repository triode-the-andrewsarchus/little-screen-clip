//! Live tools share a single explicitly started rig across views.
mod backend;
mod calibration;
pub(super) mod capture;
mod compressor;
// Without libpipewire-0.3-dev, backend::stub::Graph drops Engine without invoking
// Engine::process, leaving real-time DSP and feedback internals unused outside tests.
#[cfg_attr(not(live_pipewire), allow(dead_code))]
mod effects;
#[cfg_attr(not(live_pipewire), allow(dead_code))]
mod engine;
mod meter;
mod music;
mod session;
mod settings;
mod views;

use super::view::{number_size, value_slider};
use effects::Choice;
use egui::{Color32, RichText, Ui};
use engine::Controls;
use session::{Command, Event, Session};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

pub(super) const DRUMS: usize = 7;
pub(super) const TABS: &[&str] = &[
    "Live rig",
    "Tuner",
    "Spectrum",
    "Stereo & loudness",
    "Generator",
    "Music & tempo",
    "Fretboard",
    "Drums",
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
const ROUTES: [Route; 3] = [Route::Mic, Route::Instrument, Route::Tone];
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    Mic,
    Instrument,
    Tone,
}
impl Route {
    fn name(self) -> &'static str {
        match self {
            Self::Mic => "Microphones",
            Self::Instrument => "Instrument",
            Self::Tone => "Generator",
        }
    }
    fn instrument(self) -> bool {
        self == Self::Instrument
    }
    // (UI channel, PipeWire graph port)
    fn mapping(self) -> &'static [(usize, usize)] {
        match self {
            Self::Mic => &[(0, 0), (1, 1)],
            Self::Instrument => &[(2, 2), (7, 5), (3, 0), (4, 1)],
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
    fn assigned(&self, channel: usize) -> bool {
        !self.ports[channel].trim().is_empty()
    }
    fn monitors(&self) -> bool {
        self.assigned(5) && self.assigned(6)
    }
    fn stereo_mics(&self) -> bool {
        self.assigned(0) && self.assigned(1)
    }
    fn any_hardware_port(&self) -> bool {
        [3, 4, 7].into_iter().any(|i| self.assigned(i))
    }
    /// A running graph accepts live bypass changes only with a wired loop.
    fn hardware_fx(&self) -> bool {
        self.route.instrument() && self.assigned(7) && (self.assigned(3) || self.assigned(4))
    }
    fn targets(&self) -> Result<[String; 6], String> {
        self.targets_for(false)
    }
    fn validate_ports(&self, bypass: bool) -> Result<(), String> {
        match self.route {
            Route::Mic if !self.assigned(0) && !self.assigned(1) => {
                return Err("Choose at least one microphone input".into());
            }
            Route::Instrument if !self.assigned(2) => {
                return Err("Choose the instrument input".into());
            }
            Route::Instrument if !bypass && !self.hardware_fx() && self.any_hardware_port() => {
                return Err(
                    "Choose a pedal send and at least one return, or bypass hardware FX".into(),
                );
            }
            _ => {}
        }
        if !self.monitors() && (self.route == Route::Tone || self.assigned(5) || self.assigned(6)) {
            return Err("Choose both monitor outputs".into());
        }
        Ok(())
    }
    fn targets_for(&self, bypass: bool) -> Result<[String; 6], String> {
        self.validate_ports(bypass)?;
        if self.route.instrument() {
            self.amp.validate(self.rate, effects::AMPS)?;
            self.cab.validate(self.rate, effects::CABS)?;
        }
        let mut targets: [String; 6] = Default::default();
        for &(channel, target) in self.route.mapping().iter().chain(&[(5, 3), (6, 4)]) {
            // Incomplete bypassed loops must never activate a send or read a return.
            if matches!(channel, 3 | 4 | 7) && !self.hardware_fx() {
                continue;
            }
            let port = self.ports[channel].trim();
            if port.is_empty() {
                continue;
            }
            if targets.iter().any(|target| target == port) {
                return Err(format!("Choose a separate port for {}", LABELS[channel]));
            }
            targets[target] = port.into();
        }
        Ok(targets)
    }
}

struct Signal {
    mic: [f32; 2],
    instrument: f32,
    returns: [f32; 2],
    returns_linked: bool,
    comp: compressor::Settings,
    amp_in: f32,
    amp_out: f32,
    eq: [f32; 3],
    cab_out: f32,
    cab_mix: f32,
    master: f32,
    fx_bypass: bool,
    amp_bypass: bool,
    cab_bypass: bool,
    level: f32,
    send: f32,
    matching: bool,
    monitor: bool,
    wave: usize,
    noise: engine::noise::Noise,
    start: f32,
    end: f32,
    seconds: f32,
}
impl Default for Signal {
    fn default() -> Self {
        Self {
            mic: [0.; 2],
            instrument: 0.,
            returns: [0.; 2],
            returns_linked: true,
            comp: Default::default(),
            amp_in: 0.,
            amp_out: 0.,
            eq: [0.; 3],
            cab_out: 0.,
            cab_mix: 1.,
            master: 0.,
            fx_bypass: false,
            amp_bypass: false,
            cab_bypass: false,
            level: -24.,
            send: -12.,
            matching: false,
            monitor: false,
            wave: 0,
            noise: Default::default(),
            start: 440.,
            end: 18000.,
            seconds: 10.,
        }
    }
}
impl Signal {
    fn oscillator(&self) -> u32 {
        if self.wave == engine::NOISE {
            engine::NOISE as u32 + self.noise.color as u32
        } else {
            self.wave as u32
        }
    }
    fn publish(&self, c: &Controls) {
        c.publish_mix(self);
        c.matching.store(self.matching, Relaxed);
        c.noise.publish(self.noise);
        c.wave.store(self.oscillator(), Relaxed);
        for (slot, x) in [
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
    routing_save: settings::Writer<BTreeMap<String, String>>,
    last_saved: Option<BTreeMap<String, String>>,
    setup: Setup,
    signal: Signal,
    calibration: calibration::Pass,
    ports: backend::Ports,
    controls: Arc<Controls>,
    session: Option<Session>,
    scanning: bool,
    started: bool,
    meter: meter::Meter,
    analysis: meter::Analysis,
    trace: views::tuner::Trace,
    record_path: String,
    recording: Option<(String, Instant)>,
    saved: String,
    error: String,
    music: music::Music,
    neck: views::fretboard::Fretboard,
    drums: views::drums::Drums,
    texture: Option<egui::TextureHandle>,
    history: VecDeque<(f32, Vec<f32>)>,
    freeze: bool,
    routing_open: bool,
    scope_open: bool,
    hide_hold: bool,
    previous: Option<usize>,
    last_input: Option<Route>,
}
impl State {
    pub(super) fn drum_recording(&mut self, path: Option<std::path::PathBuf>, hovered: bool) {
        self.drums.recording_drop(path, hovered);
    }

    pub(super) fn configure(
        &mut self,
        config: &little_clip_core::config::WorkbenchConfig,
        index: usize,
    ) {
        if index == 6 {
            self.neck.configure(config, &mut self.music);
        }
        self.configure_routing(&config.live_audio);
    }
    fn configure_routing(&mut self, config: &BTreeMap<String, String>) {
        if config == &self.config || self.session.is_some() {
            return;
        }
        self.config.clone_from(config);
        self.setup.ports = LABELS.map(|key| config.get(key).cloned().unwrap_or_default());
        self.setup.rate = config
            .get("RATE")
            .and_then(|v| v.parse().ok())
            .filter(|v| matches!(v, 44100 | 48000 | 88200 | 96000))
            .unwrap_or(48000);
        let old_cab = self.setup.cab.index;
        for (choice, key, labels) in [
            (&mut self.setup.amp, "NAM", effects::AMPS),
            (&mut self.setup.cab, "IR", effects::CABS),
        ] {
            choice.file = config.get(key).cloned().unwrap_or_default();
            choice.index = if choice.file.is_empty() {
                config
                    .get(&format!("{key}_PRESET"))
                    .and_then(|name| {
                        labels[..labels.len() - 1]
                            .iter()
                            .position(|v| v.label == name)
                    })
                    .unwrap_or_default()
            } else {
                labels.len() - 1
            };
        }
        if old_cab != self.setup.cab.index {
            self.signal.cab_out = effects::cabinet_trim(self.setup.cab.index);
        }
    }
    pub(super) fn suspend(&mut self) {
        self.neck.stop_preview();
        self.drums.stop();
        self.controls.stop.store(true, Relaxed);
        self.calibration = Default::default();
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
        self.calibration = Default::default();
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
            Ok(session) => {
                self.session = Some(session);
                self.command(Command::Analysis(self.analysis));
            }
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
                Event::Measured(start, result)
                    if self.controls.feedback_hz.load(Relaxed) == 0 && !done =>
                {
                    self.calibration.apply(start, result, &mut self.signal)
                }
                Event::Measured(..) => {}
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
            && m.analysis == self.analysis
        {
            if !m.waterfall.is_empty() {
                self.history.push_back((
                    m.seconds,
                    views::spectrum_row(&m.waterfall, self.setup.rate),
                ));
                if self.history.len() > views::SPECTRUM_ROWS {
                    self.history.pop_front();
                }
            }
            self.trace.push(&m);
            self.meter = m;
        }
        if done && let Some(session) = self.session.take() {
            self.started = false;
            self.controls.feedback_hz.store(0, Relaxed);
            self.calibration = Default::default();
            if !self.scanning {
                self.signal.monitor = false;
                self.meter = Default::default();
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
            self.neck.stop_preview();
            self.drums.stop();
            self.freeze = false;
            self.routing_open = false;
            if self.session.is_none() {
                if index == 4 {
                    self.select_source(Route::Tone);
                } else if index == 0 && self.setup.route == Route::Tone {
                    self.select_source(self.last_input.unwrap_or(Route::Mic));
                }
            }
            self.previous = Some(index);
        }
        if self.session.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(35));
        }
        if index < 5 || self.session.is_some() {
            self.toolbar(ui, index);
        }
        self.mic_status(ui);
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
                    6 => self.neck.show(ui, &mut self.music),
                    DRUMS => self.drums.show(ui, &self.setup, self.music.reference_hz),
                    _ => self.rig(ui),
                }
            });
        self.signal.publish(&self.controls);
    }
    fn select_source(&mut self, route: Route) {
        if self.setup.route == route {
            return;
        }
        if self.setup.route != Route::Tone {
            self.last_input = Some(self.setup.route);
        }
        self.setup.route = route;
        self.calibration = Default::default();
        self.signal.monitor = false;
        self.meter = Default::default();
        self.trace.clear();
        self.history.clear();
        self.error.clear();
    }

    fn source_buttons(&mut self, ui: &mut Ui, index: usize) {
        for source in ROUTES {
            if index == 0 && source == Route::Tone && self.setup.route != Route::Tone {
                continue;
            }
            if ui
                .add_enabled(
                    self.session.is_none(),
                    egui::Button::selectable(self.setup.route == source, source.name()),
                )
                .on_disabled_hover_text("Stop before switching inputs")
                .clicked()
            {
                self.select_source(source);
            }
        }
        ui.separator();
        if index == 0 {
            self.port_controls(ui);
            ui.separator();
        }
    }
    fn transport(&mut self, ui: &mut Ui, index: usize) {
        let idle = self.session.is_none();
        if index == 0 || (idle && index != 4) {
            self.source_buttons(ui, index);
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
            } else if index != 0 {
                ui.label(format!("{} Hz", self.setup.rate));
            }
            return;
        }
        let issue = self.setup.targets_for(self.signal.fx_bypass).err();
        if matches!(index, 1..=3) {
            ui.toggle_value(&mut self.routing_open, "Routing");
        }
        let start = super::view::primary(ui, "Start", issue.is_none());
        if let Some(detail) = issue {
            ui.weak(detail);
        } else if start {
            self.routing_open = false;
            self.spawn(false);
        }
    }
    fn toolbar(&mut self, ui: &mut Ui, index: usize) {
        ui.horizontal_wrapped(|ui| {
            self.transport(ui, index);
            if index != 0 && self.setup.monitors() {
                ui.separator();
                ui.add_enabled(self.controls.feedback_hz.load(Relaxed)==0,egui::Checkbox::new(&mut self.signal.monitor, "Monitor"))
                    .on_hover_text(
                        "Listen through the stereo outputs. Recording and the hardware send stay independent.",
                    );
                value_slider(ui, "−88.8 dB", &mut self.signal.level, -24., |val| egui::Slider::new(val, -60.0..=0.).suffix(" dB"))
                    .on_hover_text("Monitor level in dB");
            }
            if index != 0 && let Some((_, start)) = &self.recording {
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
    fn mixer_harness(rig: State) -> egui_kittest::Harness<'static, State> {
        egui_kittest::Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([1177., 640.])
            .build_ui_state(|ui, state| state.show(ui, 0), rig)
    }
    #[test]
    fn the_rig_derives_mic_and_loop_layouts_from_the_patch_and_keeps_ports_on_bypass() {
        use egui_kittest::kittest::Queryable;
        let mut rig = State::default();
        rig.setup.ports = LABELS.map(|label| format!("Interface:{label}"));
        rig.setup.ports[0].clear();
        rig.setup.amp.index = 1;
        rig.setup.cab.index = 1;
        let mut h = mixer_harness(rig);
        h.get_by_label("Mono  ·  Mic 2 to both channels");
        assert_eq!(h.get_all_by_role(egui::Role::Slider).count(), 4);
        h.get_by_label("Instrument").click();
        h.run();
        h.get_by_label("Stereo return");
        let strips: Vec<_> = h
            .get_all_by_role(egui::Role::Slider)
            .map(|node| node.rect())
            .collect();
        assert_eq!(strips.len(), 9);
        assert!(strips.iter().all(|r| r.height() > r.width()
            && (r.top() - strips[0].top()).abs() < 1.0
            && r.right() <= 1177.));
        let before = h.state().signal.send;
        h.get_by_role_and_label(egui::Role::Slider, "Send").click();
        h.run();
        assert!(h.state().signal.send < before);
        assert_eq!(h.state().signal.instrument, 0.);
        h.get_by_label("Waveform").click();
        h.run();
        assert!(h.state().scope_open);
        h.get_by_label("Signal path").click();
        h.run();
        assert!(!h.state().scope_open);
        for name in [
            "Input gain",
            "Bass",
            "Mid",
            "Treble",
            "Output",
            "Mix",
            "Wet gain",
        ] {
            assert!(
                h.get_all_by_label(name)
                    .all(|widget| widget.rect().bottom() <= 640.)
            );
        }
        let ports = h.state().setup.ports.clone();
        h.get_by_label("Bypass FX").click();
        h.run();
        assert!(h.state().signal.fx_bypass);
        assert_eq!(h.state().setup.ports, ports);
        h.get_by_label("Direct input");
        h.get_by_label("Microphones").click();
        h.run();
        assert!(h.state().setup.route == Route::Mic);
        assert!(!h.state().signal.monitor);
    }

    #[test]
    fn stereo_link_moves_either_return_and_relink_keeps_the_balance() {
        use egui_kittest::kittest::Queryable;
        let mut rig = State::default();
        rig.setup.route = Route::Instrument;
        rig.setup.ports = LABELS.map(|label| format!("Interface:{label}"));
        let mut h = mixer_harness(rig);
        h.get_by_role_and_label(egui::Role::Slider, "Return R")
            .click();
        h.run();
        let pair = h.state().signal.returns;
        assert!(pair[0] < 0.);
        assert_eq!(pair[0], pair[1]);
        h.get_by_label("Link L/R").click();
        h.run();
        h.state_mut().signal.returns[0] = 0.;
        h.get_by_role_and_label(egui::Role::Slider, "Return L")
            .click();
        h.run();
        assert_eq!(h.state().signal.returns[1], pair[1]);
        h.state_mut().signal.returns = [-6., -3.];
        h.get_by_label("Link L/R").click();
        h.run();
        assert_eq!(h.state().signal.returns, [-6., -3.]);
        h.get_by_role_and_label(egui::Role::Slider, "Return L")
            .click();
        h.run();
        let [l, r] = h.state().signal.returns;
        assert!(l < -6.);
        assert!((r - l - 3.).abs() < 0.001);
        assert_eq!(h.state().signal.send, -12.);
    }
    #[test]
    fn config_roles_resolve_to_distinct_pedal_channels_and_muted_monitors() {
        let mut state = State::default();
        let cfg = LABELS
            .into_iter()
            .map(|s| (s.to_owned(), format!("interface:{s}")))
            .collect();
        state.configure_routing(&cfg);
        state.setup.route = Route::Instrument;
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
        assert!(!setup.stereo_mics());
        setup.ports.swap(0, 1);
        assert_eq!(setup.targets().unwrap()[1], "Card:input 1");
        setup.ports[0] = "Card:input 2".into();
        assert!(setup.stereo_mics());
        setup.ports[5] = "Card:out 1".into();
        assert!(setup.targets().is_err());
    }
    #[test]
    fn incomplete_pedal_loop_requires_bypass_and_does_not_link_or_send() {
        let mut setup = Setup {
            route: Route::Instrument,
            ..Default::default()
        };
        assert!(setup.targets_for(true).is_err());
        setup.ports[2] = "DI".into();
        assert!(setup.targets().is_ok());
        for port in [7, 3, 4] {
            setup.ports[port] = "partial".into();
            assert!(setup.targets().is_err());
            assert!(!setup.hardware_fx());
            assert_eq!(setup.targets_for(true).unwrap(), ["", "", "DI", "", "", ""]);
            setup.ports[port].clear();
        }
        setup.ports[7] = "send".into();
        setup.ports[4] = "mono".into();
        assert!(setup.hardware_fx());
        assert_eq!(setup.targets().unwrap(), ["", "mono", "DI", "", "", "send"]);
        assert_eq!(setup.targets_for(true), setup.targets());
    }
    #[test]
    fn rig_checks_model_requirements_before_connecting_instrument_ports() {
        let mut setup = Setup {
            route: Route::Instrument,
            rate: 44100,
            ..Default::default()
        };
        setup.ports[2] = "guitar".into();
        assert!(setup.targets().is_ok());
        setup.cab.index = 1;
        assert!(setup.targets().unwrap_err().contains("48"));
        setup.rate = 48000;
        assert!(setup.targets().is_ok());
        setup.amp.index = effects::AMPS.len() - 1;
        assert!(setup.targets().unwrap_err().contains("NAM"));
        setup.route = Route::Mic;
        setup.ports[0] = "vocal".into();
        assert!(setup.targets().is_ok());
    }

    #[test]
    fn generator_requires_distinct_monitors_and_ignores_the_input_patch() {
        let mut setup = Setup {
            route: Route::Tone,
            ..Default::default()
        };
        setup.ports[0] = "out".into();
        assert!(setup.targets().is_err());
        setup.ports[5] = "out".into();
        assert!(setup.targets().is_err());
        setup.ports[6] = " out ".into();
        assert!(setup.targets().is_err());
        setup.ports[6] = "R".into();
        assert_eq!(setup.targets().unwrap(), ["", "", "", "out", "R", ""]);
    }
}
