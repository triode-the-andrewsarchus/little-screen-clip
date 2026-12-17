//! One bounded, sample-clocked kit. No file I/O, locks, per-hit allocation
//! or device discovery on the mixer callback.
mod console;
mod room;
use super::{
    model::*,
    surface::{Buzz, bed_pickup, construction::Plates},
    voice::{RATE, Scatter, Voice},
};
pub use console::Incidence;
use console::{Console, Levels, Spill};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};
mod output;
mod pattern;
pub(super) mod performance;
pub use pattern::{Pattern, Stroke};
use performance::{Contacts, Replay};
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
            percussion: false,
            grips: [0; N],
        }
    }
}
#[derive(Clone, Copy)]
pub enum Action {
    Hit(usize, f32, f32),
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
    lateral: f32,
}

impl Overhead {
    // Match the geometric pickup displayed in the mixer to the direct
    // sound path. Cap near-field gain for unusually low stands.
    pub fn gain(self, send: f32) -> f32 {
        send * 74. / self.distance.max(40.) * self.response
    }
}

pub fn overheads(i: usize, k: &Kit) -> [Overhead; 2] {
    let [x, y] = k.positions.0[i];
    let height = k.height - if metal(i) { 30. } else { 0. };
    let (sin, cos) = (0.5 * k.bar.angle.to_radians()).sin_cos();
    [-1., 1.].map(|side| {
        let dx = (x - 0.5) * 180. - k.bar.offset - side * k.spread * 0.5;
        let distance = (height.powi(2) + dx.powi(2) + ((y - 0.36) * 180.).powi(2)).sqrt();
        let incidence = (cos * height + side * sin * dx) / distance;
        Overhead {
            distance,
            response: k.bar.pattern.response(incidence),
            lateral: dx / distance,
        }
    })
}

// Direct impact weight for overheads and off-drum kick pickup.
const DISTANT_IMPACT: f32 = 1.1;

#[derive(Default, Clone, Copy)]
struct Tap {
    delay: usize,
    level: [f32; 2],
    bright: f32,
    focus: f32,
    bow: f32,
    cancellation: f32,
    rear: f32,
    rear_delay: usize,
}
impl Scatter {
    // Matched delay sums retain the geometric arrival difference at low frequencies.
    fn set(&mut self, span: f32, near: bool, kick: bool) {
        // Span is the projected rim-to-centre path difference in samples.
        // Bound the feedback at small spacings and blend to coincident.
        self.wet = (span / 4.).min(1.);
        self.gain = (1. - 0.44 * span / 20.).clamp(0.56, 0.9);
        self.delays = match (kick, near) {
            // Wider separations around the kick's lower click band.
            (true, true) => [8, 13, 15, 17],
            (true, false) => [4, 7, 12, 30],
            (false, true) => [4, 9, 15, 22],
            (false, false) => [5, 7, 14, 24],
        };
        if self.wet == 0. {
            self.clear();
        }
    }
}

// Opposite stage corners, including stand height, are under 225 cm
// apart (315 samples at 48 kHz). Mic paths use the longer history below.
const PRESSURE_HISTORY: usize = 512;

