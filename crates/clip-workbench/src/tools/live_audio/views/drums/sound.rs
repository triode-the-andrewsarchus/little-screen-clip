//! One bounded, sample-clocked kit. No file I/O, locks, per-hit allocation
//! or device discovery on the mixer callback.
mod console;
mod room;
use super::{
    model::*,
    voice::{RATE, Voice},
};
use console::{Console, Levels, Spill};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};
pub const GROOVES: [&str; 5] = [
    "Backbeat",
    "Shuffle",
    "Tom run",
    "Cymbal tour",
    "Repeat selected",
];

#[derive(Clone, Copy, PartialEq)]
pub struct Play {
    pub selected: usize,
    pub groove: usize,
    pub bpm: f32,
    pub radius: f32,
    pub angle: f32,
    pub strength: f32,
    pub looping: bool,
    pub solo: usize,
    pub solos: u32,
    pub percussion: bool,
}
impl Default for Play {
    fn default() -> Self {
        Self {
            selected: SNARE,
            groove: 0,
            bpm: 96.,
            radius: 0.29,
            angle: 0.,
            strength: 0.76,
            looping: false,
            solo: 0,
            solos: 0,
            percussion: false,
        }
    }
}
#[derive(Clone, Copy)]
pub enum Action {
    Hit(usize, f32, f32),
    Pedal { from: f32 },
    Foot(f32),
    Rim { side: bool, velocity: f32 },
    Choke(usize),
}
#[derive(Clone, Copy, PartialEq, Default)]
struct Setup {
    kit: Kit,
    play: Play,
}
struct Message {
    setup: Setup,
    action: Option<Action>,
}

pub fn distances(i: usize, k: &Kit) -> [f32; 2] {
    let (x, y, _) = LAYOUT[i];
    [-0.5, 0.5].map(|s| {
        ((k.height - if metal(i) { 30. } else { 0. }).powi(2)
            + ((x - 0.5) * 180. - k.spread * s).powi(2)
            + ((y - 0.36) * 180.).powi(2))
        .sqrt()
    })
}

