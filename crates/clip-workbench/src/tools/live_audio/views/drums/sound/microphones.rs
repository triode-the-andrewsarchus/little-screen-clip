//! Storage belongs to the emitting instrument. Moving a receiver reads a
//! different position in the same history, never a resampled oscillator.
use super::*;

#[derive(Default, Clone, Copy)]
pub(super) struct Tap {
    pub(super) delay: usize,
    pub(super) fraction: f32,
    pub(super) level: [f32; 2],
    bright: f32,
    focus: f32,
    bow: f32,
    cancellation: f32,
    rear: f32,
    pub(super) rear_delay: usize,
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

pub(super) struct History {
    pub(super) air: paths::Wave,
    pub(super) back: paths::Wave,
    lower_head: f32,
    pub(super) quiet: usize,
    pressure: Box<[[f32; 4]]>,
    pub(super) line: Vec<[f32; 6]>,
    pub(super) pos: usize,
    low: f32,
}
impl History {
    fn new() -> Self {
        Self {
            air: paths::Wave::default(),
            back: paths::Wave::default(),
            pressure: vec![[0.; 4]; PRESSURE_HISTORY].into_boxed_slice(),
            line: vec![[0.; 6]; HISTORY],
            quiet: HISTORY,
            pos: 0,
            lower_head: 0.,
            low: 0.,
        }
    }
    #[cfg(test)]
    pub(super) fn pressure(&self, delay: usize) -> f32 {
        self.wave(delay)[0]
    }
    pub(super) fn wave(&self, delay: usize) -> [f32; 4] {
        debug_assert!((1..=PRESSURE_HISTORY).contains(&delay));
        self.pressure[self.pos.wrapping_sub(delay) % PRESSURE_HISTORY]
    }
    #[inline]
    pub(super) fn arrival(&self, delay: usize, fraction: f32) -> [f32; 6] {
        let j = self.pos.wrapping_sub(delay);
        let a = self.line[j & (HISTORY - 1)];
        let b = self.line[j.wrapping_sub(1) & (HISTORY - 1)];
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * fraction)
    }

    fn launch_pressure(&mut self, id: usize, source: &Voice, body: f32, detail: f32) {
        // All sympathetic paths read the same source at different delays.
        let pressure = (body + 0.22 * detail).clamp(-1., 1.);
        // The early wave at a neighbouring tom depends on acceleration.
        // Its scale and the 120 ms taper are estimates from close captures.
        let rear = source.rear_pressure(body);
        let front = if kind(id) < HAT {
            // The kick's low-band energy arrives earlier than the toms'.
            // A shorter pulse limits coherent buildup close to unison.
            let attack = source.onset().powi(2);
            let weight = match kind(id) {
                KICK => 8. * attack.powi(4),
                SNARE => 0.08 * attack.powi(8),
                _ => source.onset(),
            };
            let previous = self.wave(1);
            // The local inward impulse launches a short rarefaction
            // before the fitted, spatially averaged modes dominate.
            // Include actual stick/skin contact only on the struck face.
            let impulse = 4. * source.force / RATE;
            [
                weight * (pressure - previous[0]) - impulse,
                weight * (rear - previous[1]),
            ]
        } else {
            [0.; 2]
        };
        self.pressure[self.pos % PRESSURE_HISTORY] = [pressure, rear, front[0], front[1]];
    }

    fn emit(&mut self, id: usize, source: &Voice, radiation: [f32; 6], corner: f32) {
        let [body, detail, ..] = radiation;
        self.launch_pressure(id, source, body, detail);
        self.line[self.pos] = radiation;
        // Store the low component once at emission. Use the same history
        // slot as the ride's bow onset. Its delay tracks each overhead.
        if kind(id) == KICK {
            // Use only the translation mode for directional cancellation.
            // Filtering the whole kick also removed its higher rings.
            self.line[self.pos][5] = body - source.kick_overtones;
        } else if corner > 0. {
            self.low += (body - self.low) * corner;
            self.line[self.pos][5] = self.low;
        }
        let [_, _, _, _, under, low] = self.line[self.pos];
        let axial = if kind(id) < HAT { low } else { 0. };
        let impact = match kind(id) {
            KICK => 1.36,
            SNARE => 0.74,
            2..HAT => 1.48,
            _ => 1.,
        };
        self.air.emit(self.pos, body + impact * detail, axial);
        if matches!(kind(id), KICK | SNARE) {
            self.back.emit(self.pos, under, 0.);
        }
    }
}