struct Mics {
    raw: f32,
    direct: f32,
    close_gain: [f32; 2],
    capsule_gain: [f32; 2],
    wire_focus: f32,
    lower_head: f32,
    pair: [f32; 2],
    bass: [f32; 5],
    corner: f32,
    lift: [f32; 2],
    taps: [Tap; 4],
    early: room::Early,
    scatter: [Scatter; 2],
    quiet: usize,
    spill: Vec<(usize, Spill)>,
    pressure: Box<[[f32; 2]; PRESSURE_HISTORY]>,
    line: Vec<[f32; 6]>,
    pos: usize,
}
impl Mics {
    fn new() -> Self {
        Self {
            raw: 0.,
            direct: 0.,
            close_gain: [0.; 2],
            capsule_gain: [0.; 2],
            wire_focus: 0.,
            lower_head: 0.,
            pair: [0.; 2],
            bass: [0.; 5],
            corner: 0.,
            lift: [0.; 2],
            taps: Default::default(),
            early: Default::default(),
            scatter: Default::default(),
            quiet: 4096,
            // Two capsules per destination. Rerouting never grows this buffer.
            spill: Vec::with_capacity(2 * N),
            pressure: Box::new([[0.; 2]; PRESSURE_HISTORY]),
            line: vec![[0.; 6]; 4096],
            pos: 0,
        }
    }
    // This buffer holds the raw radiation, upstream of all microphone processing.
    fn retire(&mut self) {
        for path in &mut self.scatter {
            path.clear();
        }
        self.pressure.fill([0.; 2]);
        self.line.fill([0.; 6]);
        self.bass.fill(0.);
        self.raw = 0.;
        self.direct = 0.;
        self.pair = [0.; 2];
    }
    fn pressure(&self, delay: usize) -> f32 {
        self.wave(delay)[0]
    }
    fn wave(&self, delay: usize) -> [f32; 2] {
        debug_assert!((1..=PRESSURE_HISTORY).contains(&delay));
        self.pressure[self.pos.wrapping_sub(delay) % PRESSURE_HISTORY]
    }
    fn set(&mut self, i: usize, k: &Kit, solo: usize) {
        let p = k.pieces[i].close_mic();
        let under = p.underside();
        self.wire_focus = if i == SNARE {
            bed_pickup(under) - 1.
        } else {
            0.
        };
        self.lift = [p.bass_lift(), under.bass_lift()];
        let sends = k.channels[i];
        let paths = overheads(i, k);
        let distances = paths.map(|path| path.distance);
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
                bow: 0.,
                cancellation: 0.,
                rear: 0.,
                rear_delay: 0,
                focus: match n {
                    0 => 1. / (1. + p.close / (p.size * 1.27)),
                    1 => 1. / (1. + p.under.distance / (p.size * 1.27)),
                    _ => 0.,
                },
            };
        };
        // Keep both capsules available before the pair's level and polarity
        // controls, including a mic currently turned all the way down.
        self.capsule_gain = [
            near * p.polar.response(p.axis_cosine()) * if p.inside.is_some() { -1. } else { 1. },
            -under.polar.response(under.axis_cosine()) * (10. / (4. + p.under.distance)).sqrt(),
        ];
        add(
            0,
            1,
            p.close,
            p.level * self.capsule_gain[0],
            0.28 + 0.68 * p.radial + 0.45 * p.angle.to_radians().cos(),
            pan,
        );
        let back = p.under.distance + p.shell_cm();
        add(
            1,
            2,
            back,
            p.bottom * self.capsule_gain[1] * if p.invert { -1. } else { 1. },
            match kind(i) {
                SNARE => 2.1,
                KICK => 1.,
                _ => 0.21,
            },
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
                paths[side].gain(k.overhead * sends.overhead),
                DISTANT_IMPACT,
                stereo,
            );
        }
        if i == RIDE {
            // Measured bow transients favour the nearer overhead, then
            // spread out. Normalize the directional part for equal power.
            let [l, r] = distances.map(|d| 1. / d.max(40.));
            let bias = (2.64 * (r - l) / (r + l)).clamp(-0.5, 0.5);
            let norm = l.hypot(r) / ((1. - bias) * l).hypot((1. + bias) * r);
            self.taps[2].bow = (1. - bias) * norm - 1.;
            self.taps[3].bow = (1. + bias) * norm - 1.;
        }
        if !percussion(i) {
            self.overhead_paths(i, k, paths);
        }
        self.early.set(i, k);
        self.spill.clear();
        for dest in 0..N {
            for bottom in [false, true] {
                if let Some(path) = Spill::between(i, dest, k, solo, bottom) {
                    self.spill.push((dest, path));
                }
            }
        }
    }
    fn overhead_paths(&mut self, i: usize, k: &Kit, paths: [Overhead; 2]) {
        // The microphones see different regions of the same moving
        // surface. Project one radius onto their two sight lines.
        let aperture = (paths[0].lateral - paths[1].lateral).abs();
        let dx = (k.positions.0[i][0] - 0.5) * 180. - k.bar.offset;
        if kind(i) == KICK && aperture == 0. {
            // When collapsing a spaced pair, discard the old side signal.
            self.bass[3] = 0.5 * (self.bass[3] + self.bass[4]);
            self.bass[4] = self.bass[3];
        }
        let radius = k.pieces[i].size * 1.27;
        let span = radius * RATE / 34300. * aperture;
        for (side, path) in self.scatter.iter_mut().enumerate() {
            let near = side == usize::from(dx > 0.);
            path.set(span, near, kind(i) == KICK);
            if kind(i) == KICK {
                // The lowest mode radiates mainly along the drum axis.
                // Concentric rings contribute even over the side of the drum.
                let dy = (k.positions.0[i][1] - 0.36) * 180.;
                let tap = &mut self.taps[side + 2];
                tap.cancellation = 1. - dy.abs() / paths[side].distance;
                // The far head provides a second view of the impact.
                let difference = aperture.min(1.);
                tap.rear = if near { difference } else { -difference };
            } else if i == SNARE {
                // Less coherent bass off the head axis. The partial
                // cancellation and impact level are fitted to close/OH pairs.
                let distance = paths[side].distance;
                let tap = &mut self.taps[side + 2];
                tap.cancellation = 1. - 0.40 * k.height / distance;
                tap.bright = 1.04;
                // Shortest path from the wire bed centre around the hoop.
                // Use the underside radiation before close-mic processing.
                let horizontal = (distance.powi(2) - k.height.powi(2)).max(0.).sqrt();
                let extra = k.pieces[i].shell_cm() + radius + (horizontal - radius).hypot(k.height)
                    - distance;
                tap.rear_delay = (extra * RATE / 34300.).round() as usize;
                tap.rear = 0.62;
            } else if i == HAT {
                // A tip collision projects most strongly along the
                // cymbal axis. Leave the edge wash on the diffuse path.
                self.taps[side + 2].bow = (k.height - 30.) / paths[side].distance;
            } else if tom(i) {
                // Distant tom mics pick up much less of the coherent low
                // head motion than close capsules. Roll off below ka ≈ 1.
                self.taps[side + 2].cancellation = 1.;
            }
        }
        self.corner = if kind(i) < HAT {
            1. - (-34300. / (RATE * radius)).exp()
        } else {
            0.
        };
    }
    // Focus, trial strikes and Ring check use the same pre-mixer tap.
    fn monitor(&self, raw: bool) -> f32 {
        if raw {
            self.raw * console::SOURCE_GAIN
        } else {
            self.direct * console::INPUT_GAIN
        }
    }

    fn capture(&mut self, id: usize, [body, detail]: [f32; 2], source: &Voice, buses: &mut Levels) {
        self.raw = body + detail;
        // Store each close projection at emission, before its flight delay.
        // Only the underside capsule hears local variation across the wires.
        // The room and overheads always receive the same radiated pressure.
        let mut close = |i: usize, sound: f32| {
            let tap = self.taps[i];
            let mut head = body + (source.local[i] - body) * tap.focus;
            if id == SNARE && i == 1 {
                // The bottom skin averages the short waves arriving from
                // the batter. Fit the rolloff near 1 kHz on a 14" snare.
                // Coil radiation originates here and bypasses this loss.
                self.lower_head += (3.2 * self.corner).min(1.) * (head - self.lower_head);
                if self.lower_head.abs() < 1e-20 {
                    self.lower_head = 0.;
                }
                head = self.lower_head;
            }
            head + sound * tap.bright
        };
        let radiation = [
            body,
            detail,
            close(0, detail),
            close(
                1,
                source.under_detail + self.wire_focus * source.wire_pressure,
            ),
            source.under_detail,
            source.bow_onset,
        ];
        if radiation == [0.; 6] {
            // Once the entire circular history is empty, its position is
            // immaterial. Keep the proximity filters alive through the tail.
            if self.quiet >= self.line.len() && self.bass.iter().all(|v| v.abs() < 1e-20) {
                self.bass = [0.; 5];
                self.direct = 0.;
                self.pair = [0.; 2];
                return;
            }
            self.quiet = self.quiet.saturating_add(1);
        } else {
            self.quiet = 0;
        }
        // All sympathetic paths read the same source at different delays.
        let pressure = (body + 0.22 * detail).clamp(-1., 1.);
        // The early wave at a neighbouring tom depends on acceleration.
        // Its scale and the 120 ms taper are estimates from close captures.
        let front = if kind(id) < HAT {
            // The kick's low-band energy arrives earlier than the toms'.
            // A shorter pulse limits coherent buildup close to unison.
            let attack = source.onset().powi(2);
            let weight = match kind(id) {
                KICK => 6. * attack.powi(4),
                SNARE => 0.30 * attack,
                _ => attack,
            };
            weight * (pressure - self.pressure(1))
        } else {
            0.
        };
        self.pressure[self.pos % PRESSURE_HISTORY] = [pressure, front];
        self.line[self.pos] = radiation;
        // Store the low component once at emission. Use the same history
        // slot as the ride's bow onset. Its delay tracks each overhead.
        if kind(id) == KICK {
            // Use only the translation mode for directional cancellation.
            // Filtering the whole kick also removed its higher rings.
            self.line[self.pos][5] = body - source.kick_overtones;
        } else if self.corner > 0. {
            self.bass[2] += (body - self.bass[2]) * self.corner;
            self.line[self.pos][5] = self.bass[2];
        }
        self.early.feed(self, &mut buses[ROOM]);
        for (dest, path) in &self.spill {
            path.feed(self, &mut buses[*dest]);
        }
        self.capture_pair(&mut buses[id]);
        self.capture_overheads(id, &mut buses[OVERHEAD]);
        self.pos = (self.pos + 1) & 4095;
    }

    fn capture_pair(&mut self, bus: &mut [f32; 2]) {
        self.direct = 0.;
        for (i, t) in self.taps[..2].iter().enumerate() {
            let mut sample = self.line[self.pos.wrapping_sub(t.delay) & 4095][2 + i];
            self.bass[i] += (sample - self.bass[i]) * 0.02073;
            sample += self.lift[i] * self.bass[i];
            self.direct += sample * self.close_gain[i];
            self.pair[i] = sample * self.capsule_gain[i];
            bus[0] += sample * t.level[0];
            bus[1] += sample * t.level[1];
        }
    }

    fn capture_overheads(&mut self, id: usize, bus: &mut [f32; 2]) {
        // One tap per side. Scatter only the impact on drums, leaving
        // the pitched head's first arrival at the geometric delay.
        for (side, t) in self.taps[2..].iter().enumerate() {
            let [low, hi, _, _, back, directional] =
                self.line[self.pos.wrapping_sub(t.delay) & 4095];
            let scatter = &mut self.scatter[side];
            let sample = if metal(id) {
                scatter.phase(low + (hi + t.bow * directional) * t.bright, self.pos)
            } else {
                let rear = if t.rear_delay == 0 {
                    back
                } else {
                    self.line[self.pos.wrapping_sub(t.delay + t.rear_delay) & 4095][4]
                };
                let click = t.bright * (hi + t.rear * rear);
                let body = low - t.cancellation * directional;
                let head = if kind(id) == KICK {
                    // Convert the projected head velocity to far-field
                    // pressure. Below ka = 1 the radiation falls at
                    // 6 dB/octave, in addition to the off-axis loss.
                    // The gain is fitted to close/overhead recordings.
                    let bass = &mut self.bass[3 + side];
                    *bass += self.corner * (body - *bass);
                    1.45 * (body - *bass)
                } else {
                    body
                };
                head + scatter.phase(click, self.pos)
            };
            bus[side] += sample * t.level[side];
        }
    }
}
struct Engine {
    plates: Option<Plates>,
    contacts: Contacts,
    state: Setup,
    console: Console,
    room: room::Tail,
    overhead: room::OverheadField,
    voices: [Voice; N],
    mics: [Mics; N],
    transfer: [[(usize, f32); N]; N],
    next: f64,
    step: usize,
    lights: Arc<AtomicU32>,
    pedal_age: u32,
}
impl Engine {
    fn new(state: Setup, lights: Arc<AtomicU32>) -> Self {
        let mut s = Self {
            plates: None,
            contacts: Contacts::default(),
            voices: std::array::from_fn(|i| {
                let mut voice = Voice::new(i, state.kit.pieces[i]);
                voice.grip.set(state.play.grips[i]);
                voice
            }),
            mics: std::array::from_fn(|_| Mics::new()),
            state,
            console: Console::default(),
            room: room::Tail::new(),
            overhead: room::OverheadField::new(),
            transfer: [[(1, 0.); N]; N],
            next: 0.,
            step: 0,
            lights,
            pedal_age: u32::MAX,
        };
        s.route();
        s.console.settle(&state.play);
        s
    }
    fn route(&mut self) {
        let k = &self.state.kit;
        self.room.set(k, self.state.play.solo);
        self.overhead.set(k, self.state.play.solo);
        self.console.set(k, self.state.play.solos);
        for (i, m) in self.mics.iter_mut().enumerate() {
            m.set(i, k, self.state.play.solo);
            for (j, g) in self.transfer[i].iter_mut().enumerate() {
                let [x, y, z] = k.positions.relative_cm(i, j);
                let cm = x.hypot(y).hypot(z);
                *g = if i == j || percussion(i) != percussion(j) || !k.has(i) || !k.has(j) {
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
    fn install(&mut self, plates: Plates) {
        for (id, v) in self
            .voices
            .iter_mut()
            .enumerate()
            .filter(|(id, _)| metal(*id))
        {
            let old = self.plates.as_ref().map_or(0, |p| p.serial(id));
            if old != plates.serial(id) {
                v.install(plates.get(id).cloned(), self.state.kit.pieces[id]);
                self.mics[id].retire();
            }
        }
        // Release the previous set only after the last voice has stopped
        // borrowing it. The producer retains a reference until then.
        self.plates = Some(plates);
    }
    fn change(&mut self, msg: Message) {
        let old_gap = self.state.kit.pieces[HAT].open;
        self.apply(msg.setup, !matches!(msg.action, Some(Action::Foot(_))));
        if let Some(action) = msg.action {
            let duplicate = self.pedal_age <= 1920
                && old_gap <= 0.12
                && matches!(action, Action::Foot(speed) if self.voices[HAT].pedal_covers(speed));
            self.articulate(action, 0., duplicate);
        }
    }
    fn apply(&mut self, new: Setup, pedal: bool) {
        // Pedal motion changes the mechanics and radiation at the two
        // plates, not the stand, capsules or propagation paths. Do this
        // before the structural comparison, including on take playback.
        let hat = new.kit.pieces[HAT];
        if hat.open != self.state.kit.pieces[HAT].open {
            if pedal {
                self.pedal(hat.open);
            }
            self.state.kit.pieces[HAT].open = hat.open;
            if hat == self.state.kit.pieces[HAT] {
                self.voices[HAT].aperture(hat);
            }
        }
        let last = &self.state;
        if new.play.grips != last.play.grips {
            for (voice, pressure) in self.voices.iter_mut().zip(new.play.grips) {
                voice.grip.set(pressure);
            }
        }
        if new.kit.present != last.kit.present
            || new.play.looping != last.play.looping
            || new.play.groove != last.play.groove
        {
            self.step = 0;
            self.next = 0.;
        }
        if new.kit != last.kit
            || new.play.solo != last.play.solo
            || new.play.solos != last.play.solos
        {
            for (i, p) in new.kit.pieces.iter().enumerate() {
                if last.kit.has(i) && !new.kit.has(i) {
                    self.voices[i].retire();
                    self.mics[i].retire();
                }
                if *p != last.kit.pieces[i] {
                    self.voices[i].configure(*p);
                }
            }
            self.state = new;
            self.route();
        } else {
            self.state.play = new.play;
        }
    }
    fn articulate(&mut self, action: Action, offset: f32, duplicate: bool) {
        let target = match action {
            Action::Hit(i, ..) | Action::Choke(i) => Some(i),
            Action::Sweep { .. } => Some(self.state.play.selected),
            _ => None,
        };
        if target.is_some_and(|i| !self.state.kit.has(i)) {
            return;
        }
        self.contacts.add(action, offset, duplicate);
        let angle = |id: usize| self.state.play.angle[id] + offset;
        let id = match action {
            Action::Sweep { speed } => {
                let play = self.state.play;
                let i = play.selected;
                self.voices[i].sweep(
                    self.state.kit.pieces[i],
                    play.radius[i],
                    angle(i),
                    play.strength,
                    speed,
                );
                i
            }
            Action::Circle { phase } => {
                self.brush_circle(phase);
                return;
            }
            Action::BrushTap { radius, velocity } => {
                let mut snare = self.state.kit.pieces[SNARE];
                snare.stick = snare.stick.max(BRUSH);
                self.voices[SNARE].hit(snare, radius, velocity, offset);
                SNARE
            }
            Action::Hit(i, r, v) => {
                self.voices[i].hit(self.state.kit.pieces[i], r, v, angle(i));
                i
            }
            Action::Press(buzz, radius, velocity) => {
                self.voices[SNARE].buzz(
                    self.state.kit.pieces[SNARE],
                    radius,
                    velocity,
                    angle(SNARE),
                    buzz,
                );
                SNARE
            }
            Action::Rim { side, velocity } => {
                self.voices[SNARE].rim(self.state.kit.pieces[SNARE], side, velocity, angle(SNARE));
                SNARE
            }
            Action::Shoulder(radius, velocity) => {
                let mut piece = self.state.kit.pieces[HAT];
                if piece.stick < 4 {
                    piece.tip = SHOULDER;
                }
                self.voices[HAT].hit(piece, radius, velocity, angle(HAT));
                HAT
            }
            Action::Foot(speed) => {
                // Some controllers emit a chick alongside their final CC4.
                if !duplicate {
                    self.voices[HAT].foot(speed);
                }
                HAT
            }
            Action::Choke(i) => {
                self.voices[i].choke();
                return;
            }
            Action::Pedal { .. } => return,
        };
        self.lights.fetch_or(1 << id, Relaxed);
    }
    fn pedal(&mut self, o: f32) {
        let old = self.state.kit.pieces[HAT].open;
        let speed = ((o - old).abs() * RATE / (self.pedal_age.min(4800) + 1) as f32 / 9.).min(1.);
        self.voices[HAT].pedal(old, o, speed);
        self.pedal_age = 0;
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
        for i in TOMS.into_iter().filter(|&i| self.state.kit.has(i)) {
            let pulse: f32 = self.transfer[i]
                .iter()
                .zip(&self.mics)
                .map(|(&(delay, gain), source)| gain * source.wave(delay)[1])
                .sum();
            if pulse != 0. {
                self.voices[i].tom_pulse(pulse);
            }
        }
        let mut source = 0.;
        let mut kick = [0.; 2];
        // Both kicks feed the same reflection field, each from its own position.
        let order = [KICK, LEFT_KICK]
            .into_iter()
            .chain((1..N).filter(|&i| i != LEFT_KICK));
        for i in order.filter(|&i| self.state.kit.has(i)) {
            let drive = drives[i];
            let audio = self.voices[i].frame(self.state.kit.pieces[i], drive);
            self.mics[i].capture(i, audio, &self.voices[i], &mut buses);
            if kind(i) == KICK {
                for (sum, mic) in kick.iter_mut().zip(&mut buses[OVERHEAD]) {
                    *sum += std::mem::take(mic);
                }
            }
            source += self.mics[i].raw;
        }
        buses[ROOM] = self.room.process(buses[ROOM]);
        buses[OVERHEAD] = self.overhead.process(buses[OVERHEAD], kick);
        self.console.mix(buses, source, &self.state.play)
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
    let mut engine = Engine::new(Setup { kit, play }, Arc::new(AtomicU32::new(0)));
    engine.install(plates);
    engine.articulate(play.repeat(), 0., false);
    let mut tracks = std::array::from_fn(|_| Vec::with_capacity(samples));
    for i in 0..samples {
        if i % 256 == 0 && cancel.load(Relaxed) {
            return None;
        }
        engine.frame();
        for (track, mic) in tracks.iter_mut().zip(&engine.mics) {
            track.push(mic.monitor(play.bypass_mics));
        }
    }
    Some(tracks)
}

// Isolate the selected piece as in Focus. Trial strikes for the tuner
// have no live kit, room, UI queues or audio device.
pub(super) fn trial_strike(kit: &Kit, play: Play) -> Vec<f32> {
    let id = play.selected;
    let piece = kit.pieces[id];
    let mut voice = Voice::new(id, piece);
    voice.grip.set(play.grips[id]);
    voice.hit(piece, play.radius[id], play.strength, play.angle[id]);
    let mut mics = Mics::new();
    mics.set(id, kit, play.solo);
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
    plates: Option<Plates>,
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
}
impl Iterator for Stream {
    type Item = [f32; 2];
    fn next(&mut self) -> Option<Self::Item> {
        self.engine.contacts = Contacts::default();
        if self.rx.is_abandoned() {
            self.engine.console.transport_gain -= 1. / 240.;
            if self.engine.console.transport_gain <= 0. {
                return None;
            }
        } else {
            let msg = self.next_message();
            if let Some(replay) = &mut self.replay {
                replay.advance(&mut self.engine, msg);
            } else if let Some(message) = msg {
                self.engine.change(message);
            }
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
        self.tap.write_input(output, || self.engine.gesture());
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
        let length = if v.pressed {
            2 * HIT_SAMPLES
        } else {
            HIT_SAMPLES
        } as u32;
        if tick <= length {
            let _ = self.trace.push(Trace::Attack(Reading {
                raw: self.raw_trace,
                pair: self.engine.mics[id].pair,
                tuning: if tick == 1 {
                    self.engine.state.kit.pieces[id].pitch(id)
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
        if capture_tick(tick, v.pressed) || final_tick.is_some() {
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
                    pressed: v.pressed,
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
    fn next_message(&mut self) -> Option<Message> {
        if !self.rx.is_empty() {
            let overlay = self.midi.controls().ok()?;
            let Update {
                message: mut msg,
                plates,
            } = self.rx.pop().ok()?;
            if let Some(plates) = plates {
                self.engine.install(plates);
            }
            if let Some(update) = overlay {
                update.apply(&mut msg.setup.kit, &mut msg.setup.play);
            }
            return Some(msg);
        }
        if !self.frames.is_multiple_of(16) {
            return None;
        }
        let update = self.midi.poll(self.frames)?;
        let mut setup = self.engine.state;
        update.apply(&mut setup.kit, &mut setup.play);
        Some(Message {
            setup,
            action: update.action,
        })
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
    retired: Vec<Plates>,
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
        self.retired.retain(Plates::shared);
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
        let (mut tx, rx) = rtrb::RingBuffer::new(128);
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
        let _ = tx.push(Update {
            message: Message { setup, action },
            plates: Some(self.plates.clone()),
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
                    engine: Engine::new(initial, lights),
                    rx,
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
        let update = Update {
            message: Message { setup, action },
            plates: changed.then(|| plates.clone()),
        };
        if tx.push(update).is_err() {
            self.error = Some("Audio queue full");
            return;
        }
        if changed {
            self.retired
                .push(std::mem::replace(&mut self.plates, plates.clone()));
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
            engine.contacts = Contacts::default();
            let frame = engine.frame();
            tap.write_input(frame, || engine.gesture());
            frame
        })
        .collect()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod timing;
