//! One bounded, sample-clocked kit. No file I/O, locks, per-hit allocation
//! or device discovery on the mixer callback.
mod articulation;
use articulation::Contact;
mod console;
mod exchange;
use exchange::{Banks, Release};
mod room;
pub(super) use room::Resonances;
mod scene;
mod sympathy;
mod transition;
use super::{
    model::*,
    surface::{Buzz, bed_pickup, construction::Plates},
    voice::{Projection, RATE, Scatter, Voice},
};
use console::{Console, Levels, Spill};
use placement::{Geometry, Point, Ray, SOUND_SPEED, Wall};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};
use transition::Transition;
mod output;
mod pattern;
pub(super) mod performance;
pub use pattern::{Pattern, Stroke};
use performance::{Contacts, PedalMotion, PlayingControls, Replay};
#[derive(Clone, Copy, PartialEq)]
pub struct Play {
    pub selected: usize,
    pub groove: Pattern,
    pub stroke: Stroke,
    pub flam_ms: f32,
    pub bpm: f32,
    pub feel: f32,
    pub radius: [f32; N],
    pub angle: [f32; N],
    pub strength: f32,
    pub looping: bool,
    pub bypass_mics: bool,
    pub protect_output: bool,
    pub solo: usize,
    pub solos: u32,
    pub solo_side: Option<usize>,
    pub percussion: bool,
    pub grips: [u8; N],
}
impl Default for Play {
    fn default() -> Self {
        // Each instrument starts on its main pad zone. More specialised
        // articulations follow it in the mapping.
        let mut radius = [0.; N];
        for note in PAD_KEYS.into_iter().rev() {
            let (id, r) = pad_target(note);
            radius[id] = r;
        }
        radius[SNARE] = 0.29;
        for i in LEFT_KICK..N {
            radius[i] = radius[kind(i)];
        }
        Self {
            selected: SNARE,
            groove: Pattern::Backbeat,
            stroke: Stroke::Surface,
            flam_ms: 26.,
            bpm: 96.,
            feel: 70.,
            radius,
            angle: [0.; N],
            strength: 0.76,
            looping: false,
            bypass_mics: false,
            protect_output: true,
            solo: 0,
            solos: 0,
            solo_side: None,
            percussion: false,
            grips: [0; N],
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
pub enum Action {
    Hit(usize, f32, f32),
    Region(usize, f32, f32, f32),
    SecondPedal(f32, f32),
    Press(Buzz, f32, f32),
    Sweep { speed: f32 },
    BrushTap { radius: f32, velocity: f32 },
    Circle { phase: f32 },
    Pedal { from: f32 },
    Foot(f32),
    Shoulder(f32, f32),
    Rim { side: bool, velocity: f32 },
    Choke(usize),
}

// A hat pad can select the gap as part of a stick articulation (GM
// 42/46 or shoulder). It supplies no pedal velocity. A separate CC4
// packet still moves the plates, and a foot note supplies its own blow.
fn gap_is_pedal_motion(action: Option<Action>) -> bool {
    !matches!(
        action,
        Some(Action::Foot(_) | Action::Hit(HAT, ..) | Action::Shoulder(..))
    )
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

#[derive(Clone, Copy)]
pub struct Overhead {
    pub distance: f32,
    pub response: f32,
    local: Point,
}

impl Overhead {
    // Match the geometric pickup displayed in the mixer to the direct
    // sound path. Cap near-field gain for unusually low stands.
    pub fn gain(self, send: f32) -> f32 {
        send * 0.74 / self.distance.max(0.40) * self.response
    }
}

#[cfg(test)]
pub fn overheads(i: usize, k: &Kit) -> [Overhead; 2] {
    Geometry::new(k).overhead_paths(i)
}

impl Geometry {
    pub(super) fn overhead_paths(&self, i: usize) -> [Overhead; 2] {
        let body = self.instruments[i];
        self.overhead.map(|mic| {
            let ray = Ray::direct(body.anchor, mic.position);
            Overhead {
                distance: ray.distance,
                response: ray.response(mic),
                local: body.axes.local(ray.departure),
            }
        })
    }
}

fn travel(metres: f32) -> f32 {
    metres * (RATE / SOUND_SPEED)
}

// Direct impact weight for overheads and off-drum kick pickup.
const DISTANT_IMPACT: f32 = 1.1;

mod microphones;
pub(super) mod paths;
use microphones::{History, Mics, Pickup};

// A ray with at most two bounces is shorter than three room
// diagonals, even for a 10 × 12 × 7 m room. Reserve one extra tap
// for fractional interpolation. Contact and pressure share a clock.
const HISTORY: usize = 8192;
const PRESSURE_HISTORY: usize = HISTORY;
const _: () = assert!(3. * 17.2 * RATE / SOUND_SPEED + 1. < HISTORY as f32);

struct Engine {
    mounted: u32,
    release: [Release; N],
    contacts: Contacts,
    state: Setup,
    console: Console,
    room: room::RoomSound,
    voices: [Box<Voice>; N],
    mics: [Mics; N],
    transfer: Box<sympathy::Transfer>,
    transfer_fade: Transition<sympathy::Transfer>,
    next: f64,
    step: usize,
    lights: Arc<AtomicU32>,
    pedal_age: u32,
}
impl Engine {
    #[cfg(test)]
    fn new(state: Setup, lights: Arc<AtomicU32>) -> Self {
        let start = scene::Cache::default().start(&state, &Plates::default());
        Self::prepared(state, lights, start)
    }

    fn prepared(state: Setup, lights: Arc<AtomicU32>, mut start: scene::Start) -> Self {
        let mut s = Self {
            mounted: 0,
            release: std::array::from_fn(|_| Release::default()),
            contacts: Contacts::new(&state),
            voices: start.voices,
            mics: std::array::from_fn(|_| Mics::new()),
            state,
            console: Console::default(),
            room: room::RoomSound::new(),
            transfer: Box::default(),
            transfer_fade: Transition::default(),
            next: 0.,
            step: 0,
            lights,
            pedal_age: u32::MAX,
        };
        s.route(&mut start.routes);
        s.console.settle(&state.play);
        s
    }
    fn route(&mut self, routes: &mut scene::Edit) {
        self.console.set(&self.state.kit, self.state.play.solos);
        routes.install(self);
    }
    fn change(&mut self, msg: Message) {
        let old_gap = self.state.kit.pieces[HAT].open;
        self.apply(msg.setup, gap_is_pedal_motion(msg.action));
        self.live_action(old_gap, msg.action);
    }
    fn live_action(&mut self, old_gap: f32, action: Option<Action>) {
        if let Some(action) = action {
            let duplicate = self.pedal_age <= 1920
                && old_gap <= 0.12
                && matches!(action, Action::Foot(speed) if self.voices[HAT].pedal_covers(speed));
            self.articulate(action, 0., duplicate);
        }
    }
    // Continuous controls share a single path for performance and
    // recorded input. No kit copy, routing rebuild or structural diff.
    fn touch(&mut self, touch: PlayingControls, motion: Option<PedalMotion>) {
        let old = PlayingControls::of(&self.state);
        if touch == old && motion.is_none() {
            return;
        }
        if touch.grips != old.grips {
            for (voice, pressure) in self.voices.iter_mut().zip(touch.grips) {
                voice.grip.set(pressure);
            }
            self.state.play.grips = touch.grips;
        }
        if let Some(m) = motion {
            self.voices[HAT].pedal(m.from, touch.opening, m.speed);
            self.pedal_age = 0;
        }
        self.state.kit.pieces[HAT].foot_pressure = touch.foot_pressure;
        if touch.opening != old.opening {
            let hat = &mut self.state.kit.pieces[HAT];
            hat.open = touch.opening;
            self.voices[HAT].aperture(self.release[HAT].playing(*hat));
        }
        self.contacts.control(touch, motion);
    }
    fn motion(&self, opening: f32, pedal: bool) -> Option<PedalMotion> {
        let from = self.state.kit.pieces[HAT].open;
        (pedal && from != opening).then(|| {
            let speed =
                ((opening - from).abs() * RATE / (self.pedal_age.min(4800) + 1) as f32 / 9.)
                    .min(1.);
            PedalMotion { from, speed }
        })
    }
    fn apply(&mut self, new: Setup, pedal: bool) {
        let controls = PlayingControls::of(&new);
        let mounted = std::mem::take(&mut self.mounted);
        if mounted & (1 << HAT) != 0 {
            // The prepared hat already has the new structure. Keep the
            // live gap for the initial contact, then move to the target.
            let hat = &mut self.state.kit.pieces[HAT];
            *hat = Piece {
                open: hat.open,
                ..new.kit.pieces[HAT]
            };
        }
        self.touch(controls, self.motion(controls.opening, pedal));
        let last = &self.state;
        if new.kit.present != last.kit.present
            || new.play.looping != last.play.looping
            || new.play.groove != last.play.groove
        {
            self.step = 0;
            self.next = 0.;
        }
        if new.kit == last.kit
            && new.play.solo == last.play.solo
            && new.play.solos == last.play.solos
        {
            self.state.play = new.play;
            return;
        }
        self.console.update(last, &new);
        self.update_voices(&new.kit, mounted);
        self.state = new;
    }

    fn update_voices(&mut self, kit: &Kit, mounted: u32) {
        let last = &self.state.kit;
        for (i, p) in kit.pieces.iter().enumerate() {
            if last.has(i) && !kit.has(i) {
                self.voices[i].retire();
                self.release[i].cancel(&mut self.voices[i], *p);
                debug_assert!(self.mics[i].history.quiet >= HISTORY);
            }
            debug_assert!(
                mounted & (1 << i) != 0 || p.same_construction(&last.pieces[i]),
                "unprepared drum construction for instrument {i}"
            );
        }
    }

    fn strike(&mut self, i: usize, r: f32, v: f32) {
        self.articulate(Action::Hit(i, r, v), 0., false);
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
        let source = self.capture(&mut buses);
        self.room.process(&self.mics, &mut buses);
        self.console.mix(buses, source, &self.state.play)
    }

    // Ring check reads this stage before the mix. It needs the shared
    // pressure histories, but no output dynamics or late room return.
    fn capture(&mut self, buses: &mut Levels) -> f32 {
        let drives = self.receive();
        let mut source = 0.;
        for i in (0..N).filter(|&i| self.state.kit.has(i)) {
            let drive = drives[i];
            let p = self.state.kit.pieces[i];
            let v = &mut self.voices[i];
            let fade = &mut self.release[i];
            let mut audio = v.frame(fade.playing(p), drive);
            if fade.active() {
                fade.render(v, &mut audio);
            }
            self.mics[i].capture(i, audio, v, buses);
            fade.finish(v, p, self.state.play.grips[i]);
            source += self.mics[i].raw;
        }
        source
    }
}
// One controlled hit from rest. Collect each instrument upstream of
// routed spill, faders, room reflections and the bus compressor.
pub(super) fn coupled_strike(
    kit: Kit,
    plates: Plates,
    mut play: Play,
    samples: usize,
    cancel: &std::sync::atomic::AtomicBool,
) -> Option<[Vec<f32>; N]> {
    play.looping = false;
    if cancel.load(Relaxed) {
        return None;
    }
    let setup = Setup { kit, play };
    let start = scene::Cache::default().start(&setup, &plates);
    let mut engine = Engine::prepared(setup, Default::default(), start);
    engine.articulate(play.repeat(), 0., false);
    let mut tracks = std::array::from_fn(|_| Vec::with_capacity(samples));
    for i in 0..samples {
        if i % 256 == 0 && cancel.load(Relaxed) {
            return None;
        }
        engine.capture(&mut Levels::default());
        for (track, mic) in tracks.iter_mut().zip(&engine.mics) {
            track.push(mic.monitor(play.bypass_mics));
        }
    }
    Some(tracks)
}

// Isolate the selected piece as in Focus. Trial strikes for the tuner
// have no live kit, room, UI queues or audio device.
pub(super) fn trial_strike(
    kit: &Kit,
    play: Play,
    plate: Option<&Arc<super::surface::construction::Solution>>,
) -> Vec<f32> {
    let id = play.selected;
    let piece = kit.pieces[id];
    let geometry = Geometry::new(kit);
    let mut voice = Voice::placed(id, piece, plate.cloned(), geometry.footprints[id]);
    voice.grip.set(play.grips[id]);
    Contact::resolve(&play, play.repeat(), 0., false).excite(&mut voice, piece);
    let mut mics = Mics::new();
    mics.current = Pickup::prepare(id, kit, &geometry);
    mics.current.listen(id, kit, play.solo, &[]);
    (0..HIT_SAMPLES)
        .map(|_| {
            let audio = voice.frame(piece, 0.);
            mics.capture(id, audio, &voice, &mut Levels::default());
            mics.monitor(play.bypass_mics)
        })
        .collect()
}

// 4 ms peak buckets retain the attack of a stick even at low UI frame rates.
pub struct Snapshot {
    pub plate: u64,
    pub id: usize,
    pub serial: u32,
    pub tick: u32,
    pub force: f32,
    pub strike: [f32; 3],
    pub patch: f32,
    pub shoulder: bool,
    pub pedal_rim: Option<u16>,
    pub field: super::surface::Field,
    pub wires: Option<super::voice::Positions>,
    pub brush: bool,
    pub sweep: Option<[f32; 3]>,
    pub cross_stick: bool,
    pub pressed: bool,
    pub stick_pose: Option<[f32; 2]>,
    pub tip_speed: f32,
    pub held: bool,
}
pub const HIT_SAMPLES: usize = 8192;
pub enum Trace {
    Attack(Reading),
    Sustain {
        serial: u32,
        id: usize,
        tick: u32,
        sample: f32,
    },
    Level {
        serial: u32,
        id: usize,
        block: usize,
        rms: f32,
    },
}

// One isolated RMS reading per 10 ms, including the attack. A selection
// change halfway through a block must never blend two different voices.
#[derive(Default)]
pub(super) struct Envelope {
    power: f32,
    next: Option<(usize, u32, u32)>,
}
impl Envelope {
    pub(super) fn push(&mut self, id: usize, serial: u32, tick: u32, sample: f32) -> Option<Trace> {
        const BLOCK: u32 = RATE as u32 / 100;
        if tick == 1 {
            self.power = 0.;
        } else if self.next != Some((id, serial, tick)) || tick > 10 * RATE as u32 {
            self.next = None;
            return None;
        }
        self.next = Some((id, serial, tick + 1));
        self.power += sample * sample;
        if !tick.is_multiple_of(BLOCK) {
            return None;
        }
        let rms = (std::mem::take(&mut self.power) / BLOCK as f32).sqrt();
        Some(Trace::Level {
            serial,
            id,
            block: (tick / BLOCK - 1) as usize,
            rms,
        })
    }
}

pub struct Reading {
    pub instrument: &'static str,
    pub raw: bool,
    pub pair: [f32; 2],
    pub tuning: f32,
    pub end: bool,
    pub serial: u32,
    pub id: usize,
    pub tick: u32,
    pub sample: f32,
    pub force: f32,
}
// Keep the attack dense enough to inspect impact, then decimate the
// remaining movement. Keep later rebounds at 6 kHz for buzz strokes.
fn capture_tick(tick: u32, pressed: bool) -> bool {
    match tick {
        1..=3072 => tick.is_multiple_of(2),
        3073..=16_384 if pressed => tick.is_multiple_of(8),
        3073..=24_000 => tick.is_multiple_of(48),
        24_001..=480_000 => tick.is_multiple_of(240),
        _ => false,
    }
}
// Keep model, trace, IR preparation and destruction off the desktop callback.
const CHUNK: usize = 128;
const MAX_RESERVE: usize = 3072;

// The producer can run ahead when computation spikes. A missed deadline
// also signals scheduler pressure, which can persist across many fast blocks.
// Only vary when the producer sleeps, never skip or retime samples.
struct Headroom {
    render: usize,
    protection: usize,
    gaps: u32,
}

impl Headroom {
    fn new(armed: bool, gaps: u32) -> Self {
        // MIDI arms before the first hit. Manual starts have to warm up.
        Self {
            render: if armed { 0 } else { 6 * CHUNK },
            protection: 0,
            gaps,
        }
    }

    fn extra(&self, looping: bool) -> usize {
        let minimum = if looping { 3 * CHUNK } else { 0 };
        self.render.max(self.protection).max(minimum)
    }

    fn observe(
        &mut self,
        render: std::time::Duration,
        interval: std::time::Duration,
        gaps: u32,
        frames: u64,
    ) {
        // A late wake can eat into the reserve even when rendering was fast.
        let late = (interval.as_secs_f32() * RATE) as usize;
        let cost = ((render.as_secs_f32() * RATE) as usize).max(late.saturating_sub(CHUNK));
        self.render = self.render.saturating_sub(1);
        if cost > CHUNK / 2 {
            self.render = self.render.max(4 * cost.min(3 * CHUNK));
        }
        if gaps != self.gaps {
            self.gaps = gaps;
            self.protection = (self.protection + 6 * CHUNK)
                .max(self.render + 3 * CHUNK)
                .min(MAX_RESERVE);
        } else if frames.is_multiple_of(4 * CHUNK as u64) {
            self.protection = self.protection.saturating_sub(1);
        }
    }
}

type MeterFrame = (f32, Levels, [f32; CHANNELS]);
pub struct OutputPeak {
    pub pre: f32,
    pub sent: [f32; 2],
}
struct Update {
    message: Message,
    banks: Option<Banks>,
}

struct Stream {
    replay: Option<Replay>,
    midi: super::pads::Link,
    tap: super::take::Tap,
    trace: rtrb::Producer<Trace>,
    envelope: Envelope,
    raw_trace: bool,
    motion: rtrb::Producer<Snapshot>,
    last_motion: Option<(usize, u32, u32)>,
    scope: rtrb::Producer<MeterFrame>,
    frames: u64,
    engine: Engine,
    rx: rtrb::Consumer<Update>,
    recycle: rtrb::Producer<Banks>,
}
impl Iterator for Stream {
    type Item = [f32; 2];
    fn next(&mut self) -> Option<Self::Item> {
        self.engine.contacts.begin(&self.engine.state);
        if self.rx.is_abandoned() {
            self.engine.console.transport_gain -= 1. / 240.;
            if self.engine.console.transport_gain <= 0. {
                return None;
            }
        } else {
            self.dispatch_inputs();
        }
        let output = self.engine.frame();
        self.monitor_selected();
        self.frames += 1;
        if self.frames.is_multiple_of(192) && !self.scope.is_full() {
            let console = &mut self.engine.console;
            let levels = std::mem::take(&mut console.peaks);
            let _ = self.scope.push((
                std::mem::take(&mut console.pre_peak),
                levels,
                console.reductions(),
            ));
        }
        self.tap.write_input(output, &self.engine.contacts);
        Some(output)
    }
}

impl Stream {
    fn monitor_selected(&mut self) {
        let id = self.engine.state.play.selected;
        let v = &self.engine.voices[id];
        let tick = v.age();
        // Switching while a note rings should never splice two sources
        // with different levels and arrival times into one measured hit.
        if tick == 1 {
            self.raw_trace = self.engine.state.play.bypass_mics;
        }
        let sample = self.engine.mics[id].monitor(self.raw_trace);
        let length = if v.pressed() {
            2 * HIT_SAMPLES
        } else {
            HIT_SAMPLES
        } as u32;
        if tick <= length {
            let _ = self.trace.push(Trace::Attack(Reading {
                instrument: self.engine.state.kit.label(id),
                raw: self.raw_trace,
                pair: self.engine.mics[id].pair,
                tuning: if tick == 1 {
                    let p = self.engine.state.kit.pieces[id];
                    if let Some(b) = p.build {
                        v.zone_fundamental(b)
                    } else {
                        p.pitch(id)
                    }
                } else {
                    0.
                },
                end: tick == length,
                serial: v.serial,
                id,
                tick,
                sample,
                force: v.force,
            }));
        } else if tick <= 10 * RATE as u32 {
            // The same bounded queue and time limit as the decay trace.
            // Capturing a tail never allocates or blocks the renderer.
            let _ = self.trace.push(Trace::Sustain {
                serial: v.serial,
                id,
                tick,
                sample,
            });
        }
        if let Some(level) = self.envelope.push(id, v.serial, tick, sample) {
            let _ = self.trace.push(level);
        }
        let settled = tick == u32::MAX;
        let final_tick = self
            .last_motion
            .filter(|&(i, s, _)| settled && id == i && s == v.serial);
        if capture_tick(tick, v.pressed()) || final_tick.is_some() {
            let tick = final_tick.map_or(tick, |(_, _, t)| t + 1);
            if self
                .motion
                .push(Snapshot {
                    plate: v.construction.as_ref().map_or(0, |s| s.serial),
                    id,
                    serial: v.serial,
                    tick,
                    force: v.force,
                    strike: v.strike,
                    patch: v.patch,
                    shoulder: v.shoulder,
                    pedal_rim: v.pedal_rim,
                    field: v.field(),
                    wires: v.wire_positions(),
                    held: self.engine.state.kit.pieces[id].buried,
                    brush: v.brushing(),
                    sweep: v.sweep_patch(),
                    cross_stick: v.cross_stick,
                    pressed: v.pressed(),
                    stick_pose: v.stick_pose(),
                    tip_speed: v.tip_speed(),
                })
                .is_ok()
            {
                self.last_motion = (!settled).then_some((id, v.serial, tick));
            }
        }
    }

    // Preserve every queued gesture. MIDI owns the live contacts even
    // when a concurrent mixer or tuning edit supplies a new kit.
    fn dispatch_inputs(&mut self) {
        if !self.rx.is_empty()
            && !self.recycle.is_full()
            && let Ok(overlay) = self.midi.controls()
            && let Ok(Update {
                message: mut msg,
                banks,
            }) = self.rx.pop()
        {
            if let Some(mut banks) = banks {
                self.engine.mount(&mut banks, &msg.setup.kit);
                // Sole writer, with a reserved slot before consuming input.
                let result = self.recycle.push(banks);
                debug_assert!(result.is_ok());
            }
            if let Some(update) = overlay {
                update.apply(&mut msg.setup.kit, &mut msg.setup.play);
            }
            if let Some(replay) = &mut self.replay {
                replay.dispatch(&mut self.engine, msg);
            } else {
                self.engine.change(msg);
            }
        }
        let engine = &mut self.engine;
        self.midi
            .drain::<{ performance::INPUT_BURST }>(self.frames, |update| {
                if let Some(replay) = &mut self.replay {
                    let mut setup = engine.state;
                    update.apply(&mut setup.kit, &mut setup.play);
                    replay.dispatch(
                        engine,
                        Message {
                            setup,
                            action: update.action,
                        },
                    );
                    return;
                }
                let old = engine.state.kit.pieces[HAT].open;
                let control = PlayingControls {
                    opening: update.gap,
                    foot_pressure: engine.state.kit.pieces[HAT].foot_pressure,
                    grips: update.pressure,
                };
                let pedal = gap_is_pedal_motion(update.action);
                engine.touch(control, engine.motion(update.gap, pedal));
                if let Some(selected) = update.selected(engine.state.kit.gm_mask()) {
                    engine.state.play.selected = selected;
                }
                engine.live_action(old, update.action);
            });
        if let Some(replay) = &mut self.replay {
            replay.advance(engine, None);
        }
    }

    fn render(mut self, gaps: Arc<AtomicU32>) {
        use std::time::{Duration, Instant};
        let Some(mut output) = output::Output::open(gaps.clone()) else {
            return;
        };
        // A stop during device negotiation cancels the queued first hit.
        if self.rx.is_abandoned() {
            return;
        }
        let mut headroom = Headroom::new(self.midi.enabled(), gaps.load(Relaxed));
        let mut last_write = Instant::now();
        let mut block = [[0.; 2]; CHUNK];
        loop {
            let extra = headroom.extra(self.engine.state.play.looping);
            match output.ready(extra, &gaps) {
                None => return,
                Some(false) => {
                    let timeout = if self.rx.is_abandoned() { 30 } else { 1500 };
                    if last_write.elapsed() > Duration::from_millis(timeout) {
                        return;
                    }
                    std::thread::sleep(Duration::from_micros(500));
                    continue;
                }
                Some(true) => {}
            }
            let start = Instant::now();
            for i in 0..CHUNK {
                let Some(frame) = self.next() else {
                    output.write(&block[..i]);
                    output.drain();
                    return;
                };
                block[i] = frame;
            }
            if !output.write(&block) {
                return;
            }
            let now = Instant::now();
            headroom.observe(
                now - start,
                now - last_write,
                gaps.load(Relaxed),
                self.frames,
            );
            last_write = now;
        }
    }
}
#[derive(Default)]
pub struct Audio {
    pub replay: Option<Replay>,
    pub replay_position: Option<Arc<std::sync::atomic::AtomicUsize>>,
    pub midi: super::pads::Link,
    pub input: super::take::Input,
    pub trace: Option<rtrb::Consumer<Trace>>,
    pub motion: Option<rtrb::Consumer<Snapshot>>,
    scope: Option<rtrb::Consumer<MeterFrame>>,
    pub meters: Levels,
    pub reductions: [f32; CHANNELS],
    pub peaks: std::collections::VecDeque<OutputPeak>,
    activity: Option<std::time::Instant>,
    tx: Option<rtrb::Producer<Update>>,
    plates: Plates,
    scene: scene::Cache,
    retired: Option<rtrb::Consumer<Banks>>,
    last: Option<Setup>,
    pub lights: Arc<AtomicU32>,
    pub error: Option<&'static str>,
    pub gaps: Arc<AtomicU32>,
}
impl Audio {
    pub fn release_midi(&mut self) {
        self.midi.disconnect();
        // The producer may have received a grip or pedal change since
        // the last UI frame. Always send the physical controls again.
        self.last = None;
    }
    pub fn stop(&mut self) {
        self.midi.disconnect();
        if self.tx.is_some() || self.error.is_some() || self.replay.is_some() {
            *self = Self::default();
        }
    }
    pub fn output_failed(&self) -> bool {
        self.error.is_some() && self.tx.is_none()
    }
    pub fn pending(&self) -> bool {
        self.scope.is_some() && self.peaks.is_empty()
    }
    pub fn poll(&mut self) -> bool {
        // Replay ends on the render thread, independently of the Takes drawer.
        if self.replay_position.as_ref().is_some_and(|position| {
            position.load(Relaxed) == usize::MAX || Arc::strong_count(position) == 1
        }) {
            self.replay_position = None;
        }
        if let Some(retired) = &mut self.retired {
            while retired.pop().is_ok() {}
        }
        let Some(rx) = &mut self.scope else {
            return false;
        };
        if rx.is_abandoned() {
            self.stop();
            self.error = Some("Audio output unavailable · strike again to retry");
            return false;
        }
        if self.replay_position.is_some() {
            self.activity = Some(std::time::Instant::now());
        }
        if !self.input.recording()
            && !self.midi.enabled()
            && self.activity.is_some_and(|t| t.elapsed().as_secs() > 12)
        {
            self.stop();
            return false;
        }
        while let Ok((peak, levels, reduction)) = rx.pop() {
            self.reductions = reduction;
            for (channel, amps) in self.meters.iter_mut().zip(levels) {
                for (v, x) in channel.iter_mut().zip(amps) {
                    *v = (*v * 0.986).max(x);
                }
            }
            if self.peaks.len() >= 500 {
                self.peaks.pop_front();
            }
            self.peaks.push_back(OutputPeak {
                pre: peak,
                sent: levels[MASTER],
            });
        }
        true
    }
    fn start(&mut self, setup: Setup, action: Option<Action>) -> Result<(), &'static str> {
        let (mut tx, rx) = rtrb::RingBuffer::new(exchange::QUEUE);
        let (recycle, retired) = rtrb::RingBuffer::new(exchange::QUEUE + 1);
        self.retired = Some(retired);
        let (scope, peaks) = rtrb::RingBuffer::new(512);
        let (motion, frames) = rtrb::RingBuffer::new(2048);
        let (trace, samples) = rtrb::RingBuffer::new(HIT_SAMPLES * 2);
        // The first event can itself be a pedal movement. Start with
        // the previous gap so it produces the same impulse as a warm stream.
        let mut initial = setup;
        if let Some(Action::Pedal { from }) = action {
            initial.kit.pieces[HAT].open = from;
        }

        let render_gaps = self.gaps.clone();
        let midi = self.midi.clone();
        let tap = self.input.connect();
        let replay = self.replay.take();
        let lights = self.lights.clone();
        let start = self.scene.start(&initial, &self.plates);
        let _ = tx.push(Update {
            message: Message { setup, action },
            banks: None,
        });
        std::thread::Builder::new()
            .name("drum-kit".into())
            .spawn(move || {
                Stream {
                    replay,
                    midi,
                    tap,
                    trace,
                    envelope: Envelope::default(),
                    raw_trace: false,
                    motion,
                    last_motion: None,
                    scope,
                    frames: 0,
                    engine: Engine::prepared(initial, lights, start),
                    rx,
                    recycle,
                }
                .render(render_gaps);
            })
            .map_err(|_| "Could not start drum renderer")?;
        self.tx = Some(tx);
        self.motion = Some(frames);
        self.trace = Some(samples);
        self.scope = Some(peaks);

        self.last = Some(setup);
        self.activity = Some(std::time::Instant::now());
        Ok(())
    }
    fn wake(&mut self, setup: Setup, action: Option<Action>, plates: &Plates) {
        // Background edits may update the next sound, but only an
        // explicit strike should retry a failed output connection.
        let active = self.replay.is_some() || setup.play.looping || self.midi.enabled();
        if action.is_none() && (!active || self.error.is_some()) {
            return;
        }
        self.plates = plates.clone();
        self.error = self.start(setup, action).err();
    }

    pub fn send(&mut self, kit: Kit, play: Play, action: Option<Action>, plates: &Plates) {
        let setup = Setup { kit, play };
        let Some(tx) = &mut self.tx else {
            return self.wake(setup, action, plates);
        };
        if action.is_some()
            || play.looping
            || self
                .last
                .is_some_and(|s| s.kit.pieces[HAT].open != kit.pieces[HAT].open)
        {
            self.activity = Some(std::time::Instant::now());
        }
        let changed = self.plates != *plates;
        if !changed && action.is_none() && self.last == Some(setup) {
            return;
        }
        if tx.is_full() {
            self.error = Some("Audio queue full");
            return;
        }
        let banks = self.scene.update(&setup, &self.plates, plates);
        let update = Update {
            message: Message { setup, action },
            banks,
        };
        if tx.push(update).is_err() {
            self.error = Some("Audio queue full");
            return;
        }
        if changed {
            self.plates = plates.clone();
        }
        self.error = None;
        self.last = Some(setup);
    }
}

#[cfg(test)]
pub(super) fn offline_bar(tap: &mut super::take::Tap) -> Vec<[f32; 2]> {
    let mut state = Setup::default();
    state.play.looping = true;
    state.play.bpm = 120.;
    state.play.feel = 0.; // Exact grid for the one-bar export fixture.
    let mut engine = Engine::new(state, Default::default());
    (0..2 * RATE as usize)
        .map(|_| {
            engine.contacts.begin(&engine.state);
            let frame = engine.frame();
            tap.write_input(frame, &engine.contacts);
            frame
        })
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod timing;
