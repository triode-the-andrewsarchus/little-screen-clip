//! Bind inert timeline slots to user-selected, immutable local plug-ins.
//! DSP, process startup, graph replacement and teardown run on a producer.
#[cfg(test)]
mod references;
mod time;
use super::bridge::{Authorized, Location, Stream};
use clip_timeline::{
    Clock, Id, Session, Slot, Track,
    mix::{Chain, Frame, Processor, Racks, Renderer},
    performance::{LiveNotes, Schedule},
};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
};
use time::Transport;

#[derive(Clone, Default)]
pub(super) struct Runtime {
    pub approved: BTreeMap<Id, Authorized>,
    pub low_latency: bool,
    pub feed: super::fx::monitor::Feed,
    pub removed: Option<Id>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Arm {
    pub track: Id,
    pub mode: clip_timeline::midi::InputMode,
    pub range: u8,
}

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Monitor(Option<(f64, f64)>),
    Record,
    Input(Arm),
    Bounce,
}

impl Runtime {
    pub fn approved(&self, s: &Slot) -> Option<&Authorized> {
        self.approved.get(&s.id).filter(|a| a.matches(s))
    }
    pub fn skip(&self, s: &Slot, rate: u32) -> bool {
        self.low_latency && !s.instrument() && s.device.latency * 1000u32 > rate * 3
    }
    pub fn renderer(
        &self,
        session: Session,
        rate: u32,
        start: f64,
        mode: Mode,
        running: Racks,
    ) -> Result<Renderer, String> {
        self.prepare(session, rate, start, mode, running, &false.into())
    }
    pub fn prepare(
        &self,
        session: Session,
        rate: u32,
        start: f64,
        mode: Mode,
        mut running: Racks,
        cancel: &AtomicBool,
    ) -> Result<Renderer, String> {
        let clock = &session.project.clock;
        let time = Arc::new(Transport::new(clock, rate, mode, start));
        let mut racks = Racks::new();
        let mut remaining = 8_000_000;
        for t in &session.project.tracks {
            if t.rack.is_empty() {
                continue;
            }
            let mut old = Chain::<Node>::recover(running.remove(&t.id));
            let mut slots = vec![];
            for s in t.rack.iter().filter(|s| !s.bypass) {
                let Some(auth) = self.approved(s) else {
                    if matches!(mode, Mode::Bounce) {
                        return Err(format!(
                            "Reconnect or bypass {} on {} before bouncing",
                            s.device.name, t.name
                        ));
                    }
                    continue;
                };
                if !matches!(mode, Mode::Bounce) && self.skip(s, rate) {
                    continue;
                }
                let node = Node::new(t, s, auth, clock, time.clone(), old.remove(&s.id))?;
                slots.push((s.id, s.wet, node));
            }
            if !slots.is_empty() {
                racks.insert(t.id, Box::new(Chain::new(slots, &mut remaining)?));
            }
        }
        let mut renderer = Renderer::build(session, rate, start, racks, cancel)?;
        renderer.use_audacity(Box::<super::bridge::audacity::Engine>::default());
        if !matches!(mode, Mode::Bounce) {
            renderer.observe(Box::new(self.feed.clone()));
            if let Some(track) = self.removed {
                renderer.listen_removed(track);
            }
        }
        if let Mode::Input(arm) = mode {
            renderer.arm(arm.track, arm.mode, arm.range)?;
        }
        Ok(renderer)
    }
}

struct Node {
    auth: Authorized,
    slot: Slot,
    time: Arc<Transport>,
    schedule: Schedule,
    stream: Option<Stream>,
    input: Option<Box<LiveNotes>>,
    gesture_revision: u64,
}

impl Node {
    fn new(
        t: &Track,
        slot: &Slot,
        auth: &Authorized,
        clock: &Clock,
        time: Arc<Transport>,
        old: Option<Self>,
    ) -> Result<Self, String> {
        let mut schedule = Schedule::new(t, slot, clock, time.rate)?;
        let mut input = match time.mode {
            Mode::Input(arm) if t.id == arm.track && slot.device.midi => Some(Box::new(
                LiveNotes::new(&t.sequence, slot, arm.mode, arm.range)?,
            )),
            _ => None,
        };
        let stream = old
            .filter(|p| {
                let zones = p.slot.keys == slot.keys && p.slot.velocity == slot.velocity;
                p.time.rate == time.rate
                    && auth.matches(&p.slot)
                    && p.slot.state == slot.state
                    && (input.is_none() || zones)
            })
            .and_then(|p| {
                let stream = p.stream?;
                schedule.resume(&p.schedule, &p.slot, slot);
                input = p.input;
                Some(stream)
            });
        Ok(Self {
            auth: auth.clone(),
            gesture_revision: 0,
            slot: slot.clone(),
            time,
            schedule,
            input,
            stream,
        })
    }
    fn send(
        &mut self,
        frames: &mut [Frame],
        location: Location,
        tempo: f64,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if !matches!(self.time.mode, Mode::Bounce) {
            self.auth
                .apply_gesture(&self.slot, &mut self.gesture_revision, &mut self.schedule)?;
        }
        self.schedule.prepare(location.frame, frames.len())?;
        if let Some(live) = &mut self.input {
            live.flush(&mut self.schedule.midi)?;
        }
        if !matches!(self.time.mode, Mode::Bounce) {
            self.auth.preview_input(
                self.slot.id,
                self.time.rate,
                frames,
                &self.schedule.midi,
                location,
                tempo,
            );
        }
        let stream = match &mut self.stream {
            Some(s) => s,
            None => self.stream.insert(self.auth.stream(
                &self.slot,
                self.time.rate,
                location.frame,
                tempo,
                cancel,
            )?),
        };
        stream.process(
            frames,
            &self.schedule.midi,
            &self.schedule.changes,
            tempo,
            Some(location),
            cancel,
        )
    }
}

