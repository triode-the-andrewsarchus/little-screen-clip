//! Post-master stereo takes. The callback only tags and queues frames. Trimming,
//! waveform reduction and file encoding never run on the output callback.
use super::super::stereo::{RATE, Stereo};
use super::sound::performance::{Contacts, Gesture, Replay};
use super::{AQUA, Audio, GOLD, Ui, trace_color};
use crate::tools::art::ToolExport;
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed},
    },
};

type Frame = [f32; 2];
const LIMIT: usize = 60 * RATE as usize;
const BLOCK: usize = 256;
// One minute of 1 kHz continuous pedal traffic plus pad strikes.
const MAX_EVENTS: usize = 65_536;
const FILE: &str = "drums.wav";

#[derive(Default)]
pub struct Input {
    gestures: Option<rtrb::Consumer<(u32, Gesture)>>,
    incomplete: Arc<AtomicU32>,
    request: Arc<AtomicU32>,
    receiver: Option<rtrb::Consumer<(u32, Frame)>>,
}
pub struct Tap {
    gestures: rtrb::Producer<(u32, Gesture)>,
    incomplete: Arc<AtomicU32>,
    serial: u32,
    frame: usize,
    request: Arc<AtomicU32>,
    started: u32,
    sender: rtrb::Producer<(u32, Frame)>,
}
impl Input {
    pub fn connect(&mut self) -> Tap {
        let (sender, receiver) = rtrb::RingBuffer::new(131_072);
        let (gestures, events) = rtrb::RingBuffer::new(2048);
        self.gestures = Some(events);
        self.receiver = Some(receiver);
        Tap {
            gestures,
            incomplete: self.incomplete.clone(),
            frame: 0,
            serial: 0,
            request: self.request.clone(),
            started: 0,
            sender,
        }
    }
    pub fn recording(&self) -> bool {
        self.request.load(Relaxed) != 0
    }
}
impl Tap {
    fn send_gesture(&mut self, id: u32, mut event: Gesture) {
        event.frame = self.frame;
        if self.gestures.push((id, event)).is_err() {
            self.incomplete.store(id, Relaxed);
        }
    }
    pub fn write_input(&mut self, frame: Frame, contacts: &Contacts) {
        let id = self.request.load(Relaxed);
        if id == 0 {
            return;
        }
        if id != self.serial {
            self.serial = id;
            self.frame = 0;
            self.send_gesture(id, contacts.initial);
        }
        if contacts.incomplete {
            self.incomplete.store(id, Relaxed);
        }
        // The first controller change starts the sample clock even if
        // pressure alone has not yet produced audible output.
        for &event in &contacts.events {
            self.started = id;
            self.send_gesture(id, event);
        }
        self.write_frame(id, frame);
    }
    #[cfg(test)]
    fn write(&mut self, frame: Frame) {
        self.write_frame(self.request.load(Relaxed), frame);
    }
    fn write_frame(&mut self, id: u32, frame: Frame) {
        if id == 0 {
            return;
        }
        if self.started != id {
            if frame[0].abs().max(frame[1].abs()) < 1e-6 {
                return;
            }
            self.started = id;
        }
        self.frame += 1;
        // A full queue ends this take at the gap. Never splice a later
        // measure onto the end, or cancel a newly armed take.
        if self.sender.push((id, frame)).is_err() {
            let _ = self.request.compare_exchange(id, 0, Relaxed, Relaxed);
        }
    }
}

#[derive(Default)]
struct Passage {
    gestures: Vec<Gesture>,
    incomplete: bool,
    data: Vec<Frame>,
    peaks: Vec<f32>,
}
impl Passage {
    fn push(&mut self, frame: Frame) {
        let i = self.data.len() / BLOCK;
        if i == self.peaks.len() {
            self.peaks.push(0.);
        }
        self.peaks[i] = self.peaks[i].max(frame[0].abs()).max(frame[1].abs());
        self.data.push(frame);
    }
}

