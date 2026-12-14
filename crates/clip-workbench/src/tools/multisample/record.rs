//! All capture, MIDI and analysis run on a control worker. PipeWire only feeds frames.
use super::*;
use crate::tools::live_audio::capture;
use midir::MidiOutput;
#[cfg(test)]
mod tests;
type Sender = Box<dyn FnMut(&[u8]) -> Result<(), String> + Send>;
use std::{collections::VecDeque, sync::atomic::AtomicU32};

#[derive(Default)]
pub(super) struct Ports {
    pub audio: Vec<String>,
    pub midi: Vec<(String, String)>,
    pub warning: String,
}
pub(super) fn scan() -> Ports {
    let mut ports = Ports::default();
    match capture::ports() {
        Ok(v) => ports.audio = v,
        Err(e) => ports.warning = e,
    }
    match MidiOutput::new("Clip multisampler") {
        Ok(output) => {
            ports.midi = output
                .ports()
                .iter()
                .filter_map(|p| Some((p.id(), output.port_name(p).ok()?)))
                .collect()
        }
        Err(e) => ports
            .warning
            .push_str(&format!(" · MIDI unavailable ({e})")),
    }
    ports
}

struct Note {
    send: Sender,
    key: u8,
    channel: u8,
    active: bool,
}
impl Note {
    fn connect(plan: &Plan, key: u8) -> Result<Self, String> {
        let out = MidiOutput::new("Clip multisampler").map_err(|e| e.to_string())?;
        let p = out
            .ports()
            .into_iter()
            .find(|p| {
                p.id() == plan.midi_id && out.port_name(p).ok().as_ref() == Some(&plan.midi_name)
            })
            .ok_or("MIDI destination changed. Scan and choose it again.")?;
        let mut port = out
            .connect(&p, "Sampling notes")
            .map_err(|e| e.to_string())?;
        Ok(Self {
            send: Box::new(move |bytes| port.send(bytes).map_err(|e| e.to_string())),
            key,
            channel: plan.channel - 1,
            active: false,
        })
    }
    fn play(&mut self, velocity: u8) -> Result<(), String> {
        self.active = true;
        (self.send)(&[0x90 | self.channel, self.key, velocity])
    }
    fn release(&mut self) -> Result<(), String> {
        if self.active {
            (self.send)(&[0x80 | self.channel, self.key, 0])?;
            self.active = false;
        }
        Ok(())
    }
}
impl Drop for Note {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[derive(Default)]
pub(super) struct Progress {
    pub peak: AtomicU32,
    pub phase: AtomicU32,
    pub elapsed: AtomicU32,
}
struct Recorder<'a> {
    plan: &'a Plan,
    gate: analysis::Gate,
    note: Option<Note>,
    velocity: u8,
    progress: &'a Progress,
    frames: u32,
    data: VecDeque<[f32; 2]>,
    peak: f32,
    training: bool,
}
impl Recorder<'_> {
    fn sample(&mut self, frame: [f32; 2]) -> Result<bool, String> {
        self.frames += 1;
        let rate = self.plan.rate;
        self.peak = self.peak.max(frame[0].abs()).max(frame[1].abs());
        if self.frames.is_multiple_of(rate / 30) {
            self.progress.peak.store(self.peak.to_bits(), Relaxed);
            self.peak = 0.;
            self.progress.elapsed.store(self.frames, Relaxed);
        }
        if self.frames < rate / 8 {
            return Ok(true);
        }
        self.data.push_back(frame);
        if self.training {
            return Ok(self.data.len() < rate as usize * 2);
        }
        self.track_note(frame, rate)
    }
    fn track_note(&mut self, frame: [f32; 2], rate: u32) -> Result<bool, String> {
        let armed = rate / 4;
        let off = armed + (self.plan.hold * rate as f32) as u32;
        if let Some(note) = &mut self.note {
            if self.frames == armed {
                note.play(self.velocity)?;
            }
            if self.frames == off {
                note.release()?;
                self.progress.phase.store(3, Relaxed);
            }
        }
        if self.frames < armed {
            return Ok(true);
        }
        self.gate.push(frame);
        if !self.gate.started() {
            if self.data.len() > rate as usize / 8 {
                self.data.pop_front();
            }
            self.progress.phase.store(1, Relaxed);
            if (self.note.is_some() && self.frames >= off)
                || self.frames
                    > armed
                        + if self.note.is_some() {
                            2 * rate
                        } else {
                            45 * rate
                        }
            {
                return Err("No onset detected. Check the input and threshold, then retry.".into());
            }
            return Ok(true);
        }
        Ok(self.needs_more_audio(rate, off))
    }
    fn needs_more_audio(&self, rate: u32, off: u32) -> bool {
        let length = self.data.len() as u32;
        let tail = (self.plan.tail * rate as f32) as u32;
        let (release, timeout) = if self.note.is_some() {
            (self.frames >= off, self.frames >= off + tail)
        } else {
            let hold = (self.plan.hold * rate as f32) as u32 + rate / 8;
            (length >= hold, length >= hold + tail)
        };
        self.progress
            .phase
            .store(if release { 3 } else { 2 }, Relaxed);
        let may_finish = self.note.is_none() || self.frames > off + rate / 10;
        !timeout && !(may_finish && self.gate.finished())
    }
}
pub(super) fn record(
    plan: &Plan,
    zone: Option<Zone>,
    noise: &Audio,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<Audio, String> {
    let (key, velocity) = zone.unwrap_or((0, 0));
    let note = if plan.mode == Mode::Midi && zone.is_some() {
        Some(Note::connect(plan, key)?)
    } else {
        None
    };
    let mut rec = Recorder {
        plan,
        gate: analysis::Gate::new(plan.rate, noise, plan.threshold, plan.quiet),
        note,
        velocity,
        progress,
        frames: 0,
        data: VecDeque::new(),
        peak: 0.,
        training: zone.is_none(),
    };
    let mut failure = None;
    let mut feed = |frame| match rec.sample(frame) {
        Ok(more) => more,
        Err(e) => {
            failure = Some(e);
            false
        }
    };
    if plan.mode == Mode::Test {
        let rate = plan.rate as f32;
        let hz = 440. * 2f32.powf((key as f32 - 69.) / 12.);
        let mut rng = 123u32;
        for i in 0..50 * plan.rate {
            let t = i as f32 / rate - 0.35;
            let env = if t < 0. || zone.is_none() {
                0.
            } else {
                (t * 120.).min(1.) * ((plan.hold - t).min(0.) * 12.).exp()
            };
            let a = t * hz * std::f32::consts::TAU;
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            let hiss = (rng as i32 as f32 / i32::MAX as f32) * 0.001;
            let x = env * velocity as f32 / 180. * (a.sin() + 0.25 * (2. * a).sin());
            if cancel.load(Relaxed) || !feed([x + hiss, x * 0.84 - hiss]) {
                break;
            }
        }
    } else {
        capture::run(
            &plan.left,
            plan.stereo.then_some(plan.right.as_str()),
            plan.rate,
            cancel,
            &mut feed,
        )?;
    }
    if let Some(e) = failure {
        return Err(e);
    }
    if cancel.load(Relaxed) {
        return Err("Capture stopped".into());
    }
    if rec.data.len() < plan.rate as usize / 20 {
        return Err("Take too short".into());
    }
    Ok(Vec::from(rec.data).into())
}
pub(super) fn process(
    plan: &Plan,
    zone: Zone,
    original: Audio,
    noise: Audio,
) -> Result<Sample, String> {
    let (key, velocity) = zone;
    let cleaned = if !noise.is_empty() && plan.strength > 0. {
        analysis::denoise(&original, plan.rate, &noise, plan.strength)?.into()
    } else {
        original.clone()
    };
    let bounds = analysis::analyze(&original, plan.rate, key, &noise)?;
    let sustain = if plan.loops { bounds.sustain } else { None };
    let take = Take {
        key,
        velocity,
        rate: plan.rate,
        audio: cleaned.clone(),
        start: bounds.start,
        end: bounds.end,
        sustain,
    };
    if !take.valid() {
        return Err("Invalid sample markers".into());
    }
    let peak = original
        .iter()
        .flat_map(|p| p.iter())
        .map(|x| x.abs())
        .fold(0., f32::max);
    let peaks = [&cleaned, &original].map(|audio| {
        let n = audio.len().min(4096);
        (0..n)
            .map(|i| {
                audio[i * audio.len() / n..(i + 1) * audio.len() / n]
                    .iter()
                    .flatten()
                    .map(|v| v.abs())
                    .fold(0., f32::max)
            })
            .collect()
    });
    Ok(Sample {
        dirty: true,
        peaks,
        original,
        cleaned,
        peak,
        take,
        markers: Markers {
            start: bounds.start,
            end: bounds.end,
            sustain,
            crossfade: 0,
        },
        undo: Default::default(),
        raw: false,
        view: Default::default(),
    })
}