// The editor computes all paths. Only the small filter memories and the
// last close samples evolve after publication.
#[derive(Default, Clone)]
pub(super) struct Pickup {
    pub(super) direct: f32,
    close_gain: [f32; 2],
    capsule_gain: [f32; 2],
    wire_focus: f32,
    pub(super) pair: [f32; 2],
    bass: [f32; 4],
    interpolation: [f32; 2],
    pub(super) corner: f32,
    lift: [f32; 2],
    pub(super) taps: [Tap; 4],
    pub(super) early: room::Early,
    reflected: [paths::PickupPaths; 4],
    reflections: [f32; 4],
    pub(super) scatter: [Scatter; 2],
    spill: Vec<(usize, Spill)>,
}
impl Pickup {
    pub(super) fn prepare(i: usize, k: &Kit, geometry: &Geometry) -> Box<Self> {
        let mut out = Box::<Self>::default();
        out.configure(i, k, geometry);
        out
    }

    fn configure(&mut self, i: usize, k: &Kit, geometry: &Geometry) {
        let body = geometry.instruments[i];
        let close = geometry.close[i];
        let direct = [0, 1].map(|n| Ray::direct(body.faces[n], close[n].position));
        // A local pressure projection averages a patch under the
        // capsule. Its footprint depends on normal standoff, even
        // for mics moved out toward the rim.
        let height = [0, 1].map(|n| {
            body.axes
                .normal
                .dot(&(close[n].position - body.faces[n]))
                .abs()
        });
        let p = k.pieces[i].close_mic();
        let under = p.underside();
        self.wire_focus = if i == SNARE {
            bed_pickup(under) - 1.
        } else {
            0.
        };
        self.lift = [p.bass_lift(), under.bass_lift()];
        let paths = geometry.overhead_paths(i);
        let distances = paths.map(|path| path.distance);

        let pan = [1.; 2];

        let mut add = |n: usize, distance, level: f32, b: f32, stereo: [f32; 2]| {
            self.taps[n] = Tap {
                delay: travel(distance) as usize,
                fraction: travel(distance).fract(),
                level: stereo.map(|v| v * level),
                bright: b,
                bow: 0.,
                cancellation: 0.,
                rear: 0.,
                rear_delay: 0,
                focus: match n {
                    0 | 1 => 1. / (1. + height[n] / body.radius),
                    _ => 0.,
                },
            };
        };
        // Keep both capsules available before the pair's level and polarity
        // controls, including a mic currently turned all the way down.
        self.capsule_gain = [0, 1].map(|n| {
            let sign = if n == 1 || close[n].internal { -1. } else { 1. };
            sign * direct[n].response(close[n]) * (0.1 / (0.04 + height[n])).sqrt()
        });
        add(
            0,
            direct[0].distance,
            self.capsule_gain[0],
            0.28 + 0.68 * p.radial + 0.45 * p.angle.to_radians().cos(),
            pan,
        );
        // The resonant head and port already have their own coupled modal
        // motion. Its radiation travels only from that face to the capsule.
        let back = direct[1].distance;
        add(
            1,
            back,
            self.capsule_gain[1],
            match kind(i) {
                SNARE => 2.1,
                KICK => 1.,
                _ => 0.21,
            },
            pan,
        );
        let aligned = if k.align {
            distances[0].min(distances[1]) - direct[0].distance
        } else {
            0.
        };
        for (side, d) in distances.into_iter().enumerate() {
            let stereo = if side == 0 { [1., 0.] } else { [0., 1.] };

            add(
                2 + side,
                (d - aligned).max(0.),
                paths[side].gain(1.),
                DISTANT_IMPACT,
                stereo,
            );
        }
        self.configure_overheads(i, k, paths);
        self.early.configure(i, k, geometry);
        for (n, path) in self.reflected.iter_mut().enumerate() {
            let (target, advance) = if n < 2 {
                (paths::Destination::Close(i, n == 1), 0.)
            } else {
                (paths::Destination::Overhead(n - 2), aligned)
            };
            path.prepare(
                &paths::Projector {
                    id: i,
                    target,
                    geometry,
                    kit: k,
                },
                advance,
            );
        }
    }

