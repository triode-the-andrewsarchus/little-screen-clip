//! Propagation between instruments, upstream of microphones, sends and
//! dynamics. Store the overlap only once per distinct ordered pair.
use super::super::voice::pressure::{Coupling, Incident, Loads, Modes, Receiver};
use super::*;
use fearless_simd::{Level, Simd, dispatch};
use wide::f32x4;
mod images;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Link {
    pub(super) delay: usize,
    fraction: f32,
    pub(super) gain: f32,
    directivity: f32,
    projection: Coupling,
}

fn spreading(distance: f32) -> f32 {
    1. / (1. + distance / 0.45)
}

fn directivity(g: &Geometry, from: usize, direction: Point) -> f32 {
    if metal(g.instruments[from].role) {
        g.instruments[from].axes.normal.dot(&direction)
    } else {
        1.
    }
}

impl Link {
    fn new(
        g: &Geometry,
        [from, to]: [usize; 2],
        listener: &Receiver,
        paired: bool,
        ray: Ray,
        pressure: acoustics::Bands,
    ) -> Self {
        let (src, dst) = (&g.instruments[from], &g.instruments[to]);
        let lag = travel(ray.distance).max(1.);
        debug_assert!(lag < PRESSURE_HISTORY as f32);
        let peak = pressure.into_iter().fold(0f32, f32::max);
        debug_assert!(peak > 0.);
        Self {
            delay: lag as usize,
            fraction: lag.fract(),
            gain: spreading(ray.distance) * peak,
            directivity: directivity(g, from, ray.departure),
            projection: listener.project(src, dst, ray, paired, pressure.map(|w| w / peak)),
        }
    }

