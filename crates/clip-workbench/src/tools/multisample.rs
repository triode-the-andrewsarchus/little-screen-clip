//! Independent, receive-only sample capture. A MIDI note belongs to one worker and
//! is released on all exits. A take replaces its predecessor only after analysis.
mod analysis;
mod editor;
mod export;
mod keymap;
mod panel;
mod record;
mod wave;
use super::view::{number_size, value_slider};
use super::{BackgroundJobs, Task, Ui};
use egui::{Color32, DragValue, RichText, TextEdit, util::undoer::Undoer};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
type Zone = (u8, u8);
type Audio = Arc<[[f32; 2]]>;
const TEAL: Color32 = Color32::from_rgb(70, 199, 180);
const AMBER: Color32 = Color32::from_rgb(247, 173, 73);
#[derive(Clone)]
struct Take {
    key: u8,
    velocity: u8,
    rate: u32,
    audio: Audio,
    start: usize,
    end: usize,
    sustain: Option<(usize, usize)>,
}
impl Take {
    fn valid(&self) -> bool {
        self.start + 1 < self.end
            && self.end <= self.audio.len()
            && self
                .sustain
                .is_none_or(|(a, b)| self.start <= a && a + 1 < b && b <= self.end)
    }
}
#[derive(Clone, Copy, PartialEq)]
struct Markers {
    start: usize,
    end: usize,
    sustain: Option<(usize, usize)>,
    crossfade: usize,
}
struct Sample {
    dirty: bool,
    peaks: [Vec<f32>; 2],
    original: Audio,
    cleaned: Audio,
    peak: f32,
    take: Take,
    markers: Markers,
    undo: Undoer<Markers>,
    raw: bool,
    view: wave::View,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Manual,
    Midi,
    Test,
}
#[derive(Clone)]
struct Plan {
    mode: Mode,
    left: String,
    right: String,
    stereo: bool,
    rate: u32,
    midi_id: String,
    midi_name: String,
    channel: u8,
    low: u8,
    high: u8,
    step: u8,
    layers: String,
    hold: f32,
    tail: f32,
    quiet: u32,
    threshold: f32,
    loops: bool,
    strength: f32,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            mode: Mode::Manual,
            left: String::new(),
            right: String::new(),
            stereo: false,
            rate: 48000,
            midi_id: String::new(),
            midi_name: String::new(),
            channel: 1,
            low: 48,
            high: 72,
            step: 3,
            layers: "96".into(),
            hold: 3.,
            tail: 2.,
            quiet: 450,
            threshold: -45.,
            loops: true,
            strength: 0.65,
        }
    }
}
impl Plan {
    fn layers(&self) -> Result<Vec<u8>, String> {
        let mut velocities = self
            .layers
            .split([',', ' '])
            .filter(|v| !v.is_empty())
            .map(str::parse::<u8>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| "Use comma-separated velocities")?;
        velocities.sort_unstable();
        velocities.dedup();
        if velocities.is_empty()
            || velocities.len() > 16
            || velocities.iter().any(|&v| !(1..=127).contains(&v))
        {
            return Err("Enter up to 16 velocities in 1–127".into());
        }
        velocities.reverse();
        Ok(velocities)
    }
    fn zones(&self) -> Result<Vec<Zone>, String> {
        if self.low > self.high {
            return Err("Low key must be at or below high key".into());
        }
        let mut zones = Vec::new();
        for v in self.layers()? {
            zones.extend(
                (self.low..=self.high)
                    .step_by(self.step as usize)
                    .map(|key| (key, v)),
            );
        }
        Ok(zones)
    }
    fn source(&self) -> (String, String, u32, bool) {
        (
            self.left.clone(),
            if self.stereo {
                self.right.clone()
            } else {
                String::new()
            },
            self.rate,
            self.mode == Mode::Test,
        )
    }
}
use super::keyboard::note;
enum ResultData {
    Ports(record::Ports),
    Noise(Audio),
    Sample(Box<Sample>),
    Saved(String),
}
type Response = Result<ResultData, String>;
#[derive(Default)]
pub(super) struct State {
    plan: Plan,
    ports: record::Ports,
    configured: bool,
    confirm_close: bool,
    confirm_clear: bool,
    noise: Audio,
    training: bool,
    chosen: Option<Zone>,
    queue: VecDeque<Zone>,
    samples: BTreeMap<Zone, Box<Sample>>,
    backup: Option<Box<Sample>>,
    job: Option<Task<Response>>,
    writing: bool,
    export_open: bool,
    cancelled: bool,
    progress: Arc<record::Progress>,
    message: String,
    error: String,
    name: String,
    path: String,
    format: usize,
    player: Option<rodio::Player>,
}
impl State {
    pub(super) fn defer_close(&mut self) -> bool {
        self.confirm_close = self.samples.values().any(|s| s.dirty);
        self.confirm_close
    }
    pub(super) fn close_bar(&mut self, root: &mut Ui) {
        if !self.confirm_close {
            return;
        }
        egui::Panel::bottom("unsaved_sampler").show(root, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Unsaved takes in Audio → Multisampler");
                if ui.button("Keep open").clicked() {
                    self.confirm_close = false;
                }
                if ui
                    .add_enabled(!self.busy(), egui::Button::new("Discard and close"))
                    .clicked()
                {
                    self.confirm_close = false;
                    for s in self.samples.values_mut() {
                        s.dirty = false;
                    }
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
    pub(super) fn suspend(&mut self) {
        self.player = None;
        self.queue.clear();
        if !self.writing && self.job.is_some() {
            self.stop();
        }
    }
    fn stop(&mut self) {
        self.queue.clear();
        if let Some(task) = &self.job {
            task.token.store(true, Relaxed);
            self.cancelled = true;
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.job.is_some()
    }
    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        let Some(task) = self.job.as_ref() else {
            return;
        };
        ctx.request_repaint_after(Duration::from_millis(32));
        let Some(result) = task.poll() else { return };
        self.job = None;
        self.writing = false;
        if std::mem::take(&mut self.cancelled) {
            self.message = "Stopped · completed takes retained".into();
            return;
        }
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Err(e) => {
                self.error = e;
                self.queue.clear();
                self.message.clear();
            }
            Ok(ResultData::Ports(ports)) => {
                self.message = ports.warning.clone();
                self.ports = ports;
            }
            Ok(ResultData::Saved(s)) => {
                self.message = s;
                self.export_open = false;
                for k in self.plan.zones().unwrap_or_default() {
                    if let Some(sample) = self.samples.get_mut(&k) {
                        sample.dirty = false;
                    }
                }
                self.confirm_close = self.confirm_close && self.samples.values().any(|s| s.dirty);
            }
            Ok(ResultData::Noise(audio)) => {
                self.noise = audio;
                self.message = "Room tone learned".into();
                self.next();
            }
            Ok(ResultData::Sample(sample)) => {
                let zone = (sample.take.key, sample.take.velocity);
                self.chosen = Some(zone);
                let clipped = sample.peak >= 0.9999;
                if let Some(old) = self.samples.insert(zone, sample) {
                    self.backup = Some(old);
                }
                self.message.clear();
                if clipped {
                    self.error =
                        "Clipping detected. Reduce input gain and retake this note.".into();
                    self.queue.clear();
                } else {
                    self.next();
                }
            }
        }
    }
    fn start(&mut self, work: impl FnOnce(&AtomicBool) -> Response + Send + 'static) {
        self.error.clear();
        self.confirm_clear = false;
        self.player = None;
        self.job = Some(Task::start_unbounded(BackgroundJobs::global(), work));
    }
    fn next(&mut self) {
        let Some(zone) = self.queue.pop_front() else {
            return;
        };
        self.chosen = Some(zone);
        self.capture(Some(zone));
    }
    fn capture(&mut self, zone: Option<Zone>) {
        let plan = self.plan.clone();
        let noise = self.noise.clone();
        self.progress = Arc::default();
        let progress = self.progress.clone();
        self.message = zone.map_or_else(
            || "Record two seconds of room tone · stay silent".into(),
            |(k, v)| {
                format!(
                    "{} {} · velocity {v}",
                    if plan.mode == Mode::Manual {
                        "Get ready for"
                    } else {
                        "Recording"
                    },
                    note(k)
                )
            },
        );
        self.start(move |cancel| {
            let audio = record::record(&plan, zone, &noise, cancel, &progress)?;
            progress.phase.store(4, Relaxed);
            if let Some(zone) = zone {
                record::process(&plan, zone, audio, noise).map(|s| ResultData::Sample(Box::new(s)))
            } else {
                Ok(ResultData::Noise(audio))
            }
        });
    }
    fn begin(&mut self, zones: Vec<Zone>) {
        let p = &self.plan;
        if let Some(hint) = p.missing_input() {
            self.error = hint.into();
            return;
        }
        let frames = self
            .samples
            .values()
            .map(|s| s.original.len())
            .sum::<usize>();
        if frames + zones.len() * ((p.hold + p.tail + 0.5) * p.rate as f32) as usize
            > 32 * 1024 * 1024
        {
            self.error = "Capture would exceed the 512 MiB sample budget. Shorten takes or narrow the range.".into();
            return;
        }
        self.queue = zones.into();
        if self.training && self.noise.is_empty() {
            self.capture(None);
        } else {
            self.next();
        }
    }
    fn save(&mut self, zones: &[Zone]) {
        let mut takes = Vec::new();
        for key in zones {
            if let Some(s) = self.samples.get(key) {
                takes.push(s.snapshot());
            }
        }
        let (path, name, format, low, high) = (
            self.path.clone(),
            self.name.clone(),
            self.format,
            self.plan.low,
            self.plan.high,
        );
        self.writing = true;
        self.message = format!("Exporting {} takes…", takes.len());
        self.start(move |cancel| {
            let takes = takes
                .into_iter()
                .map(|(t, n)| editor::blend(t, n))
                .collect::<Vec<_>>();
            export::save(
                std::path::Path::new(&path),
                &name,
                &takes,
                format,
                low,
                high,
                cancel,
            )
            .map(ResultData::Saved)
        });
    }
    fn configure(&mut self, config: &BTreeMap<String, String>) {
        if self.configured {
            return;
        }
        self.configured = true;
        self.plan.left = config.get("MIC1").cloned().unwrap_or_default();
        self.plan.right = config.get("MIC2").cloned().unwrap_or_default();
        self.name = "Instrument".into();
        self.path = std::env::var("HOME").unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trained_test_synth_exports_a_looped_pack_and_preserves_the_original() {
        let plan = Plan {
            mode: Mode::Test,
            layers: "96, 64, 96".into(),
            ..Plan::default()
        };
        let zones = plan.zones().unwrap();
        assert_eq!(zones.len(), 18);
        let cancel = AtomicBool::new(false);
        let meter = record::Progress::default();
        let noise = record::record(&plan, None, &Arc::default(), &cancel, &meter).unwrap();
        assert_eq!(noise.len(), 96000);
        let zone = zones[0];
        let raw = record::record(&plan, Some(zone), &noise, &cancel, &meter).unwrap();
        let mut s = record::process(&plan, zone, raw.clone(), noise).unwrap();
        assert!(s.take.valid() && s.take.sustain.is_some());
        assert!(!Arc::ptr_eq(&raw, &s.cleaned));
        s.markers.crossfade = 240;
        s.markers.clamp();
        let (t, n) = s.snapshot();
        let t = editor::blend(t, n);
        let dir = tempfile::tempdir().unwrap();
        export::save(dir.path(), "Test", &[t], 0, 48, 72, &cancel).unwrap();
        assert!(dir.path().join("Test/Test.sf2").is_file());
        s.raw = true;
        assert!(Arc::ptr_eq(&s.snapshot().0.audio, &raw));
        let mut state = State::default();
        state.samples.insert(zone, Box::new(s));
        assert!(state.defer_close());
        state.samples.get_mut(&zone).unwrap().dirty = false;
        assert!(!state.defer_close());
    }
}