    pub(super) fn listen(
        &mut self,
        i: usize,
        k: &Kit,
        solo: usize,
        spill: &[(usize, bool, Spill)],
    ) {
        let p = k.pieces[i];
        let oh = k.overhead * k.channels[i].overhead;
        let gains = [p.level, if p.invert { -p.bottom } else { p.bottom }, oh, oh];
        for (n, (tap, gain)) in self.taps.iter_mut().zip(gains).enumerate() {
            let audible = solo == 0 || solo == (n + 1).min(3);
            tap.level = tap.level.map(|v| if audible { v * gain } else { 0. });
            self.reflections[n] = if audible {
                if n < 2 { gain } else { gain * k.reflections }
            } else {
                0.
            };
            if n < 2 {
                self.close_gain[n] = gain;
            }
        }
        self.early.send = k.channels[i].room;
        for &(dest, bottom, path) in spill {
            let p = k.pieces[dest];
            let sign = if bottom && p.invert { -1. } else { 1. };
            let gain = k.channels[dest].spill[i] * k.bleed * p.mic(bottom).level * sign;
            if gain != 0. && (solo == 0 || solo == 1 + usize::from(bottom)) {
                self.spill.push((dest, path.scaled(gain)));
            }
        }
    }

    fn configure_overheads(&mut self, i: usize, k: &Kit, paths: [Overhead; 2]) {
        let distances = paths.map(|path| path.distance);
        if i == RIDE {
            // Measured bow transients favour the nearer overhead, then
            // spread out. Normalize the directional part for equal power.
            let [l, r] = distances.map(|d| 1. / d.max(0.40));
            let bias = (2.64 * (r - l) / (r + l)).clamp(-0.5, 0.5);
            let norm = l.hypot(r) / ((1. - bias) * l).hypot((1. + bias) * r);
            self.taps[2].bow = (1. - bias) * norm - 1.;
            self.taps[3].bow = (1. + bias) * norm - 1.;
        }
        if percussion(i) {
            return;
        }

        // The microphones see different regions of the same moving
        // surface. Project one radius onto their two sight lines.
        let aperture = (paths[0].local - paths[1].local).xy().norm();
        let radius = k.pieces[i].size * 0.0127;
        let span = travel(radius) * aperture;
        for (side, path) in self.scatter.iter_mut().enumerate() {
            let near = side == usize::from(paths[1].distance < paths[0].distance);
            path.set(span, near, kind(i) == KICK);
            if kind(i) == KICK {
                // The lowest mode radiates mainly along the drum axis.
                // Concentric rings contribute even over the side of the drum.
                let tap = &mut self.taps[side + 2];
                tap.cancellation = 1. - paths[side].local.z.abs();
                // The far head provides a second view of the impact.
                let difference = aperture.min(1.);
                tap.rear = if near { difference } else { -difference };
            } else if i == SNARE {
                // Less coherent bass off the head axis. The partial
                // cancellation and impact level are fitted to close/OH pairs.
                let distance = paths[side].distance;
                let tap = &mut self.taps[side + 2];
                tap.cancellation = 1. - 0.40 * paths[side].local.z;
                tap.bright = 1.04;
                // Shortest path from the wire bed centre around the hoop.
                // Use the underside radiation before close-mic processing.
                let axial = distance * paths[side].local.z;
                let horizontal = distance * paths[side].local.xy().norm();
                let depth = k.pieces[i].shell_cm() * 0.01;
                let from_wires = if axial > 0. {
                    depth + radius + (horizontal - radius).hypot(axial)
                } else {
                    horizontal.hypot(axial + depth)
                };
                tap.rear_delay = travel((from_wires - distance).max(0.)).round() as usize;
                tap.rear = 0.62;
            } else if i == HAT {
                // A tip collision projects most strongly along the
                // cymbal axis. Leave the edge wash on the diffuse path.
                self.taps[side + 2].bow = paths[side].local.z.abs();
            } else if tom(i) {
                // Distant tom mics pick up much less of the coherent low
                // head motion than close capsules. Roll off below ka ≈ 1.
                self.taps[side + 2].cancellation = 1.;
            }
        }
        self.corner = if kind(i) < HAT {
            1. - (-SOUND_SPEED / (RATE * radius)).exp()
        } else {
            0.
        };
    }

    fn clear(&mut self) {
        self.early.clear();
        for (_, path) in &mut self.spill {
            path.reset();
        }
        for path in &mut self.reflected {
            path.reset();
        }
        self.bass.fill(0.);
        self.interpolation.fill(0.);
        for path in &mut self.scatter {
            path.clear();
        }
    }

    fn inherit(&mut self, old: &Self) {
        self.bass = old.bass;
        self.interpolation = old.interpolation;
        for (path, from) in self.scatter.iter_mut().zip(&old.scatter) {
            if path.wet != 0. {
                path.history = from.history;
            }
        }
        if self.scatter[0].wet == 0. {
            let low = 0.5 * (self.bass[2] + self.bass[3]);
            self.bass[2..].fill(low);
        }
    }