    fn append(&self, row: &mut Vec<Group>, from: usize, limit: f32) {
        if self.gain == 0. {
            return;
        }
        let (modes, loads) = self.projection.pack();
        let path = Path {
            from,
            delay: self.delay,
            fraction: self.fraction,
            gain: self.gain * limit * self.directivity,
            loads,
        };
        if let Some(group) = row.iter_mut().find(|q| q.modes == modes) {
            group.paths.push(path);
        } else {
            row.push(Group {
                modes,
                paths: vec![path],
            });
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Path {
    pub(super) from: usize,
    pub(super) delay: usize,
    fraction: f32,
    pub(super) gain: f32,
    loads: Loads,
}

impl Path {
    #[inline]
    fn wave(&self, history: &History) -> f32x4 {
        let a = f32x4::from(history.wave(self.delay));
        let b = f32x4::from(history.wave(self.delay + 1));
        (a + (b - a) * self.fraction) * self.gain
    }
}
#[derive(PartialEq)]
pub(super) struct Group {
    modes: Modes,
    pub(super) paths: Vec<Path>,
}
impl Group {
    #[inline(always)]
    fn receive<const ATTACK: bool, const FADE: bool>(
        &self,
        simd: impl Simd,
        v: &mut Voice,
        sources: &[Mics; N],
        unstruck: f32,
        weight: f32,
    ) -> f32x4 {
        let mut activity = f32x4::ZERO;
        let mut input = Incident::default();
        for path in &self.paths {
            let history = &sources[path.from].history;
            if history.quiet > path.delay {
                continue;
            }
            let wave = path.wave(history);
            let wave = if FADE { wave * weight } else { wave };
            activity += wave.abs();
            let [x, y, a, b] = wave.to_array();
            input.add::<ATTACK>(
                simd,
                &self.modes,
                &path.loads,
                [x, y],
                [a * unstruck, b * unstruck],
            );
        }
        if activity != f32x4::ZERO {
            input.apply(v, &self.modes);
        }
        activity
    }
}

#[derive(Default)]
pub(super) struct Transfer {
    pub(super) rows: [Vec<Group>; N],
    changed: u32,
}

impl Transfer {
    // Two fixed propagation times rather than a swept delay. The same
    // smooth, complementary weights apply to every receiving instrument,
    // retaining the gain bound of both passive feedback networks. Identical
    // rows take the ordinary single-pass path, even during a fade.
    fn start(previous: &Self, next: &mut Self) -> u16 {
        next.changed = 0;
        for (i, row) in next.rows.iter().enumerate() {
            if previous.rows[i] != *row {
                next.changed |= 1 << i;
            }
        }
        if next.changed == 0 {
            0
        } else {
            microphones::MOTION
        }
    }

    #[inline(always)]
    fn pressure<const FADE: bool>(
        row: &[Group],
        simd: impl Simd,
        i: usize,
        voice: &mut Voice,
        sources: &[Mics; N],
        unstruck: f32,
        weight: f32,
    ) -> f32x4 {
        let mut total = f32x4::ZERO;
        for group in row {
            total += if tom(i) {
                group.receive::<true, FADE>(simd, voice, sources, unstruck, weight)
            } else {
                group.receive::<false, FADE>(simd, voice, sources, 0., weight)
            };
        }
        total
    }
}

type Matrix = [[Link; N]; N];

pub(super) struct Network {
    receivers: [Option<Receiver>; N],
    paths: Box<Matrix>,
    returns: Vec<images::Return>,
}
impl Network {
    pub(super) fn new(
        k: &Kit,
        g: &Geometry,
        plates: &Plates,
        voices: Option<&[Box<Voice>; N]>,
    ) -> Self {
        let mut net = Self {
            receivers: std::array::from_fn(|_| None),
            paths: Box::default(),
            returns: Vec::new(),
        };
        net.update(
            k,
            g,
            plates,
            |i| voices.map(|v| v[i].as_ref()),
            u32::MAX,
            u32::MAX,
        );
        net
    }

    // A retuned drum has different receiving modes. A moved drum also
    // changes every outgoing path. No mixer operation ever gets here.
    pub(super) fn update<'a>(
        &mut self,
        k: &Kit,
        g: &Geometry,
        plates: &Plates,
        prepared: impl Fn(usize) -> Option<&'a Voice>,
        moved: u32,
        tuned: u32,
    ) {
        for (to, listener) in self.receivers.iter_mut().enumerate() {
            let rebuild = tuned & (1 << to) != 0;
            if rebuild {
                *listener = k.has(to).then(|| {
                    let p = k.pieces[to];
                    if let Some(voice) = prepared(to) {
                        return Receiver::new(voice, p);
                    }
                    let voice = Voice::built(to, p, plates.get(to).cloned());
                    Receiver::new(&voice, p)
                });
            }
            for (from, link) in self.paths[to].iter_mut().enumerate() {
                if !rebuild && moved & ((1 << to) | (1 << from)) == 0 {
                    continue;
                }
                *link = match listener {
                    Some(recv)
                        if to != from && k.has(from) && percussion(from) == percussion(to) =>
                    {
                        let ray = Ray::direct(g.instruments[from].center, g.instruments[to].center);
                        Link::new(
                            g,
                            [from, to],
                            recv,
                            k.pieces[from].two_heads(from),
                            ray,
                            [1.; 3],
                        )
                    }
                    _ => Link::default(),
                };
            }
        }
        self.reflections(k, g, moved, tuned);
    }

    pub(super) fn render(&self, coupling: f32) -> Box<Transfer> {
        let mut paths = Box::<Transfer>::default();
        // Attenuate only. Symmetric pressure spreading survives crowding,
        // but adding more and more near-coincident sources cannot give a
        // row unbounded aggregate feedback gain.
        let mut strength = self
            .paths
            .each_ref()
            .map(|row| row.iter().map(|l| l.gain).sum::<f32>());
        for (i, _, link) in self.returns.iter().flat_map(images::Return::edges) {
            strength[i] += link.gain;
        }
        let cap = strength.map(|s| coupling.min(2. / s.max(1.)));
        for (i, row) in paths.rows.iter_mut().enumerate() {
            for (j, link) in self.paths[i].iter().enumerate() {
                link.append(row, j, cap[i].min(cap[j]));
            }
        }
        for (i, j, link) in self.returns.iter().flat_map(images::Return::edges) {
            link.append(&mut paths.rows[i], j, cap[i].min(cap[j]));
        }
        paths
    }
}

impl Engine {
    pub(super) fn propagation(
        &mut self,
        next: Box<Transfer>,
        compatible: bool,
    ) -> Option<Box<Transfer>> {
        if !compatible || self.mics.iter().all(|m| m.history.quiet >= HISTORY) {
            self.transfer_fade.retire(&mut self.transfer);
            return Some(std::mem::replace(&mut self.transfer, next));
        }
        self.transfer_fade
            .offer(&mut self.transfer, next, Transfer::start)
    }

    // Read all delayed samples before writing any new emission. This
    // keeps propagation and the one-frame minimum delay independent of
    // kit iteration order. Never reset the age of a passive receiver.
    pub(super) fn receive(&mut self) -> [f32; N] {
        // Dispatch once for the entire feedback graph. Keep the path
        // sums ordered so a different SIMD level cannot alter the next bounce.
        dispatch!(Level::new(), simd => self.receive_native(simd))
    }

    #[inline(always)]
    fn receive_native(&mut self, simd: impl Simd) -> [f32; N] {
        let mut drives = [0.; N];
        let blend = self.transfer_fade.previous();
        if self.state.kit.coupling == 0. && blend.is_none() {
            return drives;
        }
        for (i, drive) in drives.iter_mut().enumerate() {
            let v = &mut self.voices[i];
            let unstruck = if tom(i) { 1. - v.onset() } else { 0. };
            let activity = if let Some(held) = self.release[i].receiving() {
                // All in-flight transitions now refer to the queued surface.
                Transfer::pressure::<false>(held, simd, i, v, &self.mics, unstruck, 1.)
            } else if let Some((old, w)) = &blend
                && self.transfer.changed & (1 << i) != 0
            {
                Transfer::pressure::<true>(&old.rows[i], simd, i, v, &self.mics, unstruck, *w)
                    + Transfer::pressure::<true>(
                        &self.transfer.rows[i],
                        simd,
                        i,
                        v,
                        &self.mics,
                        unstruck,
                        1. - w,
                    )
            } else {
                Transfer::pressure::<false>(
                    &self.transfer.rows[i],
                    simd,
                    i,
                    v,
                    &self.mics,
                    unstruck,
                    1.,
                )
            };
            let [x, y, a, b] = activity.to_array();
            *drive = x.max(y).max(a.max(b) * unstruck);
        }
        if blend.is_some() {
            self.transfer_fade
                .advance(&mut self.transfer, Transfer::start);
        }
        drives
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_front_preserves_fractional_delay_across_wrap() {
        let mut m = Mics::new();
        let k = Kit::default();
        let voice = Voice::new(ROTO, k.pieces[ROTO]);
        let path = Path {
            delay: 4,
            fraction: 0.25,
            gain: 0.5,
            ..Default::default()
        };
        m.history.pos = HISTORY - 2;
        for i in 0..6 {
            let x = f32::from(i == 0);
            m.capture(ROTO, [x, 0.], &voice, &mut Default::default());
            let actual = path.wave(&m.history).to_array();
            assert_eq!(actual, [[0., 0., 0., 0.375, 0.125, 0.][i], 0., 0., 0.]);
        }
    }

    fn charged(state: Setup) -> Engine {
        let mut e = Engine::new(state, Default::default());
        for n in 0..2000 {
            let signal = (n as f32 * 0.087).sin() * 0.6;
            e.mics[KICK].capture(KICK, [signal, 0.], &e.voices[KICK], &mut Default::default());
        }
        e
    }

    #[test]
    fn moving_a_drum_mixes_two_fixed_flights_without_sweeping_or_boosting_the_return() {
        let mut s = Setup::default();
        s.kit.space.treatment.reflected_coupling = true;
        let mut e = charged(s);
        let before = e.receive()[SNARE];
        let initial = e.voices[SNARE].field();
        s.kit.positions.0[SNARE] = [0.2, 0.67];
        let mut target = charged(s);
        let after = target.receive()[SNARE];
        let final_field = target.voices[SNARE].field();
        assert!(before > 0. && after > 0. && (before - after).abs() > 1e-5);
        e.edit(s, false);
        let frames = microphones::MOTION;
        for n in 0..=frames {
            // Probe the same pressure history throughout the transition.
            e.voices[SNARE].retire();
            let level = e.receive()[SNARE];
            let w = f32::from(frames - n) / f32::from(frames);
            let old = w * w * (3. - 2. * w);
            assert!(level <= old * before + (1. - old) * after + 1e-6);
            let actual = e.voices[SNARE].field();
            for (i, &v) in actual.as_flattened().iter().enumerate() {
                let expected =
                    old * initial.as_flattened()[i] + (1. - old) * final_field.as_flattened()[i];
                assert!(
                    (v - expected).abs() < 1e-8,
                    "frame {n} axis {i}: {v} vs {expected}"
                );
            }
        }
        assert!(!e.transfer_fade.moving());
        assert_eq!(e.voices[SNARE].field(), final_field);
    }

    #[test]
    fn rapid_pressure_edits_converge_and_stale_drums_cannot_be_excited_after_removal() {
        let mut s = Setup::default();
        let mut e = charged(s);
        let frames = usize::from(microphones::MOTION);
        for n in 0..8 {
            s.kit.positions.0[SNARE][0] = 0.11 + n as f32 * 0.08;
            e.edit(s, false);
            for _ in 0..17 {
                e.receive();
            }
        }
        let mut clean = charged(s);
        for _ in 0..2 * frames {
            e.receive();
        }
        assert!(!e.transfer_fade.moving());
        assert_eq!(e.receive(), clean.receive());

        s.kit.coupling = 0.;
        e.edit(s, false);
        assert_eq!(e.receive(), clean.receive());
        for _ in 0..frames {
            e.receive();
        }
        assert_eq!(e.receive(), [0.; N]);
        s.kit.coupling = 0.65;
        e.edit(s, false);
        assert!(e.transfer_fade.moving());
        s.kit.present &= !(1 << SNARE);
        e.edit(s, false);
        assert!(!e.transfer_fade.moving());
        assert_eq!(e.receive()[SNARE], 0.);
    }

    #[test]
    fn crowded_kit_caps_the_sum_of_incoming_and_outgoing_pressure() {
        let mut kit = Kit {
            present: (1 << N) - 1,
            coupling: 1.,
            ..Default::default()
        };
        kit.space.treatment.reflected_coupling = true;
        kit.space.treatment.quality = acoustics::Quality::Detailed;
        kit.positions.0.fill([0.5, 0.5]);
        for s in &mut kit.placement.stands {
            s.height = Some(0.9);
        }
        let g = Geometry::new(&kit);
        let net = Network::new(&kit, &g, &Plates::default(), None);
        let full = net.render(1.);
        let mut outgoing = [0.; N];
        for (i, row) in full.rows.iter().enumerate() {
            let mut incoming = 0.;
            for path in row.iter().flat_map(|q| &q.paths) {
                assert!(path.delay >= 1 && path.delay < PRESSURE_HISTORY);
                assert!(path.gain.abs() <= net.paths[i][path.from].gain);
                incoming += path.gain.abs();
                outgoing[path.from] += path.gain.abs();
            }
            assert!(incoming <= 2.00001);
        }
        assert!(outgoing.iter().all(|&v| v <= 2.00001));
    }
}