impl Processor for Node {
    fn input(&mut self, message: &[u8]) -> Result<(), String> {
        if let Some(live) = &mut self.input {
            live.push(message)?;
        }
        Ok(())
    }
    fn latency(&self) -> usize {
        self.slot.device.latency as usize
    }
    fn instrument(&self) -> bool {
        self.slot.instrument()
    }
    fn process(
        &mut self,
        mut at: i64,
        mut frames: &mut [Frame],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        while !frames.is_empty() {
            let (location, tempo, n) = self.time.packet(at, frames.len());
            let (packet, tail) = frames.split_at_mut(n);
            self.send(packet, location, tempo, cancel)
                .map_err(|e| format!("{} · {e}", self.slot.device.name))?;
            at += n as i64;
            frames = tail;
        }
        Ok(())
    }
    fn finish(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        if let Some(stream) = self.stream.take() {
            stream.finish(cancel)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_timeline::{Audio, Device, Kind, Note};
    #[test]
    fn missing_synth_is_silent_and_cannot_silently_bounce() {
        let mut s = Session::new("", 48000);
        s.project.add_track(Kind::Instrument, "Bass");
        let id = s.project.allocate();
        let note = s.project.allocate();
        let t = &mut s.project.tracks[0];
        t.sequence.notes.push(Note::new(note, 0., 1., 60, 0.9));
        t.rack.push(Slot::new(
            id,
            Device {
                name: "Missing".into(),
                inputs: 0,
                outputs: 2,
                midi: true,
                ara: false,
                parameters: vec![],
                latency: 3000,
            },
            "CLAP".into(),
            "inert".into(),
        ));
        let runtime = Runtime::default();
        let mut frames = [[0.; 2]; 256];
        let run = |s, mode| runtime.renderer(s, 48000, 0., mode, Racks::new());
        run(s.clone(), Mode::Monitor(None))
            .unwrap()
            .read(&mut frames, &false.into())
            .unwrap();
        assert_eq!(frames, [[0.; 2]; 256]);
        assert!(matches!(run(s.clone(),Mode::Bounce),Err(e) if e.contains("Missing")));
        s.project.tracks[0].rack[0].bypass = true;
        run(s, Mode::Bounce).unwrap();
    }
    #[test]
    #[ignore = "requires bwrap, clip-plugin-worker and OctaSine VST2"]
    fn vst2_accepts_the_whole_mpe_setup_and_attack_in_the_first_block() -> Result<(), String> {
        let cancel = &AtomicBool::new(false);
        let chosen = super::super::bridge::probe(
            std::path::Path::new("/usr/lib/vst/OctaSine.so"),
            48000,
            cancel,
        )?;
        let mut s = Session::new("", 48000);
        s.project.add_track(Kind::Instrument, "Test");
        let id = s.project.allocate();
        let note = Note::new(s.project.allocate(), 0., 1., 57, 0.7);
        let track = &mut s.project.tracks[0];
        track.rack.push(chosen.slot(id));
        assert!(track.rack[0].instrument());
        track.sequence.mpe = true;
        track.sequence.notes.push(note);
        let mut runtime = Runtime::default();
        runtime.approved.insert(id, chosen);
        let mut render = runtime.renderer(s, 48000, 0., Mode::Bounce, Racks::new())?;
        let mut out = [[0.; 2]; 2048];
        render.read(&mut out, cancel)?;
        assert!(out.iter().flatten().any(|&v| v.abs() > 0.001));
        render.finish(cancel)
    }

    fn effect_session(
        cancel: &AtomicBool,
        audio: Vec<Vec<f32>>,
    ) -> Result<(Session, Runtime), String> {
        let chosen = super::super::bridge::probe(
            std::path::Path::new("/usr/lib/clap/ZaMaximX2.clap"),
            48000,
            cancel,
        )?;
        let mut session = Session::new("", 48000);
        session.append(Audio::planar(48000, audio)?, "Signal", 0., None);
        let id = session.project.allocate();
        session.project.tracks[0].rack.push(chosen.slot(id));
        let mut runtime = Runtime::default();
        runtime.approved.insert(id, chosen);
        Ok((session, runtime))
    }

    #[test]
    #[ignore = "requires bwrap, Weston, Xwayland, clip-plugin-worker and ZaMaximX2"]
    fn native_panel_meters_move_for_playback_without_mutating_the_controls() -> Result<(), String> {
        let cancel = &AtomicBool::new(false);
        let (s, runtime) = effect_session(cancel, vec![vec![1.5; 32768]; 2])?;
        let slot = &s.project.tracks[0].rack[0];
        let mut editor = runtime.approved[&slot.id].editor(slot, 48000, cancel)?;
        let mut playing = runtime.renderer(s, 48000, 0., Mode::Monitor(None), Racks::new())?;
        editor.poll(0, &[], true, true, cancel)?;
        let before = editor.poll(0, &[], true, false, cancel)?;
        let mut distance = 0;
        for _ in 0..6 {
            playing.read(&mut [[0.; 2]; 4096], cancel)?;
            std::thread::sleep(std::time::Duration::from_millis(32));
            let next = editor.poll(0, &[], true, false, cancel)?;
            assert_eq!(next.parameters, before.parameters);
            distance = distance.max(
                next.bgrx
                    .iter()
                    .zip(&before.bgrx)
                    .filter(|(x, y)| x != y)
                    .count(),
            );
        }
        assert!(distance > 64, "Only {distance} channels changed");
        playing.finish(cancel)?;
        editor.finish(cancel)
    }

    #[test]
    #[ignore = "requires bwrap, Weston, Xwayland, clip-plugin-worker and ZaMaximX2"]
    fn touching_a_native_knob_reaches_playback_but_not_an_offline_mix() -> Result<(), String> {
        let cancel = &AtomicBool::new(false);
        let (s, runtime) = effect_session(cancel, vec![vec![0.1; 8192]; 2])?;
        let slot = &s.project.tracks[0].rack[0];
        let chosen = &runtime.approved[&slot.id];
        let mut panel = chosen.gesture(slot.id);
        let mut editor = chosen.editor(slot, 48000, cancel)?;
        let mut playing =
            runtime.renderer(s.clone(), 48000, 0., Mode::Monitor(None), Racks::new())?;
        let before = editor.poll(0, &[], true, true, cancel)?;
        panel.sample(&before.parameters, false);
        let mut live = [[0.; 2]; 2048];
        playing.read(&mut live, cancel)?;
        let dry = live[2047][0];

        editor.drag_maximizer(cancel)?;
        let changed = editor.poll(0, &[], false, true, cancel)?;
        panel.sample(&changed.parameters, true);
        assert_ne!(before.parameters, changed.parameters);
        playing.read(&mut live, cancel)?;
        assert!(live[2047][0] > dry * 1.1, "{} vs {dry}", live[2047][0]);

        let mut mix = runtime.renderer(s, 48000, 0., Mode::Bounce, Racks::new())?;
        mix.read(&mut live, cancel)?;
        assert_eq!(live[2047][0], dry);
        mix.finish(cancel)?;
        drop(panel);
        playing.read(&mut live, cancel)?;
        assert!(
            (live[2047][0] - dry).abs() < 0.001,
            "{} vs {dry}",
            live[2047][0]
        );
        playing.finish(cancel)?;
        editor.poll(0, &[[2, 1, 0]], true, false, cancel)?;
        editor.finish(cancel)
    }

    #[test]
    #[ignore = "requires bwrap, clip-plugin-worker and installed native CLAP effect"]
    fn graph_and_bounce_use_the_same_real_worker_path() -> Result<(), String> {
        let cancel = &AtomicBool::new(false);
        let (mut s, runtime) = effect_session(cancel, vec![vec![0.125; 4096]])?;
        let slot = &mut s.project.tracks[0].rack[0];
        slot.wet = 0.5;
        let parameter = &slot.device.parameters[1];
        slot.values.insert(parameter.id, parameter.max);
        let mut playing = runtime.renderer(
            s.clone(),
            48000,
            0.,
            Mode::Monitor(Some((0., 1.))),
            Racks::new(),
        )?;
        let mut live = [[0.; 2]; 1024];
        playing.read(&mut live, cancel)?;
        let mut bounce = runtime.renderer(s.clone(), 48000, 0., Mode::Bounce, Racks::new())?;
        let mut saved = [[0.; 2]; 1024];
        bounce.read(&mut saved, cancel)?;
        bounce.finish(cancel)?;
        assert_eq!(live, saved);
        assert!(live[511][0] > 0.1);
        let mut looped = runtime.renderer(
            s,
            48000,
            0.,
            Mode::Monitor(Some((0., 1.))),
            playing.take_racks(),
        )?;
        looped.read(&mut live, cancel)?;
        looped.finish(cancel)?;
        Ok(())
    }
}