    fn collect(&mut self, mic: &History, id: usize, buses: &mut Levels) {
        self.early.feed(mic, &mut buses[ROOM]);
        for (dest, path) in &mut self.spill {
            path.feed(mic, &mut buses[*dest]);
        }
        self.capture_pair(mic, &mut buses[id]);
        self.capture_overheads(mic, id, &mut buses[OVERHEAD]);
        for (side, channel) in buses[OVERHEAD].iter_mut().enumerate() {
            let i = side + 2;
            if self.reflections[i] != 0. {
                *channel += self.reflected[i].sample(mic) * self.reflections[i];
            }
        }
    }

    fn capture_pair(&mut self, mic: &History, bus: &mut [f32; 2]) {
        self.direct = 0.;
        for (i, t) in self.taps[..2].iter().enumerate() {
            // The first-order Thiran section has unity magnitude at
            // every frequency. That matters for close wire and tip sounds.
            // Borrow an integer sample for a bounded pole at short fractions.
            let borrow = usize::from(t.fraction < 0.5 && t.delay > 0);
            let delay = t.fraction + borrow as f32;
            let a = (1. - delay) / (1. + delay);
            let input = mic.line[mic.pos.wrapping_sub(t.delay - borrow) & (HISTORY - 1)][2 + i];
            let mut sample = a * input + self.interpolation[i];
            let state = input - a * sample;
            self.interpolation[i] = if state.abs() < 1e-20 { 0. } else { state };
            self.bass[i] += (sample - self.bass[i]) * 0.02073;
            sample += self.lift[i] * self.bass[i];
            self.pair[i] = sample * self.capsule_gain[i] + self.reflected[i].sample(mic);
            self.direct += self.pair[i] * self.close_gain[i];
            let output = self.pair[i] * self.reflections[i];
            bus[0] += output;
            bus[1] += output;
        }
    }

    pub(super) fn capture_overheads(&mut self, mic: &History, id: usize, bus: &mut [f32; 2]) {
        // One tap per side. Scatter only the impact on drums, leaving
        // the pitched head's first arrival at the geometric delay.
        for (side, t) in self.taps[2..].iter().enumerate() {
            let [low, hi, _, _, back, directional] = mic.arrival(t.delay, t.fraction);
            let sample = if metal(id) {
                self.scatter[side].phase(low + (hi + t.bow * directional) * t.bright, mic.pos)
            } else {
                let rear = if t.rear_delay == 0 {
                    back
                } else {
                    mic.arrival(t.delay + t.rear_delay, t.fraction)[4]
                };
                let click = t.bright * (hi + t.rear * rear);
                let body = low - t.cancellation * directional;
                let head = if kind(id) == KICK {
                    // Convert the projected head velocity to far-field
                    // pressure. Below ka = 1 the radiation falls at
                    // 6 dB/octave, in addition to the off-axis loss.
                    // The gain is fitted to close/overhead recordings.
                    let bass = &mut self.bass[2 + side];
                    *bass += self.corner * (body - *bass);
                    1.45 * (body - *bass)
                } else {
                    body
                };
                head + self.scatter[side].phase(click, mic.pos)
            };
            bus[side] += sample * t.level[side];
        }
    }
}

const MOTION: u16 = 240; // 5 ms at 48 kHz, two fixed read positions

pub(super) struct Mics {
    pub(super) history: History,
    pub(super) current: Box<Pickup>,
    previous: Option<Box<Pickup>>,
    pending: Option<Box<Pickup>>,
    queued: bool,
    pub(super) fade: u16,
    pub(super) raw: f32,
    pub(super) direct: f32,
    pub(super) pair: [f32; 2],
}
impl Mics {
    pub(super) fn new() -> Self {
        Self {
            history: History::new(),
            current: Box::default(),
            previous: None,
            pending: None,
            fade: 0,
            queued: false,
            raw: 0.,
            direct: 0.,
            pair: [0.; 2],
        }
    }
    pub(super) fn set(&mut self, i: usize, k: &Kit, solo: usize) {
        self.current = scene::Source::new(i, k, &Geometry::new(k)).listen(i, k, solo);
    }

    // Return even the obsolete allocation to the producer. During a
    // continuous drag complete the audible fade and keep just its newest
    // successor. No growing stack of sources and no jumps back mid-fade.
    pub(super) fn offer(&mut self, next: Box<Pickup>) -> Option<Box<Pickup>> {
        if self.fade > 0 {
            self.queued = true;
            self.pending.replace(next)
        } else {
            self.begin(next)
        }
    }

