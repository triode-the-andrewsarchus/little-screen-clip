//! Receive-only HackRF front end. No RF amplifier or antenna bias.
mod dsp;
mod plot;

use super::stream::Feed;
use dsp::{BLOCK, Decoder, Frame, IF, Mode, RATE};
use egui::{DragValue, Slider, Ui};
use little_clip_core::process::CommandRequest;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq)]
struct Tuning {
    mhz: f64,
    lna: u32,
    vga: u32,
    mode: Mode,
}
impl Tuning {
    fn offset(self) -> i32 {
        if self.mhz < 1.24 { -IF } else { IF }
    }
    fn center(self) -> f64 {
        self.mhz - self.offset() as f64 / 1e6
    }
    fn request(self) -> CommandRequest {
        CommandRequest::new("hackrf_transfer").args([
            "-r",
            "-",
            "-f",
            &format!("{:.0}", self.center() * 1e6),
            "-s",
            &RATE.to_string(),
            "-b",
            "8000000",
            "-l",
            &self.lna.to_string(),
            "-g",
            &self.vga.to_string(),
            "-a",
            "0",
            "-p",
            "0",
        ])
    }
}

pub(in crate::tools) struct Receiver {
    tuning: Tuning,
    device: Arc<std::sync::Mutex<()>>,
    feed: Option<Feed<Frame>>,
    monitor: Option<std::sync::mpsc::Sender<Option<rtrb::Producer<f32>>>>,
    pending: Option<Instant>,
    plot: plot::Plot,
    span: f64,
    level: f32,
    error: String,
    controls: Arc<AtomicU32>,
    volume: u32,
    gate: i32,
    listen: bool,
}

impl Default for Receiver {
    fn default() -> Self {
        Self {
            tuning: Tuning {
                mhz: 99.5,
                lna: 16,
                vga: 20,
                mode: Mode::Wfm,
            },
            feed: None,
            device: Default::default(),
            monitor: None,
            pending: None,
            plot: Default::default(),
            span: 8.,
            level: -120.,
            error: String::new(),
            controls: Default::default(),
            volume: 20,
            gate: -100,
            listen: false,
        }
    }
}