#[derive(Default, Clone, Copy)]
struct Tap {
    delay: usize,
    level: [f32; 2],
    bright: f32,
    focus: f32,
}
struct Mics {
    direct: f32,
    close_gain: [f32; 2],
    taps: [Tap; 4],
    early: room::Early,
    quiet: usize,
    spill: [Spill; N],
    line: Vec<[f32; 4]>,
    pos: usize,
}
impl Mics {
    fn new() -> Self {
        Self {
            direct: 0.,
            close_gain: [0.; 2],
            taps: Default::default(),
            early: Default::default(),
            quiet: 4096,
            spill: Default::default(),
            line: vec![[0.; 4]; 4096],
            pos: 0,
        }
    }
    // This buffer holds the raw radiation, upstream of all microphone processing.
    fn pressure(&self, delay: usize) -> f32 {
        let [body, detail, ..] = self.line[self.pos.wrapping_sub(delay) & 4095];
        (body + 0.22 * detail).clamp(-1., 1.)
    }
    fn set(&mut self, i: usize, k: &Kit, solo: usize) {
        let p = k.pieces[i];
        let sends = k.channels[i];
        let distances = distances(i, k);
        let delay = |cm: f32| (cm * RATE / 34300.).round() as usize;
        let pan = [1.; 2];
        let near = (10. / (4. + p.close)).sqrt();
        let mut add = |n: usize, group, cm, level: f32, b: f32, stereo: [f32; 2]| {
            if n < 2 {
                self.close_gain[n] = level;
            }
            let on = solo == 0 || group == solo;
            self.taps[n] = Tap {
                delay: delay(cm),
                level: stereo.map(|v| if on { v * level } else { 0. }),
                bright: b,
                focus: match n {
                    0 => 1. / (1. + p.close / (p.size * 1.27)),
                    1 => 1. / (1. + p.under.distance / (p.size * 1.27)),
                    _ => 0.,
                },
            };
        };
        add(
            0,
            1,
            p.close,
            p.level * near,
            0.28 + 0.68 * p.radial + 0.45 * p.angle.to_radians().cos(),
            pan,
        );
        let back = p.under.distance + 2.54 * p.depth;
        add(
            1,
            2,
            back,
            p.bottom * (10. / (4. + p.under.distance)).sqrt() * if p.invert { 1. } else { -1. },
            (if i == SNARE { 2.1 } else { 0.21 }) * (0.5 + 0.5 * p.under.angle.to_radians().cos()),
            pan,
        );
        let aligned = if k.align {
            distances[0].min(distances[1]) - p.close
        } else {
            0.
        };
        for (side, d) in distances.into_iter().enumerate() {
            let stereo = if side == 0 { [1., 0.] } else { [0., 1.] };

            add(
                2 + side,
                3,
                (d - aligned).max(0.),
                k.overhead * sends.overhead * 74. / d.max(40.),
                1.1,
                stereo,
            );
        }
        self.early.set(i, k);
        for (dest, tap) in self.spill.iter_mut().enumerate() {
            *tap = Spill::between(i, dest, k, solo);
        }
    }
    fn capture(
        &mut self,
        id: usize,
        [body, detail]: [f32; 2],
        local: [f32; 2],
        buses: &mut Levels,
    ) {
        self.line[self.pos] = [body, detail, local[0], local[1]];
        self.quiet = if body == 0. && detail == 0. {
            self.quiet.saturating_add(1)
        } else {
            0
        };
        self.early.feed(self, &mut buses[ROOM]);
        for (tap, bus) in self.spill.iter().zip(buses.iter_mut()) {
            tap.feed(self, bus);
        }
        self.direct = 0.;
        for (i, t) in self.taps.iter().enumerate() {
            let [low, hi, top, under] = self.line[self.pos.wrapping_sub(t.delay) & 4095];
            let patch = if i == 0 { top } else { under };
            let sample = low + (patch - low) * t.focus + hi * t.bright;
            if i < 2 {
                self.direct += sample * self.close_gain[i];
            }
            let mix = &mut buses[if i < 2 { id } else { OVERHEAD }];
            mix[0] += sample * t.level[0];
            mix[1] += sample * t.level[1];
        }
        self.pos = (self.pos + 1) & 4095;
    }
}
struct Engine {
    state: Setup,
    console: Console,
    room: room::Tail,
    voices: [Voice; N],
    mics: [Mics; N],
    transfer: [[(usize, f32); N]; N],
    next: f32,
    step: usize,
    lights: Arc<AtomicU32>,
    pedal_age: u32,
}
impl Engine {
    fn new(state: Setup, lights: Arc<AtomicU32>) -> Self {
        let mut s = Self {
            voices: std::array::from_fn(|i| Voice::new(i, state.kit.pieces[i])),
            mics: std::array::from_fn(|_| Mics::new()),
            state,
            console: Console::default(),
            room: room::Tail::new(),
            transfer: [[(1, 0.); N]; N],
            next: 0.,
            step: 0,
            lights,
            pedal_age: u32::MAX,
        };
        s.route();
        s.console.settle();
        s
    }
    fn route(&mut self) {
        let k = &self.state.kit;
        self.room.set(k, self.state.play.solo);
        self.console.set(k, self.state.play.solos);
        for (i, m) in self.mics.iter_mut().enumerate() {
            m.set(i, k, self.state.play.solo);
            for (j, g) in self.transfer[i].iter_mut().enumerate() {
                let d = (LAYOUT[i].0 - LAYOUT[j].0).hypot(LAYOUT[i].1 - LAYOUT[j].1);
                let height = if metal(i) == metal(j) { 0. } else { 30. };
                let cm = (180. * d).hypot(height);
                *g = if i == j || (i < TIMP) != (j < TIMP) {
                    (1, 0.)
                } else {
                    (
                        (cm * RATE / 34300.).round().max(1.) as usize,
                        k.coupling / (1. + cm / 45.),
                    )
                };
            }
        }
    }
    fn change(&mut self, msg: Message) {
        let last = self.state;
        let new = msg.setup;
        if new.play.looping != last.play.looping || new.play.groove != last.play.groove {
            self.step = 0;
            self.next = 0.;
        }
        if new.kit != last.kit
            || new.play.solo != last.play.solo
            || new.play.solos != last.play.solos
        {
            let aperture = new.kit.pieces[HAT].open;
            if aperture != last.kit.pieces[HAT].open && !matches!(msg.action, Some(Action::Foot(_)))
            {
                self.pedal(aperture);
            }
            for (i, p) in new.kit.pieces.iter().enumerate() {
                if *p != last.kit.pieces[i] {
                    self.voices[i].configure(*p);
                }
            }
            self.state = new;
            self.route();
        }
        self.state = new;
        match msg.action {
            Some(Action::Hit(i, r, v)) => self.strike(i, r, v),
            Some(Action::Rim { side, velocity }) => {
                self.voices[SNARE].rim(
                    self.state.kit.pieces[SNARE],
                    side,
                    velocity,
                    self.state.play.angle,
                );
                self.lights.fetch_or(1 << SNARE, Relaxed);
            }
            Some(Action::Foot(speed)) => {
                // Some controllers emit a chick note alongside the final CC4.
                if self.pedal_age > 1920 || last.kit.pieces[HAT].open > 0.12 {
                    self.voices[HAT].foot(speed);
                }
                self.lights.fetch_or(1 << HAT, Relaxed);
            }
            Some(Action::Choke(i)) => self.voices[i].choke(),
            Some(Action::Pedal { .. }) | None => {}
        }
    }
    fn pedal(&mut self, o: f32) {
        let old = self.state.kit.pieces[HAT].open;
        let speed = ((o - old).abs() * RATE / (self.pedal_age.min(4800) + 1) as f32 / 9.).min(1.);
        self.voices[HAT].pedal(old, o, speed);
        self.pedal_age = 0;
    }
    fn strike(&mut self, i: usize, r: f32, v: f32) {
        self.voices[i].hit(self.state.kit.pieces[i], r, v, self.state.play.angle);
        self.lights.fetch_or(1 << i, Relaxed);
    }
    fn beat(&mut self) {
        let a = self.state.play;
        let s = self.step % 16;
        let turn = self.step % 5;
        let mut hit = |i, r, v: f32| self.strike(i, r, v * a.strength);
        match a.groove {
            2 => hit(
                [2, 3, 4, SNARE][s / 4],
                a.radius,
                if s.is_multiple_of(2) { 1. } else { 0.54 },
            ),
            3 => hit([HAT, CRASH, RIDE, SPLASH, CHINA][turn], 0.76, 0.9),
            4 => hit(a.selected, a.radius, 1.),
            _ => {
                if [0, 6, 8, 11].contains(&s) {
                    hit(KICK, 0.14, 1.);
                }
                if s == 4 || s == 12 {
                    hit(SNARE, 0.35, 1.);
                }
                if s.is_multiple_of(2) {
                    hit(
                        if a.groove == 1 { RIDE } else { HAT },
                        0.58,
                        if s.is_multiple_of(4) { 0.78 } else { 0.48 },
                    );
                }
            }
        }
        let beats = match a.groove {
            3 | 4 => 1.,
            1 => [0.33, 0.33, 0.17, 0.17][s % 4],
            _ => 0.25,
        };
        self.next += RATE * 60. / a.bpm * beats;
        self.step = self.step.wrapping_add(1);
    }
    fn frame(&mut self) -> [f32; 2] {
        self.pedal_age = self.pedal_age.saturating_add(1);
        if self.state.play.looping {
            if self.next <= 0. {
                self.beat();
            }
            self.next -= 1.;
        }
        let mut buses = Levels::default();
        // Read all histories before advancing any. This keeps the same
        // time of flight in either direction whatever the voice order.
        let drives = self.transfer.each_ref().map(|paths| {
            paths
                .iter()
                .zip(&self.mics)
                .filter(|((_, gain), _)| *gain > 0.)
                .map(|(&(delay, gain), source)| gain * source.pressure(delay))
                .sum::<f32>()
        });
        for (i, drive) in drives.into_iter().enumerate() {
            let audio = self.voices[i].frame(self.state.kit.pieces[i], drive);
            self.mics[i].capture(i, audio, self.voices[i].local, &mut buses);
        }
        buses[ROOM] = self.room.process(buses[ROOM]);
        self.console.mix(buses, self.state.kit.mono)
    }
}
// 4 ms peak buckets retain the attack of a stick even at low UI frame rates.
pub struct Snapshot {
    pub id: usize,
    pub serial: u32,
    pub tick: u32,
    pub force: f32,
    pub strike: [f32; 3],
    pub field: super::surface::Field,
}
pub const HIT_SAMPLES: usize = 8192;
pub struct Reading {
    pub serial: u32,
    pub id: usize,
    pub tick: u32,
    pub sample: f32,
    pub force: f32,
}
struct Stream {
    trace: rtrb::Producer<Reading>,
    motion: rtrb::Producer<Snapshot>,
    scope: rtrb::Producer<([f32; 2], Levels)>,
    peak: [f32; 2],
    frames: usize,
    engine: Engine,
    rx: rtrb::Consumer<Message>,
    fade: f32,
}
impl Iterator for Stream {
    type Item = [f32; 2];
    fn next(&mut self) -> Option<Self::Item> {
        if self.rx.is_abandoned() {
            self.fade -= 1. / 240.;
            if self.fade <= 0. {
                return None;
            }
        }
        if let Ok(msg) = self.rx.pop() {
            self.engine.change(msg);
        }
        let [l, r] = self.engine.frame();
        let id = self.engine.state.play.selected;
        let v = &self.engine.voices[id];
        let tick = v.age();
        if tick <= HIT_SAMPLES as u32 {
            let _ = self.trace.push(Reading {
                serial: v.serial,
                id,
                tick,
                sample: self.engine.mics[id].direct * console::INPUT_GAIN,
                force: v.force,
            });
        }
        if tick <= 3072 && tick.is_multiple_of(2) {
            let _ = self.motion.push(Snapshot {
                id,
                serial: v.serial,
                tick,
                force: v.force,
                strike: v.strike,
                field: v.field(),
            });
        }
        self.peak[0] = self.peak[0].max(l.abs());
        self.peak[1] = self.peak[1].max(r.abs());
        self.frames += 1;
        if self.frames == 192 {
            let _ = self
                .scope
                .push((self.peak, std::mem::take(&mut self.engine.console.peaks)));
            self.peak = [0.; 2];
            self.frames = 0;
        }
        Some([l * self.fade, r * self.fade])
    }
}
#[derive(Default)]
pub struct Audio {
    pub trace: Option<rtrb::Consumer<Reading>>,
    pub motion: Option<rtrb::Consumer<Snapshot>>,
    scope: Option<rtrb::Consumer<([f32; 2], Levels)>>,
    pub meters: Levels,
    pub peaks: std::collections::VecDeque<[f32; 2]>,
    activity: Option<std::time::Instant>,
    tx: Option<rtrb::Producer<Message>>,
    last: Option<Setup>,
    pub lights: Arc<AtomicU32>,
    pub error: Option<&'static str>,
}
impl Audio {
    pub fn stop(&mut self) {
        if self.tx.is_some() || self.error.is_some() {
            *self = Self::default();
        }
    }
    pub fn pending(&self) -> bool {
        self.scope.is_some() && self.peaks.is_empty()
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &mut self.scope else {
            return false;
        };
        if self.activity.is_some_and(|t| t.elapsed().as_secs() > 12) || rx.is_abandoned() {
            self.stop();
            return false;
        }
        while let Ok((peak, levels)) = rx.pop() {
            for (channel, amps) in self.meters.iter_mut().zip(levels) {
                for (v, x) in channel.iter_mut().zip(amps) {
                    *v = (*v * 0.986).max(x);
                }
            }
            if self.peaks.len() >= 500 {
                self.peaks.pop_front();
            }
            self.peaks.push_back(peak);
        }
        true
    }
    pub fn send(&mut self, kit: Kit, play: Play, action: Option<Action>) {
        let setup = Setup { kit, play };
        if self.tx.is_none() {
            if action.is_none() && !play.looping {
                return;
            }
            if self.error.is_some() && action.is_none() {
                return;
            }
            let (tx, rx) = rtrb::RingBuffer::new(128);
            let (scope, peaks) = rtrb::RingBuffer::new(512);
            let (motion, frames) = rtrb::RingBuffer::new(2048);
            let (trace, samples) = rtrb::RingBuffer::new(HIT_SAMPLES * 2);
            // The first event can itself be a pedal movement. Start with
            // the previous gap so it produces the same impulse as a warm stream.
            let mut initial = setup;
            if let Some(Action::Pedal { from }) = action {
                initial.kit.pieces[HAT].open = from;
            }
            let stream = Stream {
                trace,
                motion,
                scope,
                peak: [0.; 2],
                frames: 0,
                engine: Engine::new(initial, self.lights.clone()),
                rx,
                fade: 1.,
            };
            if clip_studios::connect_shared_audio_source(super::super::stereo::Stereo::new(stream))
                .is_none()
            {
                self.error = Some("No desktop audio output");
                return;
            }
            self.tx = Some(tx);
            self.motion = Some(frames);
            self.trace = Some(samples);
            self.scope = Some(peaks);
        }
        if action.is_some()
            || play.looping
            || self
                .last
                .is_some_and(|s| s.kit.pieces[HAT].open != kit.pieces[HAT].open)
        {
            self.activity = Some(std::time::Instant::now());
        }
        if action.is_none() && self.last == Some(setup) {
            return;
        }
        if let Some(tx) = &mut self.tx {
            if tx.push(Message { setup, action }).is_ok() {
                self.error = None;
                self.last = Some(setup);
            } else {
                self.error = Some("Audio queue full");
            }
        }
    }
}

#[cfg(test)]
mod tests;