    fn begin(&mut self, mut next: Box<Pickup>) -> Option<Box<Pickup>> {
        if self.history.quiet < HISTORY {
            next.inherit(&self.current);
            self.fade = MOTION;
        }
        self.previous
            .replace(std::mem::replace(&mut self.current, next))
    }

    pub(super) fn retire(&mut self) {
        self.fade = 0;
        if self.queued {
            std::mem::swap(&mut self.current, self.pending.as_mut().unwrap());
            self.queued = false;
        }
        self.current.clear();
        self.history.pressure.fill([0.; 4]);
        self.history.line.fill([0.; 6]);
        self.history.air.clear();
        self.history.back.clear();
        self.history.quiet = HISTORY;
        self.history.low = 0.;
        self.history.lower_head = 0.;
        self.raw = 0.;
        self.direct = 0.;
        self.pair = [0.; 2];
    }
    // Focus, trial strikes and Ring check use the same pre-mixer tap.
    pub(super) fn monitor(&self, raw: bool) -> f32 {
        if raw {
            self.raw * console::SOURCE_GAIN
        } else {
            self.direct * console::INPUT_GAIN
        }
    }

    pub(super) fn capture(
        &mut self,
        id: usize,
        [body, detail]: [f32; 2],
        source: &Voice,
        buses: &mut Levels,
    ) {
        let path = &self.current;
        self.raw = body + detail;
        // Store each close projection at emission, before its flight delay.
        // Only the underside capsule hears local variation across the wires.
        // The room and overheads always receive the same radiated pressure.
        let mut close = |i: usize, sound: f32| {
            let tap = path.taps[i];
            let mut head = body + (source.local[i] - body) * tap.focus;
            if id == SNARE && i == 1 {
                // The bottom skin averages the short waves arriving from
                // the batter. Fit the rolloff near 1 kHz on a 14" snare.
                // Coil radiation originates here and bypasses this loss.
                self.history.lower_head +=
                    (3.2 * path.corner).min(1.) * (head - self.history.lower_head);
                if self.history.lower_head.abs() < 1e-20 {
                    self.history.lower_head = 0.;
                }
                head = self.history.lower_head;
            }
            head + sound * tap.bright
        };
        let radiation = [
            body,
            detail,
            close(0, detail),
            close(
                1,
                source.under_detail + path.wire_focus * source.wire_pressure,
            ),
            source.under_detail,
            source.bow_onset,
        ];
        if radiation == [0.; 6] {
            // Once the entire circular history is empty, its position is
            // immaterial. Keep the proximity filters alive through the tail.
            if self.history.quiet >= self.history.line.len()
                && self.fade == 0
                && path.bass.iter().all(|v| v.abs() < 1e-20)
            {
                self.current.bass.fill(0.);
                self.direct = 0.;
                self.pair = [0.; 2];
                return;
            }
            self.history.quiet = self.history.quiet.saturating_add(1);
        } else {
            self.history.quiet = 0;
        }
        self.history.emit(id, source, radiation, path.corner);
        if self.fade == 0 {
            self.current.collect(&self.history, id, buses);
            self.direct = self.current.direct;
            self.pair = self.current.pair;
        } else {
            self.crossfade(id, buses);
        }
        self.history.pos = (self.history.pos + 1) & (HISTORY - 1);
    }

    fn crossfade(&mut self, id: usize, buses: &mut Levels) {
        let old = self.previous.as_mut().unwrap();
        let mut a = Levels::default();
        let mut b = Levels::default();
        old.collect(&self.history, id, &mut a);
        self.current.collect(&self.history, id, &mut b);
        let t = f32::from(self.fade) / f32::from(MOTION);
        let old_gain = t * t * (3. - 2. * t);
        let blend = |prev: f32, next: f32| prev * old_gain + next * (1. - old_gain);
        for ((out, x), y) in buses
            .iter_mut()
            .flatten()
            .zip(a.into_iter().flatten())
            .zip(b.into_iter().flatten())
        {
            *out += blend(x, y);
        }
        self.direct = blend(old.direct, self.current.direct);
        self.pair = [0, 1].map(|i| blend(old.pair[i], self.current.pair[i]));
        self.fade -= 1;
        if self.fade == 0 && self.queued {
            let next = self.pending.take().unwrap();
            self.pending = self.begin(next);
            self.queued = false;
        }
    }
}
