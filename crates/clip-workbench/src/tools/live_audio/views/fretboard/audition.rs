//! Sum the voices before the nonlinear amp. The desktop callback only reads
//! stereo frames. Both model construction and rendering stay on the worker.
use super::*;
use effects::{AMPS, CABS, Chain};
use engine::{BLOCK, Sample, mix::Mix};
use preview::Pluck;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

const RATE: u32 = 48_000;

#[derive(Default)]
pub(super) struct Audition {
    amp: Choice,
    cab: Choice,
    bypass: bool,
    editing: bool,
    worker: Option<Worker>,
    error: Option<String>,
}

struct Worker {
    notes: SyncSender<Pluck>,
    status: Receiver<Result<(), String>>,
    loading: bool,
}

impl Audition {
    pub fn stop(&mut self) {
        self.worker = None;
    }

    pub fn rate(&self) -> u32 {
        if self.worker.is_some() {
            RATE
        } else {
            clip_studios::shared_output_sample_rate().unwrap_or(RATE)
        }
    }

    pub fn play(&self, note: Pluck) -> bool {
        match &self.worker {
            Some(worker) => worker.notes.try_send(note).is_ok(),
            None => clip_studios::connect_shared_audio_source(note).is_some(),
        }
    }

    pub fn controls(&mut self, ui: &mut Ui) {
        if ui.available_size_before_wrap().x < 345. {
            ui.end_row();
        } else {
            ui.separator();
        }
        let loading = self.worker.as_ref().is_some_and(|w| w.loading);
        let old = (self.amp.index, self.cab.index);
        for (id, choice, labels) in [("Amp", &mut self.amp, AMPS), ("Cab", &mut self.cab, CABS)] {
            ui.label(id);
            super::super::rig::model(ui, id, 136., !loading, choice, labels, &mut self.bypass);
        }
        let indices = (self.amp.index, self.cab.index);
        let changed = old != indices;
        let bypass = indices != (0, 0)
            && ui
                .add_enabled(!loading, egui::Button::new("Bypass").selected(self.bypass))
                .on_hover_text("Play the direct pickup signal")
                .clicked();
        if bypass {
            self.bypass = !self.bypass;
        }
        if changed || bypass {
            self.stop();
            self.error = None;
            self.editing =
                self.amp.validate(RATE, AMPS).is_err() || self.cab.validate(RATE, CABS).is_err();
        }
        if loading {
            ui.spinner();
        }
    }

    fn custom_paths(&mut self, ui: &mut Ui) {
        let custom = self.amp.index == AMPS.len() - 1 || self.cab.index == CABS.len() - 1;
        if custom {
            ui.horizontal_wrapped(|ui| {
                ui.weak("48 kHz");
                for (label, hint, choice, labels) in [
                    ("NAM", "Path to .nam", &mut self.amp, AMPS),
                    ("IR", "Path to .wav", &mut self.cab, CABS),
                ] {
                    if choice.index != labels.len() - 1 {
                        continue;
                    }
                    ui.label(label);
                    let path = ui.add(
                        TextEdit::singleline(&mut choice.file)
                            .hint_text(hint)
                            .desired_width(300.),
                    );
                    self.editing |= path.changed();
                    if !choice.file.is_empty() {
                        path.on_hover_text(&choice.file);
                    }
                }
                let valid =
                    self.amp.validate(RATE, AMPS).is_ok() && self.cab.validate(RATE, CABS).is_ok();
                if ui
                    .add_enabled(
                        valid && !self.worker.as_ref().is_some_and(|w| w.loading),
                        egui::Button::new("Load"),
                    )
                    .clicked()
                {
                    self.stop();
                    self.error = None;
                    self.bypass = false;
                    self.editing = false;
                }
                if self.editing {
                    ui.weak("Load to apply");
                }
            });
        }
    }

    pub fn update(&mut self, ui: &mut Ui) {
        self.custom_paths(ui);
        if self.worker.is_none()
            && self.error.is_none()
            && !self.editing
            && !self.bypass
            && (self.amp.index, self.cab.index) != (0, 0)
        {
            match Worker::start(self.amp.clone(), self.cab.clone()) {
                Ok(worker) => self.worker = Some(worker),
                Err(e) => self.error = Some(e),
            }
        }
        if let Some(worker) = &mut self.worker
            && let Err(e) = worker.poll(ui)
        {
            self.error = Some(e);
            self.stop();
        }
        if let Some(error) = &self.error {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("Playing dry · {error}"),
            );
        }
    }
}