struct Playback {
    data: Arc<Passage>,
    position: Arc<AtomicUsize>,
    range: Range<usize>,
}
impl Iterator for Playback {
    type Item = Frame;
    fn next(&mut self) -> Option<Frame> {
        let k = self.range.next()?;
        if Arc::strong_count(&self.position) == 1 {
            return None;
        }
        self.position.store(k + 1, Relaxed);
        Some(self.data.data[k])
    }
}
#[derive(Default)]
struct Clip {
    passage: Arc<Passage>,
    trim: Range<usize>,
}
impl Clip {
    fn wav(passage: &Passage, trim: Range<usize>, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut out = std::io::Cursor::new(Vec::with_capacity(128 + trim.len() * 8));
        let mut writer = hound::WavWriter::new(&mut out, spec).map_err(|e| e.to_string())?;
        for chunk in passage.data[trim].chunks(4096) {
            if cancel.load(Relaxed) {
                return Err("Export cancelled".into());
            }
            for &sample in chunk.iter().flatten() {
                writer.write_sample(sample).map_err(|e| e.to_string())?;
            }
        }
        writer.finalize().map_err(|e| e.to_string())?;
        Ok(out.into_inner())
    }
}
#[derive(Default)]
pub struct Takes {
    clips: [Clip; 2],
    replay_source: usize,
    side: usize,
    active: Option<Passage>,
    serial: u32,
    position: Option<Arc<AtomicUsize>>,
    notice: &'static str,
    files: ToolExport,
}
impl Takes {
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        self.files.poll(ctx);
        self.files.saving()
    }
    fn arm(&mut self, input: &Input, side: usize) {
        self.position = None;
        self.side = side;
        self.notice = "";
        self.serial = self.serial.wrapping_add(1).max(1);
        self.active = Some(Passage::default());
        input.request.store(self.serial, Relaxed);
    }
    fn drain(&mut self, input: &mut Input) {
        let (Some(buf), Some(rx)) = (&mut self.active, &mut input.receiver) else {
            return;
        };
        // The writer publishes gestures before each sample. Take the
        // audio frontier first so a concurrently arriving sample cannot
        // be retained without the events which produced it.
        let frames = rx.slots();
        if let Some(events) = &mut input.gestures {
            for _ in 0..events.slots() {
                let Ok((id, g)) = events.pop() else { break };
                if id == self.serial {
                    if buf.gestures.len() < MAX_EVENTS {
                        buf.gestures.push(g);
                    } else {
                        buf.incomplete = true;
                    }
                }
            }
        }
        buf.incomplete |= input.incomplete.load(Relaxed) == self.serial;
        for _ in 0..frames {
            let Ok((id, frame)) = rx.pop() else { break };
            if id == self.serial && buf.data.len() < LIMIT {
                buf.push(frame);
            }
        }
    }
    pub fn stop(&mut self, input: &mut Input) {
        self.position = None;
        if self.active.is_none() {
            return;
        }
        if input.request.swap(0, Relaxed) == 0 {
            self.notice = "Take cut short · capture overrun";
        }
        self.drain(input);
        if let Some(passage) = self.active.take()
            && !passage.data.is_empty()
        {
            let trim = 0..passage.data.len();
            if passage.incomplete {
                self.notice = "Performance event overflow · stereo audio only";
            }
            self.clips[self.side] = Clip {
                passage: Arc::new(passage),
                trim,
            };
        }
    }
    pub fn update(&mut self, input: &mut Input) {
        self.drain(input);
        if let Some(p) = &self.active {
            if p.data.len() == LIMIT {
                self.notice = "60 s limit reached";
            }
            if !input.recording()
                || p.data.len() == LIMIT
                || input.receiver.as_ref().is_some_and(|r| r.is_abandoned())
            {
                self.stop(input);
            }
        }
    }
}

