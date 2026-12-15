//! Sum the voices before the nonlinear amp. The desktop callback only reads
//! stereo frames. Both model construction and rendering stay on the worker.
use super::*;
use effects::{AMPS, CABS, Chain};
use engine::{
    BLOCK, Sample,
    mix::{Parameters, Ramp},
};
use preview::Pluck;
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};

const RATE: u32 = 48_000;

#[derive(Default)]
pub(super) struct Audition {
    signal: Signal,
    drive: f32,
    amp: Choice,
    cab: Choice,
    bypass: bool,
    editing: bool,
    worker: Option<Worker>,
    error: Option<String>,
}

// Save menu labels instead of positions so catalog additions do not retarget a rig.
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Sound {
    amp: String,
    cab: String,
    amp_file: String,
    cab_file: String,
    bypass: bool,
    editing: bool,
    drive: f32,
    input: f32,
    output: f32,
    eq: [f32; 3],
    compressor: compressor::Settings,
}

impl Sound {
    pub fn starter(bass: bool) -> Self {
        let mut sound = Audition::default().sound();
        let (amp, cab) = if bass {
            ("Harbor · clean", "Closed 2×10")
        } else {
            ("Glass · clean", "Open 1×10")
        };
        sound.amp = amp.into();
        sound.cab = cab.into();
        sound.compressor.enabled = bass;
        sound
    }

    pub fn valid(&self) -> bool {
        let c = self.compressor;
        [self.drive, self.input, self.output]
            .into_iter()
            .all(|x| (-24.0..=24.).contains(&x))
            && self.eq.iter().all(|x| (-12.0..=12.).contains(x))
            && (0.0..=1.).contains(&c.amount)
            && (0.0..=100.).contains(&c.blend)
            && (0.0..=24.).contains(&c.makeup)
            && (-24.0..=12.).contains(&c.level)
            && [
                c.trim.threshold,
                c.trim.ratio,
                c.trim.attack,
                c.trim.release,
            ]
            .into_iter()
            .all(f32::is_finite)
    }
}

impl Audition {
    pub fn sound(&self) -> Sound {
        Sound {
            amp: AMPS[self.amp.index].label.into(),
            cab: CABS[self.cab.index].label.into(),
            amp_file: self.amp.file.clone(),
            cab_file: self.cab.file.clone(),
            bypass: self.bypass,
            editing: self.editing,
            drive: self.drive,
            input: self.signal.amp_in,
            output: self.signal.amp_out,
            eq: self.signal.eq,
            compressor: self.signal.comp,
        }
    }