impl Receiver {
    pub fn stop(&mut self) {
        self.feed = None;
        self.pending = None;
        self.listen = false;
        self.monitor = None;
    }
    fn update_monitor(&mut self) {
        let Some(monitor) = &self.monitor else { return };
        let producer = self
            .listen
            .then(|| {
                let (producer, frames) = rtrb::RingBuffer::new(5760);
                clip_studios::connect_shared_audio_source(Output(frames, false))?;
                Some(producer)
            })
            .flatten();
        if self.listen && producer.is_none() {
            self.error = "Audio output unavailable. Spectrum still active.".into();
            self.listen = false;
        }
        let _ = monitor.send(producer);
    }
    fn start(&mut self, ui: &Ui) {
        self.error.clear();
        self.plot = Default::default();
        let t = self.tuning;
        let mut decoder = Decoder::new(t.mode, t.offset());
        let controls = self.controls.clone();
        let (monitor, changes) = std::sync::mpsc::channel();
        self.monitor = Some(monitor);
        self.update_monitor();
        let mut sender = None;
        let mut gain = 0.;
        self.feed = Some(Feed::start(
            ui.ctx(),
            t.request(),
            self.device.clone(),
            2 * BLOCK,
            move |data| {
                for next in changes.try_iter() {
                    sender = next;
                    gain = 0.;
                }
                let setting = controls.load(Ordering::Relaxed);
                let vol = (setting & 255) as f32 / 100.;
                let gate = (setting >> 8) as f32 - 100.;
                decoder.decode(data, |sample, db| {
                    if let Some(sender) = &mut sender {
                        let target = if db >= gate { vol } else { 0. };
                        gain += (target - gain) * 0.01;
                        let _ = sender.push(sample * gain);
                    }
                })
            },
        ));
    }
    fn poll(&mut self, ui: &Ui) {
        if let Some(at) = self.pending {
            if at <= Instant::now() {
                self.pending = None;
                self.start(ui);
            } else {
                ui.ctx()
                    .request_repaint_after(at.saturating_duration_since(Instant::now()));
            }
        }
        match self.feed.as_ref().and_then(Feed::take) {
            Some(Ok(frame)) => {
                self.level = frame.level;
                self.plot.push(ui, &frame, self.tuning.offset(), self.span);
            }
            Some(Err(e)) => {
                self.stop();
                self.error = format!("HackRF · {e}  Requires hackrf_transfer.");
            }
            None => {}
        }
    }
    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let running = self.feed.is_some() || self.pending.is_some();
            if ui
                .button(if running { "Stop RX" } else { "Start RX" })
                .clicked()
            {
                if running {
                    self.stop();
                } else {
                    self.pending = Some(Instant::now());
                }
            }
            ui.add(
                DragValue::new(&mut self.tuning.mhz)
                    .speed(0.001)
                    .fixed_decimals(6)
                    .range(1.0..=6000.)
                    .suffix(" MHz"),
            );
            let step = match self.tuning.mode {
                Mode::Wfm => 0.1,
                Mode::Nfm => 0.0125,
                Mode::Am => 0.01,
                _ => 0.0001,
            };
            for (label, delta) in [("−", -step), ("+", step)] {
                if ui.button(label).clicked() {
                    self.tuning.mhz = (self.tuning.mhz + delta).clamp(1., 6000.);
                }
            }
            ui.separator();
            for m in Mode::ALL {
                ui.selectable_value(&mut self.tuning.mode, m, m.label());
            }
            ui.separator();
            ui.checkbox(&mut self.listen, "Listen");
            ui.add_enabled(
                self.listen,
                Slider::new(&mut self.volume, 0..=100).suffix("%"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for (title, value, max, step) in [
                ("LNA", &mut self.tuning.lna, 40, 8.),
                ("VGA", &mut self.tuning.vga, 62, 2.),
            ] {
                ui.label(title);
                ui.add(Slider::new(value, 0..=max).step_by(step).suffix(" dB"));
                *value = (*value / (step as u32)) * step as u32;
            }
            ui.label("Squelch");
            ui.add(Slider::new(&mut self.gate, -100..=0).suffix(" dBFS"));
            ui.separator();
            ui.label("Span (MHz)");
            for s in [0.25, 1., 4., 8.] {
                ui.selectable_value(&mut self.span, s, s.to_string());
            }
        });
        self.controls.store(
            ((self.gate + 100) as u32) << 8 | self.volume,
            Ordering::Relaxed,
        );
    }
    pub fn show(&mut self, ui: &mut Ui) {
        self.poll(ui);
        let old = (self.tuning, self.listen, self.span);
        ui.scope(|ui| {
            if ui.available_width() < 1040. {
                ui.spacing_mut().slider_width = 70.;
                ui.spacing_mut().item_spacing.x = 4.;
            }
            self.toolbar(ui);
        });
        ui.separator();
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.error);
        }
        ui.horizontal_wrapped(|ui| {
            if self.pending.is_some() || self.feed.is_some() && !self.plot.ready() {
                ui.spinner();
                ui.label("Tuning…");
            } else if self.feed.is_some() {
                ui.monospace(format!("{:.1} dBFS  ·  channel", self.level));
            } else {
                ui.label("Receiver stopped");
            }
            ui.weak("Click the spectrum to tune   ·   9.6 MS/s   ·   8,192 bins   ·   mono");
        });
        self.plot.show(ui, &mut self.tuning, self.span);
        if old.0 != self.tuning || old.2 != self.span {
            self.plot = Default::default();
        }
        if old.0 != self.tuning && (self.feed.is_some() || self.pending.is_some()) {
            self.feed = None;
            self.monitor = None;
            self.pending = Some(Instant::now() + Duration::from_millis(240));
            ui.ctx().request_repaint();
        } else if old.1 != self.listen {
            self.update_monitor();
        }
    }
}

struct Output(rtrb::Consumer<f32>, bool);
impl Iterator for Output {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.0.is_abandoned() {
            return None;
        }
        if !self.1 && self.0.slots() < 2400 {
            return Some(0.);
        }
        let sample = self.0.pop().ok();
        self.1 = sample.is_some();
        Some(sample.unwrap_or(0.))
    }
}
impl rodio::Source for Output {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(1).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        rodio::SampleRate::new(48000).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}