impl Passage {
    fn waveform(
        &self,
        ui: &mut Ui,
        width_px: f32,
        height_px: f32,
        trim: &mut Range<usize>,
        playhead: Option<usize>,
        recording: bool,
    ) {
        let len = self.data.len();
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width_px.max(120.), height_px),
            egui::Sense::click_and_drag(),
        );
        let px = |x: usize| rect.left() + rect.width() * x as f32 / len.max(1) as f32;
        let index = |p: egui::Pos2| {
            ((p.x - rect.left()) / rect.width() * len as f32).clamp(0., len as f32) as usize
        };
        if !recording {
            if response.dragged()
                && let Some(from) = ui.input(|i| i.pointer.press_origin())
                && let Some(to) = response.interact_pointer_pos()
            {
                let (a, b) = (index(from), index(to));
                if a != b {
                    *trim = a.min(b)..a.max(b);
                }
            }
            if response.double_clicked() {
                *trim = 0..len;
            }
            response.on_hover_text("Drag across the waveform to trim playback and WAV export · double-click to reset trim");
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4., ui.visuals().extreme_bg_color);
        let trim_left = px(trim.start);
        let trim_right = px(trim.end);
        painter.rect_filled(
            rect.with_min_x(trim_left).with_max_x(trim_right),
            2.,
            AQUA.gamma_multiply(0.14),
        );
        let color = trace_color(ui, if recording { GOLD } else { AQUA });
        let width = rect.width() as usize;
        for i in 0..width {
            let start = i * self.peaks.len() / width;
            let end = ((i + 1) * self.peaks.len()).div_ceil(width);
            let peak = self.peaks[start..end].iter().copied().fold(0., f32::max);
            let h = (peak.sqrt() * rect.height() * 0.46).max(0.8);
            let active = trim.contains(&(i * len / width));
            painter.vline(
                rect.left() + i as f32,
                rect.center().y - h..=rect.center().y + h,
                (
                    1.,
                    if active {
                        color
                    } else {
                        ui.visuals().weak_text_color()
                    },
                ),
            );
        }
        if !recording && trim.len() < len {
            let cap_col = trace_color(ui, AQUA);
            painter.vline(trim_left, rect.y_range(), (2., cap_col));
            painter.vline(trim_right, rect.y_range(), (2., cap_col));
        }
        if let Some(i) = playhead {
            painter.vline(px(i), rect.y_range(), (2., trace_color(ui, GOLD)));
        }
        ui.monospace(format!("{:5.2} s", trim.len() as f32 / RATE as f32));
    }
}

impl Takes {
    pub fn recording_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn has_any(&self) -> bool {
        !self.clips[0].trim.is_empty() || !self.clips[1].trim.is_empty()
    }

    pub fn compact_controls(&mut self, ui: &mut Ui, audio: &mut Audio, side: usize) -> bool {
        if let Some(p) = &self.active {
            let side_tag = if self.side == 0 { "A" } else { "B" };
            let text = if p.data.is_empty() {
                format!("Cancel {side_tag}")
            } else {
                format!(
                    "Finish {side_tag} · {:.1}s",
                    p.data.len() as f32 / RATE as f32
                )
            };
            if ui
                .button(egui::RichText::new(text).color(trace_color(ui, GOLD)))
                .clicked()
            {
                self.stop(&mut audio.input);
                return true;
            }
            return false;
        }
        if audio.replay_position.is_some() {
            if ui.button("Stop hits").clicked() {
                audio.stop();
            }
            return false;
        }
        if ui
            .button("● Rec")
            .on_hover_text(
                "Record up to 60 seconds of stereo audio and strikes onto the active A/B side",
            )
            .clicked()
        {
            self.arm(&audio.input, side);
            return true;
        }
        false
    }