    pub fn restore(sound: &Sound) -> Self {
        let choice = |presets: &[effects::Preset], label: &str, file: &str| Choice {
            index: presets
                .iter()
                .position(|p| p.label == label)
                .unwrap_or_default(),
            file: file.to_owned(),
        };
        Self {
            amp: choice(AMPS, &sound.amp, &sound.amp_file),
            cab: choice(CABS, &sound.cab, &sound.cab_file),
            bypass: sound.bypass,
            editing: sound.editing,
            drive: sound.drive,
            signal: Signal {
                comp: sound.compressor,
                amp_in: sound.input,
                amp_out: sound.output,
                eq: sound.eq,
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

struct Worker {
    params: Arc<Parameters>,
    notes: SyncSender<Pluck>,
    status: Receiver<Result<(), String>>,
    loading: bool,
}

impl Audition {
    pub const WIDTH: f32 = 790.;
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
        if ui.available_size_before_wrap().x < Self::WIDTH {
            ui.end_row();
        } else {
            ui.separator();
        }
        let loading = self.worker.as_ref().is_some_and(|w| w.loading);
        let old = (self.amp.index, self.cab.index);
        dynamics::controls(ui, &mut self.signal.comp);
        ui.horizontal(|ui| {
            ui.label("Amp");
            super::super::rig::model(
                ui,
                "Amp",
                157.,
                !loading,
                &mut self.amp,
                AMPS,
                &mut self.bypass,
            );
            dynamics::amp_eq(ui, &mut self.signal, &mut self.drive, self.amp.index > 0);
        });
        ui.horizontal(|ui| {
            ui.label("Cab");
            super::super::rig::model(
                ui,
                "Cab",
                139.,
                !loading,
                &mut self.cab,
                CABS,
                &mut self.bypass,
            );
        });
        let indices = (self.amp.index, self.cab.index);
        let changed = old != indices;
        let bypass = ui
            .add_enabled(!loading, egui::Button::new("Bypass").selected(self.bypass))
            .on_hover_text("Play the direct pickup signal without compression, amp or cabinet")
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
        self.signal.cab_out = effects::cabinet_trim(self.cab.index);
        if let Some(w) = &self.worker {
            w.params.publish(&self.signal);
        }
        if self.worker.is_none()
            && self.error.is_none()
            && !self.editing
            && !self.bypass
            && (self.signal.comp.enabled || (self.amp.index, self.cab.index) != (0, 0))
        {
            match Worker::start(self.amp.clone(), self.cab.clone(), &self.signal) {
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
    fn start(amp: Choice, cab: Choice, signal: &Signal) -> Result<Self, String> {
        let params = Arc::new(Parameters::default());
        params.publish(signal);
        let shared = Arc::clone(&params);
        let (notes, input) = mpsc::sync_channel(32);
        let (send, status) = mpsc::channel();
        std::thread::Builder::new()
            .name("fretboard-amp".into())
            .spawn(move || {
                let run = || -> Result<(), String> {
                    let mut chain = Chain::audition(&amp, &cab, RATE)?;
                    if send.send(Ok(())).is_err() {
                        return Ok(());
                    }
                    // Loading an instrument alone must not open an output device.
                    let Ok(first) = input.recv() else {
                        return Ok(());
                    };
                    let (out, frames) = rtrb::RingBuffer::new(7 * BLOCK);
                    clip_studios::connect_shared_audio_source(Output {
                        frames,
                        right: None,
                        primed: false,
                    })
                    .ok_or("No audio output")?;
                    render(&mut chain, &shared, first, input, out);
                    Ok(())
                };
                if let Err(e) = run() {
                    let _ = send.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            params,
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
    params: &Parameters,
    first: Pluck,
    input: Receiver<Pluck>,
    mut out: rtrb::Producer<[f32; 2]>,
) {
    let mut ramp = Ramp::new(RATE, params.snapshot());
    let mut block = [Sample::default(); BLOCK];
    let mut voices = vec![first];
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
        ramp.set(params.snapshot());
        for sample in &mut block {
            sample.mix = ramp.next();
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
    use engine::mix::Mix;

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

    #[test]
    fn adjusting_dynamics_and_eq_keeps_the_layout_fixed() {
        use egui_kittest::{Harness, kittest::Queryable};
        let mut h = Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([940., 620.])
            .build_ui_state(
                |ui, a: &mut Audition| {
                    ui.horizontal_wrapped(|ui| a.controls(ui));
                    ui.label("Fretboard below");
                },
                Audition {
                    amp: Choice {
                        index: 1,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
        let initial = h.get_by_label("Fretboard below").rect();
        h.get_by_label("Choose Amp").click();
        h.run();
        h.get_by_label("dUg DP-3X").click();
        h.run();
        assert_eq!(AMPS[h.state().amp.index].label, "dUg DP-3X");
        h.get_by_label("Choose Cab").click();
        h.run();
        h.get_by_label("Open 1×10").click();
        h.run();
        assert_eq!(CABS[h.state().cab.index].label, "Open 1×10");

        let drive = h.get_by_label("Amp drive").rect().center();
        h.hover_at(drive);
        h.run();
        h.drag_at(drive);
        h.step();
        let harder = drive + vec2(19., 0.);
        h.hover_at(harder);
        h.step();
        h.drop_at(harder);
        h.run();
        let s = &h.state().signal;
        assert!(s.amp_in > 0.);
        assert_eq!(s.amp_in, -2. * s.amp_out);
        let gains = (s.amp_in, s.amp_out, h.state().drive);

        h.get_by_label("Compressor settings").click();
        h.run();
        let old = h.state().signal.comp.curve();
        let amount = h.get_by_role_and_label(egui::Role::Slider, "Amount").rect();
        let point = amount.right_center() - vec2(8., 0.);
        h.hover_at(point);
        h.run();
        h.drag_at(point);
        h.step();
        h.drop_at(point);
        h.run();
        let new = h.state().signal.comp.curve();
        assert!(new.threshold < old.threshold && new.ratio > old.ratio);
        assert!(new.attack < old.attack && new.release > old.release);
        h.get_by_label("80 Hz high-pass on detector").click();
        h.run();
        assert!(!h.state().signal.comp.high_pass);
        h.get_by_label("Reset compressor");
        assert_eq!(initial, h.get_by_label("Fretboard below").rect());
        h.key_press(egui::Key::Escape);
        h.run();
        h.get_by_label("EQ ▾").click();
        h.run();
        h.get_by_label("Reset amp controls");
        let s = &h.state().signal;
        assert_eq!(gains, (s.amp_in, s.amp_out, h.state().drive));
        assert!(
            h.query_by_role_and_label(egui::Role::Slider, "Drive")
                .is_none()
        );
        assert_eq!(initial, h.get_by_label("Fretboard below").rect());
    }
}