impl Worker {
    fn start(amp: Choice, cab: Choice) -> Result<Self, String> {
        let (notes, input) = mpsc::sync_channel(32);
        let (send, status) = mpsc::channel();
        std::thread::Builder::new()
            .name("fretboard-amp".into())
            .spawn(move || {
                let run = || -> Result<(), String> {
                    let mut chain = Chain::audition(&amp, &cab, RATE)?;
                    let (out, frames) = rtrb::RingBuffer::new(7 * BLOCK);
                    clip_studios::connect_shared_audio_source(Output {
                        frames,
                        right: None,
                        primed: false,
                    })
                    .ok_or("No audio output")?;
                    if send.send(Ok(())).is_ok() {
                        render(&mut chain, cab.index, input, out);
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    let _ = send.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            notes,
            status,
            loading: true,
        })
    }

    fn poll(&mut self, ui: &Ui) -> Result<(), String> {
        match self.status.try_recv() {
            Ok(result) => {
                result?;
                self.loading = false;
            }
            Err(TryRecvError::Disconnected) => return Err("Audition worker stopped".into()),
            Err(TryRecvError::Empty) if self.loading => {
                ui.ctx().request_repaint_after(Duration::from_millis(16))
            }
            _ => {}
        }
        Ok(())
    }
}

fn render(
    chain: &mut Chain,
    cab: usize,
    input: Receiver<Pluck>,
    mut out: rtrb::Producer<[f32; 2]>,
) {
    let signal = Signal {
        cab_out: effects::cabinet_trim(cab),
        ..Default::default()
    };
    let mut block = [Sample {
        mix: Mix::from(&signal),
        ..Default::default()
    }; BLOCK];
    let mut voices = Vec::<Pluck>::new();
    let mut tail = 0usize;
    while !out.is_abandoned() {
        if voices.is_empty() && tail == 0 {
            let Ok(note) = input.recv() else { break };
            voices.push(note);
        }
        while voices.len() < 32 {
            match input.try_recv() {
                Ok(note) => voices.push(note),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if out.slots() < BLOCK {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        // Drain the longest accepted IR and its partition delay before sleeping.
        tail = if voices.is_empty() {
            tail.saturating_sub(BLOCK)
        } else {
            2 * RATE as usize + BLOCK
        };
        for sample in &mut block {
            let mut sum = 0.;
            voices.retain_mut(|voice| {
                if let Some(v) = voice.next() {
                    sum += v;
                    true
                } else {
                    false
                }
            });
            sample.frame.audio = [sum; 2];
        }
        chain.process_mono_input(&mut block);
        for sample in &block {
            let _ = out.push(
                sample
                    .frame
                    .audio
                    .map(|v| engine::finite(v).clamp(-0.9, 0.9)),
            );
        }
    }
}

struct Output {
    frames: rtrb::Consumer<[f32; 2]>,
    right: Option<f32>,
    primed: bool,
}
impl Iterator for Output {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(right) = self.right.take() {
            return Some(right);
        }
        // A device callback can consume several blocks in a burst. Start
        // each phrase with a short reserve instead of racing its first pull.
        if !self.primed && !self.frames.is_abandoned() {
            if self.frames.slots() < 4 * BLOCK {
                self.right = Some(0.);
                return Some(0.);
            }
            self.primed = true;
        }
        let [left, right] = match self.frames.pop() {
            Ok(frame) => frame,
            Err(_) if self.frames.is_abandoned() => return None,
            Err(_) => {
                self.primed = false;
                [0.; 2]
            }
        };
        self.right = Some(right);
        Some(left)
    }
}
impl rodio::Source for Output {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::new(2).unwrap()
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        rodio::SampleRate::new(RATE).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_primes_whole_stereo_frames_and_drains_on_disconnect() {
        let (mut sender, frames) = rtrb::RingBuffer::new(4 * BLOCK);
        let mut output = Output {
            frames,
            primed: false,
            right: None,
        };
        assert_eq!(output.next(), Some(0.));
        for _ in 0..4 * BLOCK {
            sender.push([0.25, -0.5]).unwrap();
        }
        assert_eq!(output.next(), Some(0.));
        assert_eq!(output.next(), Some(0.25));
        drop(sender);
        assert_eq!(output.next(), Some(-0.5));
        assert_eq!(output.count(), 2 * (4 * BLOCK - 1));
    }

    #[test]
    fn mono_pickup_bus_matches_the_full_dual_mono_rig() {
        let choice = Choice {
            index: 1,
            ..Default::default()
        };
        let mut stereo = Chain::new(&choice, &choice, RATE).unwrap();
        let mut mono = Chain::new(&choice, &choice, RATE).unwrap();
        let mix = Mix::from(&Signal {
            cab_out: effects::cabinet_trim(1),
            ..Default::default()
        });
        let mut peak = 0f32;
        for j in 0..8 {
            let mut a = [Sample {
                mix,
                ..Default::default()
            }; BLOCK];
            for (i, s) in a.iter_mut().enumerate() {
                let phase = (j * BLOCK + i) as f32 * std::f32::consts::TAU * 110. / RATE as f32;
                s.frame.audio = [0.15 * (phase.sin() + (1.5 * phase).sin()); 2];
            }
            let mut b = a;
            stereo.process(&mut a);
            mono.process_mono_input(&mut b);
            for (x, y) in a.iter().zip(b) {
                assert_eq!(x.frame.audio, y.frame.audio);
                peak = peak.max(x.frame.audio[0].abs());
            }
        }
        assert!(peak > 0.001);
    }
}