    pub fn drawer_ui(&mut self, ui: &mut Ui, audio: &mut Audio, side: usize, looping: &mut bool) {
        if self.side != side && self.active.is_none() {
            self.position = None;
            self.notice = "";
            self.side = side;
        }
        if self.active.is_some() {
            ui.horizontal_wrapped(|ui| {
                self.recording(ui, &mut audio.input);
            });
            return;
        }
        let side_label = if side == 0 { "A" } else { "B" };
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Take {side_label}"));
            if audio.replay_position.is_some() {
                self.performance(ui, audio, side, looping);
                return;
            }
            let label = if self.clips[side].trim.is_empty() {
                "Record"
            } else {
                "Retake"
            };
            if ui
                .button(label)
                .on_hover_text("Record up to 60 seconds of stereo audio and strikes. Switch A/B to try these hits on the other kit.")
                .clicked()
            {
                self.arm(&audio.input, side);
                return;
            }
            self.performance(ui, audio, side, looping);
            let clip = &mut self.clips[side];
            if !clip.trim.is_empty() {
                self.position = self.position.take().filter(|p| Arc::strong_count(p) > 1);
                if self.position.is_some() {
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(25));
                    if ui.button("Stop take").clicked() {
                        self.position = None;
                    }
                } else if ui
                    .button("Play take")
                    .on_hover_text("Listen to the recorded stereo mix.")
                    .clicked()
                {
                    *looping = false;
                    audio.stop();
                    let position = Arc::new(AtomicUsize::new(clip.trim.start));
                    let playback = Playback {
                        data: clip.passage.clone(),
                        position: position.clone(),
                        range: clip.trim.clone(),
                    };
                    if clip_studios::connect_shared_audio_source(Stereo::new(playback)).is_some() {
                        self.position = Some(position);
                        ui.ctx().request_repaint();
                    } else {
                        audio.error = Some("No desktop audio output");
                    }
                }
                if clip.trim != (0..clip.passage.data.len()) && ui.button("Reset trim").clicked() {
                    clip.trim = 0..clip.passage.data.len();
                    self.position = None;
                }
                let data = clip.passage.clone();
                let trim = clip.trim.clone();
                self.files.bytes_export_named(
                    ui,
                    FILE,
                    if side == 0 {
                        "drums-A.wav"
                    } else {
                        "drums-B.wav"
                    },
                    move |cancel| Clip::wav(&data, trim, cancel),
                );
            }
        });
        // Show the active or replayed waveform generously across the drawer width.
        if let Some(position) = &audio.replay_position {
            let pos = position.load(Relaxed);
            let src = self.replay_source;
            let clip = &mut self.clips[src];
            let w = (ui.available_width() - 80.).clamp(240., 960.);
            ui.horizontal(|ui| {
                clip.passage
                    .waveform(ui, w, 58., &mut clip.trim, Some(pos), true);
            });
        } else {
            let clip = &mut self.clips[side];
            if clip.trim.is_empty() {
                ui.weak("No take on this side yet. Click Record or press ● Rec in the header, then play.");
            } else {
                let w = (ui.available_width() - 80.).clamp(240., 960.);
                let old = clip.trim.clone();
                let playhead = self.position.as_ref().map(|p| p.load(Relaxed));
                ui.horizontal(|ui| {
                    clip.passage
                        .waveform(ui, w, 58., &mut clip.trim, playhead, false);
                });
                if old != clip.trim {
                    self.position = None;
                }
            }
        }
    }

    fn performance(&mut self, ui: &mut Ui, audio: &mut Audio, side: usize, looping: &mut bool) {
        if let Some(position) = &audio.replay_position {
            let clip = &self.clips[self.replay_source];
            let elapsed = position.load(Relaxed).saturating_sub(clip.trim.start);
            let fraction = elapsed as f32 / clip.trim.len().max(1) as f32;
            let label = if self.replay_source == 0 {
                "A hits"
            } else {
                "B hits"
            };
            ui.label(label);
            ui.add(egui::ProgressBar::new(fraction.min(1.)).desired_width(128.));
            return;
        }
        let source = 1 - side;
        let clip = &self.clips[source];
        if clip.passage.incomplete {
            ui.weak("Audio only").on_hover_text("The other take exceeded the performance event limit. Its stereo recording is intact.");
            return;
        }
        let events = &clip.passage.gestures;
        if !events
            .iter()
            .any(|g| clip.trim.contains(&g.frame) && g.struck())
        {
            return;
        }
        let label = if source == 0 {
            "Play A hits"
        } else {
            "Play B hits"
        };
        if ui.button(label).on_hover_text("Play the other take’s selected strikes through this kit and mixer. Both stereo takes stay intact.").clicked() {
            self.position = None;
            *looping = false;
            audio.stop();
            let position = Arc::new(AtomicUsize::new(clip.trim.start));
            self.replay_source = source;
            audio.replay = Some(Replay::new(events, clip.trim.clone(), position.clone()));
            audio.replay_position = Some(position);
        }
    }

    fn recording(&mut self, ui: &mut Ui, input: &mut Input) {
        let Some(p) = &self.active else { return };
        let label = if self.side == 0 {
            "Finish A"
        } else {
            "Finish B"
        };
        let done = ui
            .button(
                egui::RichText::new(if p.data.is_empty() { "Cancel" } else { label })
                    .color(trace_color(ui, GOLD)),
            )
            .clicked();
        if p.data.is_empty() {
            ui.weak("Waiting for a hit…");
        } else {
            p.waveform(
                ui,
                (ui.available_width() - 160.).clamp(200., 680.),
                42.,
                &mut (0..p.data.len()),
                None,
                true,
            );
        }
        if done {
            self.stop(input);
        }
    }
    pub fn status(&mut self, ui: &mut Ui) {
        if !self.notice.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, self.notice);
        }
        self.files.export_status(ui, &[FILE]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_poll_retires_completed_or_abandoned_replay_without_a_drawer() {
        let mut audio = Audio::default();
        let position = Arc::new(AtomicUsize::new(0));
        audio.replay_position = Some(position.clone());
        audio.poll();
        assert!(audio.replay_position.is_some());
        position.store(usize::MAX, Relaxed);
        audio.poll();
        assert!(audio.replay_position.is_none());
        position.store(100, Relaxed);
        audio.replay_position = Some(position);
        audio.poll();
        assert!(audio.replay_position.is_none());
    }

    #[test]
    fn event_queue_overrun_keeps_every_audio_frame_and_disables_hit_replay() {
        let mut input = Input::default();
        let mut tap = input.connect();
        let (producer, consumer) = rtrb::RingBuffer::new(2);
        tap.gestures = producer;
        input.gestures = Some(consumer);
        let mut takes = Takes::default();
        takes.arm(&input, 0);
        let bar = super::super::sound::offline_bar(&mut tap);
        takes.stop(&mut input);
        let clip = &takes.clips[0];
        assert!(clip.passage.incomplete);
        assert_eq!(clip.passage.data, bar);
        assert!(takes.notice.contains("stereo audio only"));
    }

    #[test]
    fn bar_replays_and_exports_same_stereo_selection() {
        let mut input = Input::default();
        let mut takes = Takes::default();
        takes.arm(&input, 0);
        let mut tap = input.connect();
        tap.write([0.; 2]);
        let bar = super::super::sound::offline_bar(&mut tap);
        takes.stop(&mut input);
        let clip = &takes.clips[0];
        assert_eq!(clip.trim.len(), 96_000);
        assert_eq!(clip.passage.data, bar);
        let hits: Vec<_> = clip
            .passage
            .gestures
            .iter()
            .filter(|g| g.struck())
            .map(|g| g.frame)
            .collect();
        assert_eq!(
            hits,
            [
                0, 0, 12000, 24000, 24000, 36000, 36000, 48000, 48000, 60000, 66000, 72000, 72000,
                84000
            ]
        );
        assert!(!clip.passage.incomplete);
        let trim = 400..82_000;
        let position = Arc::new(AtomicUsize::new(trim.start));
        let play = Playback {
            data: clip.passage.clone(),
            position: position.clone(),
            range: trim.clone(),
        };
        let wav = Clip::wav(&clip.passage, trim.clone(), &AtomicBool::new(false)).unwrap();
        let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
        assert_eq!(reader.spec().sample_rate, RATE);
        assert_eq!(reader.spec().channels, 2);
        assert!(
            reader
                .samples::<f32>()
                .map(Result::unwrap)
                .eq(play.flatten())
        );
        assert_eq!(position.load(Relaxed), trim.end);
        assert!(Clip::wav(&clip.passage, trim, &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn retake_rejects_late_frames_and_silent_cancel_preserves_side() {
        let mut input = Input::default();
        let mut tap = input.connect();
        let mut takes = Takes::default();
        takes.arm(&input, 0);
        tap.write([0.3; 2]);
        takes.stop(&mut input);
        let _ = tap.sender.push((takes.serial, [0.; 2]));
        takes.arm(&input, 1);
        tap.write([0.1; 2]);
        tap.write([0.; 2]);
        takes.stop(&mut input);
        takes.arm(&input, 0);
        tap.write([0.; 2]);
        takes.stop(&mut input);
        assert_eq!(takes.clips[0].passage.data, [[0.3; 2]]);
        assert_eq!(takes.clips[1].passage.data, [[0.1; 2], [0.; 2]]);
    }
    #[test]
    fn stalled_ui_cannot_splice_or_grow_capture() {
        let mut input = Input::default();
        let mut tap = input.connect();
        let mut takes = Takes::default();
        takes.arm(&input, 0);
        let n = tap.sender.slots();
        for _ in 0..n + 1 {
            tap.write([0.4; 2]);
        }
        assert!(!input.recording());
        takes.update(&mut input);
        assert_eq!(takes.clips[0].trim.len(), n);
        assert!(takes.notice.contains("overrun"));
        takes.arm(&input, 1);
        for _ in 0..=(LIMIT / 4096) {
            for _ in 0..4096 {
                tap.write([0.2; 2]);
            }
            takes.update(&mut input);
        }
        assert_eq!(takes.clips[1].trim.len(), LIMIT);
        assert!(!input.recording());
    }
}
