//! Storage belongs to the emitting instrument. Moving a receiver reads a
//! different position in the same history, never a resampled oscillator.
use super::*;

#[derive(Default, Clone, Copy, PartialEq)]
pub(super) struct Tap {
    pub(super) delay: usize,
    pub(super) fraction: f32,
    pub(super) level: [f32; 2],
    bright: f32,
    plate: paths::Tap,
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
    pressure: Box<[[f32; 4]; PRESSURE_HISTORY]>,
    pub(super) line: Box<[[f32; 6]; HISTORY]>,
    pub(super) pos: usize,
    low: f32,
}
impl History {
    pub(super) fn new() -> Self {
        Self {
            air: paths::Wave::default(),
            back: paths::Wave::default(),
            pressure: vec![[0.; 4]; PRESSURE_HISTORY].try_into().unwrap(),
            line: vec![[0.; 6]; HISTORY].try_into().unwrap(),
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
    pub(in super::super) role: usize,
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
    shared_main: bool,
    changed_spill: u32,
}
impl Pickup {
    pub(super) fn prepare(i: usize, k: &Kit, geometry: &Geometry) -> Box<Self> {
        let mut out = Box::<Self>::default();
        out.configure(i, k, geometry);
        out
    }

    fn configure_direct(&mut self, i: usize, k: &Kit, geometry: &Geometry) -> f32 {
        self.role = k.role(i);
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
        let p = k.pieces[i];
        let [front, under] = geometry.footprints[i];
        self.wire_focus = if k.role(i) == SNARE {
            bed_pickup(p, under) - 1.
        } else {
            0.
        };
        self.lift = [front.lift, under.lift];
        let paths = geometry.overhead_paths(i);
        let distances = paths.map(|path| path.distance);

        let pan = [1.; 2];

        let mut add = |n: usize, distance, level: f32, b: f32, stereo: [f32; 2]| {
            self.taps[n] = Tap {
                delay: travel(distance) as usize,
                fraction: travel(distance).fract(),
                level: stereo.map(|v| v * level),
                bright: b,
                plate: Default::default(),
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
            0.28 + 0.68 * front.radial + 0.45 * p.angle.to_radians().cos(),
            pan,
        );
        // The resonant head and port already have their own coupled modal
        // motion. Its radiation travels only from that face to the capsule.
        let back = direct[1].distance;
        add(
            1,
            back,
            self.capsule_gain[1],
            match k.role(i) {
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
        if metal(k.role(i)) {
            for (side, (tap, path)) in self.taps[2..].iter_mut().zip(paths).enumerate() {
                let ray = Ray::direct(body.anchor, geometry.overhead[side].position);
                tap.plate = paths::Arrival {
                    ray,
                    gain: paths::radiation(i, path.local.z.clamp(-1., 1.), false).0,
                    cancellation: 0.,
                }
                .tap(aligned);
            }
        }
        self.configure_overheads(i, k, paths);
        aligned
    }

    fn configure(&mut self, i: usize, k: &Kit, geometry: &Geometry) {
        let aligned = self.configure_direct(i, k, geometry);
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
        if k.role(i) == RIDE {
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
            path.set(span, near, k.role(i) == KICK);
            if k.role(i) == KICK {
                // The lowest mode radiates mainly along the drum axis.
                // Concentric rings contribute even over the side of the drum.
                let tap = &mut self.taps[side + 2];
                tap.cancellation = 1. - paths[side].local.z.abs();
                // The far head provides a second view of the impact.
                let difference = aperture.min(1.);
                tap.rear = if near { difference } else { -difference };
            } else if k.role(i) == SNARE {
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
            } else if k.role(i) == HAT {
                // A tip collision projects most strongly along the
                // cymbal axis. Leave the edge wash on the diffuse path.
                self.taps[side + 2].bow = paths[side].local.z.abs();
            } else if tom(i) {
                // Distant tom mics pick up much less of the coherent low
                // head motion than close capsules. Roll off below ka ≈ 1.
                self.taps[side + 2].cancellation = 1.;
            }
        }
        self.corner = if k.role(i) < HAT {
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
        // Compare the two actual endpoints here. Edits can have been
        // coalesced while a previous move was still fading.
        self.shared_main = self.bass == old.bass
            && self.taps == old.taps
            && self.close_gain == old.close_gain
            && self.reflections == old.reflections
            && self.early.shared(&old.early)
            && self
                .reflected
                .iter()
                .zip(&old.reflected)
                .all(|(a, b)| a.shared(b));
        self.changed_spill = self.spill_changes(old);
    }

    fn spill_changes(&self, old: &Self) -> u32 {
        if self.spill.len() != old.spill.len() {
            return u32::MAX;
        }
        let mut mask = 0;
        for ((dest, a), (prior, b)) in self.spill.iter().zip(&old.spill) {
            if dest != prior {
                return u32::MAX;
            }
            if !a.same_path(b) {
                mask |= 1 << *dest;
            }
        }
        mask
    }

    fn collect(&mut self, mic: &History, id: usize, buses: &mut Levels) {
        self.capture_main(mic, id, buses);
        for (dest, path) in &mut self.spill {
            path.feed(mic, &mut buses[*dest]);
        }
    }

    fn capture_main(&mut self, mic: &History, id: usize, buses: &mut Levels) {
        self.early.feed(mic, &mut buses[ROOM]);
        self.capture_pair(mic, &mut buses[id]);
        self.capture_overheads(mic, self.role, &mut buses[OVERHEAD]);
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
            let (borrow, a) = t.thiran();
            let input = mic.line[mic.pos.wrapping_sub(t.delay - borrow) & (HISTORY - 1)][2 + i];
            let mut sample = a * input + self.interpolation[i];
            let state = input - a * sample;
            self.interpolation[i] = if state.abs() < 1e-20 { 0. } else { state };
            self.bass[i] += (sample - self.bass[i]) * PROXIMITY;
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
                // Same three-band source as the other far-field paths.
                // Receiver-specific impact and bow detail stay local.
                let pressure = t.plate.sample(&mic.air, mic.pos).reduce_add();
                let edge = hi * (t.bright - 1.) + t.bow * directional * t.bright;
                self.scatter[side].phase(pressure + edge, mic.pos)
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

pub(super) const MOTION: u16 = 240; // 5 ms at 48 kHz, two fixed read positions

pub(super) struct Mics {
    pub(super) history: History,
    pub(super) current: Box<Pickup>,
    pub(super) motion: Transition<Pickup>,
    pub(super) raw: f32,
    pub(super) direct: f32,
    pub(super) pair: [f32; 2],
}
impl Mics {
    pub(super) fn new() -> Self {
        Self {
            history: History::new(),
            current: Box::default(),
            motion: Transition::default(),
            raw: 0.,
            direct: 0.,
            pair: [0.; 2],
        }
    }
    #[cfg(test)]
    pub(super) fn set(&mut self, i: usize, k: &Kit, solo: usize) {
        self.current = scene::Source::new(i, k, &Geometry::new(k)).listen(i, k, solo);
    }

    fn start(quiet: usize) -> impl FnOnce(&Pickup, &mut Pickup) -> u16 {
        move |current, next| {
            if quiet >= HISTORY {
                return 0;
            }
            next.inherit(current);
            MOTION
        }
    }

    pub(super) fn offer(&mut self, next: Box<Pickup>) -> Option<Box<Pickup>> {
        self.motion
            .offer(&mut self.current, next, Self::start(self.history.quiet))
    }

    pub(super) fn retire(&mut self, blank: &mut History) {
        self.motion.retire(&mut self.current);
        self.current.clear();
        std::mem::swap(&mut self.history, blank);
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
            if path.role == SNARE && i == 1 {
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
                && !self.motion.moving()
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
        self.history.emit(path.role, source, radiation, path.corner);
        if !self.motion.moving() {
            self.current.collect(&self.history, id, buses);
            self.direct = self.current.direct;
            self.pair = self.current.pair;
        } else {
            self.crossfade(id, buses);
        }
        self.history.pos = (self.history.pos + 1) & (HISTORY - 1);
    }

    fn crossfade(&mut self, id: usize, buses: &mut Levels) {
        let (old, old_gain) = self.motion.previous().unwrap();
        let mut a = Levels::default();
        let mut b = Levels::default();
        self.current.collect(&self.history, id, &mut b);
        // An unchanged bus only needs one read. The outgoing listener
        // is retired after this fade, so only the new filters need to run.
        if self.current.shared_main {
            for dest in [id, OVERHEAD, ROOM] {
                a[dest] = b[dest];
            }
            old.direct = self.current.direct;
            old.pair = self.current.pair;
        } else {
            old.capture_main(&self.history, id, &mut a);
        }
        for (dest, path) in &mut old.spill {
            if self.current.changed_spill & (1 << *dest) != 0 {
                path.feed(&self.history, &mut a[*dest]);
            } else {
                a[*dest] = b[*dest];
            }
        }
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
        self.motion
            .advance(&mut self.current, Self::start(self.history.quiet));
    }
}

#[test]
fn dragging_one_capsule_reuses_other_listeners_without_changing_the_mix() {
    let mut state = Setup::default();
    state.kit.bleed = 1.;
    let plates = Plates::default();
    let mut fast = Engine::new(state, Default::default());
    let mut reference = Engine::new(state, Default::default());
    let mut cache = scene::Cache::new(&state);
    for engine in [&mut fast, &mut reference] {
        engine.route(&mut cache.initial(&state));
        engine.strike(SNARE, 0.65, 0.78);
        engine.strike(KICK, 0.37, 0.9);
    }
    let mut reused = 0;
    for n in 0..3500 {
        if (1100..2100).contains(&n) && n % 103 == 0 {
            state.kit.pieces[SNARE].azimuth = (n - 1100) as f32 * 0.25 - 120.;
            let mut banks = cache.update(&state, &plates, &plates).unwrap();
            fast.mount(&mut banks, &state.kit);
            fast.apply(state, false);
            // Independent construction forces both endpoints through the
            // full reader, including the delayed snare and kick spill.
            let mut other = scene::Cache::new(&reference.state);
            let mut full = other.update(&state, &plates, &plates).unwrap();
            reference.mount(&mut full, &state.kit);
            reference.apply(state, false);
        }
        for mic in &mut reference.mics {
            mic.current.shared_main = false;
            mic.current.changed_spill = u32::MAX;
        }
        let kick = &fast.mics[KICK];
        if kick.motion.moving() && kick.current.shared_main {
            assert_eq!(kick.current.changed_spill, 1 << SNARE);
            reused += 1;
        }
        assert_eq!(fast.frame(), reference.frame(), "frame {n}");
        assert_eq!(fast.mics[KICK].pair, reference.mics[KICK].pair);
    }
    assert!(reused > usize::from(MOTION));
}

const PROXIMITY: f32 = 0.02073;

impl Tap {
    fn thiran(self) -> (usize, f32) {
        let borrow = usize::from(self.fraction < 0.5 && self.delay > 0);
        let delay = self.fraction + borrow as f32;
        (borrow, (1. - delay) / (1. + delay))
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Filter {
    #[default]
    Air,
    Close {
        borrow: usize,
        a: f32,
        lift: f32,
    },
    Kick(f32),
    Spread {
        wet: f32,
        gain: f32,
        lags: [usize; 4],
    },
}

/// Small-signal pressure path, excluding excitation-dependent source components.
/// Read the same taps as playback without preparing reflections or filter memories.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Direct {
    pub advance: f32,
    samples: f32,
    filter: Filter,
}

impl paths::Projector<'_> {
    pub fn direct(&self, rear: bool) -> (paths::Arrival, Direct) {
        use paths::Destination::*;
        let mut path = self.arrival(self.ray(self.origin(rear)), rear);
        if self.spill() {
            path = self.spill_direct();
        }
        if self.spill() || matches!(self.target, Room(_)) {
            return (
                path,
                Direct {
                    samples: travel(path.ray.distance),
                    ..Default::default()
                },
            );
        }
        let mut pickup = Pickup::default();
        let advance = pickup.configure_direct(self.id, self.kit, self.geometry);
        match self.target {
            Close(_, bottom) => {
                let i = usize::from(bottom);
                path.ray = self.ray(self.geometry.instruments[self.id].faces[i]);
                path.gain = [pickup.capsule_gain[i]; 3];
                let (borrow, a) = pickup.taps[i].thiran();
                (
                    path,
                    Direct {
                        advance: 0.,
                        samples: travel(path.ray.distance),
                        filter: Filter::Close {
                            borrow,
                            a,
                            lift: pickup.lift[i],
                        },
                    },
                )
            }
            Overhead(side) => {
                let t = pickup.taps[2 + side];
                let mut samples = t.delay as f32 + t.fraction;
                let level = t.level[side];
                let filter = if rear || metal(self.kit.role(self.id)) {
                    let s = &pickup.scatter[side];
                    if rear {
                        samples += t.rear_delay as f32;
                        path.gain = [level * t.rear * t.bright; 3];
                    } else {
                        path.gain = self.radial(path.ray, false).0.map(|v| v * level);
                    }
                    Filter::Spread {
                        wet: s.wet,
                        gain: s.gain,
                        lags: s.delays,
                    }
                } else {
                    path.gain = [level; 3];
                    if self.kit.role(self.id) == KICK {
                        Filter::Kick(pickup.corner)
                    } else {
                        Filter::Air
                    }
                };
                (
                    path,
                    Direct {
                        advance,
                        samples,
                        filter,
                    },
                )
            }
            Room(_) => unreachable!(),
        }
    }
}

impl Direct {
    pub fn delay(self, path: &paths::Arrival) -> f32 {
        if path.ray.bounces[0].is_none() {
            self.samples
        } else {
            travel((path.ray.distance - self.advance).max(0.))
        }
    }
    pub fn transfer(self, path: &paths::Arrival, hz: f32) -> rustfft::num_complex::Complex32 {
        use rustfft::num_complex::Complex32;
        let air = path.at(hz, self.delay(path));
        if path.ray.bounces[0].is_some() {
            return air;
        }
        let w = std::f32::consts::TAU * hz / RATE;
        let delay = |d: f32| Complex32::from_polar(1., -w * d);
        let z = delay(1.);
        let low = |pole: f32| pole / (1. - (1. - pole) * z);
        match self.filter {
            Filter::Air => air,
            Filter::Close { borrow, a, lift } => {
                path.gain[0] * delay(self.samples.floor() - borrow as f32) * (a + z) / (1. + a * z)
                    * (1. + lift * low(PROXIMITY))
            }
            Filter::Kick(pole) => air * 1.45 * (1. - low(pole)),
            Filter::Spread { wet, gain, lags } => {
                let phase = lags
                    .into_iter()
                    .map(|n| {
                        let d = delay(n as f32);
                        (gain + d) / (1. + gain * d)
                    })
                    .product::<Complex32>();
                air * (1. + wet * (phase - 1.))
            }
        }
    }
}

#[test]
fn inspection_predicts_close_proximity_and_aligned_overhead_impulses() {
    use paths::Destination::*;
    use rustfft::num_complex::Complex32;
    let mut k = Kit {
        align: true,
        ..Kit::default()
    };
    k.space.treatment.quality = acoustics::Quality::Direct;
    let g = Geometry::new(&k);
    for (id, target, rear) in [
        (SNARE, Close(SNARE, true), false),
        (KICK, Overhead(0), false),
        (CRASH, Overhead(1), false),
        (SNARE, Overhead(0), true),
    ] {
        let p = paths::Projector {
            kit: &k,
            id,
            target,
            geometry: &g,
        };
        let (path, direct) = p.direct(rear);
        let mut pickup = Pickup::prepare(id, &k, &g);
        let mut h = History::new();
        let mut response = Vec::new();
        for i in 0..4096 {
            h.pos = i;
            let pulse = f32::from(i == 0);
            let mut bus = [0.; 2];
            response.push(match target {
                Close(_, bottom) => {
                    h.line[i][2 + usize::from(bottom)] = pulse;
                    pickup.capture_pair(&h, &mut bus);
                    pickup.pair[usize::from(bottom)]
                }
                Overhead(side) => {
                    h.line[i][if rear { 4 } else { 0 }] = pulse;
                    h.air.emit(i, pulse, 0.);
                    pickup.capture_overheads(&h, id, &mut bus);
                    bus[side]
                }
                _ => unreachable!(),
            });
        }
        for hz in [37., 450., 3100., 12000.] {
            let w = std::f32::consts::TAU * hz / RATE;
            let observed: Complex32 = response
                .iter()
                .enumerate()
                .map(|(i, &x)| Complex32::from_polar(x, -w * i as f32))
                .sum();
            let expected = direct.transfer(&path, hz);
            assert!(
                (observed - expected).norm() < 2e-4,
                "{id} {hz} {observed} {expected}"
            );
        }
    }
}
