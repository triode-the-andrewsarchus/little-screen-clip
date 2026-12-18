//! Propagation between instruments, upstream of microphones, sends and
//! dynamics. Store the overlap only once per distinct ordered pair.
use super::super::voice::pressure::{Coupling, Incident, Loads, Modes, Receiver};
use super::*;
use wide::f32x4;
mod images;

pub(super) use images::boundary_change;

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
    if metal(from) {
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
pub(super) struct Group {
    modes: Modes,
    pub(super) paths: Vec<Path>,
}
impl Group {
    fn receive<const ATTACK: bool>(
        &self,
        v: &mut Voice,
        sources: &[Mics; N],
        unstruck: f32,
    ) -> f32x4 {
        let mut activity = f32x4::ZERO;
        let mut input = Incident::default();
        for path in &self.paths {
            let history = &sources[path.from].history;
            if history.quiet > path.delay {
                continue;
            }
            let wave = path.wave(history);
            activity += wave.abs();
            let [x, y, a, b] = wave.to_array();
            input.add::<ATTACK>(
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

pub(super) type Transfer = [Vec<Group>; N];
type Matrix = [[Link; N]; N];

pub(super) struct Network {
    receivers: [Option<Receiver>; N],
    paths: Box<Matrix>,
    returns: Vec<images::Return>,
}
impl Network {
    pub(super) fn new(k: &Kit, g: &Geometry, plates: &Plates) -> Self {
        let mut net = Self {
            receivers: std::array::from_fn(|_| None),
            paths: Box::default(),
            returns: Vec::new(),
        };
        net.update(k, g, plates, None, u32::MAX, u32::MAX);
        net
    }

    // A retuned drum has different receiving modes. A moved drum also
    // changes every outgoing path. No mixer operation ever gets here.
    pub(super) fn update(
        &mut self,
        k: &Kit,
        g: &Geometry,
        plates: &Plates,
        prepared: Option<&Banks>,
        moved: u32,
        tuned: u32,
    ) {
        for (to, listener) in self.receivers.iter_mut().enumerate() {
            let rebuild = tuned & (1 << to) != 0;
            if rebuild {
                *listener = k.has(to).then(|| {
                    let p = k.pieces[to];
                    if let Some(voice) = prepared.and_then(|b| b.voices[to].as_deref()) {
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
        for (i, row) in paths.iter_mut().enumerate() {
            for (j, link) in self.paths[i].iter().enumerate() {
                link.append(row, j, cap[i].min(cap[j]));
            }
        }
        for (i, j, link) in self.returns.iter().flat_map(images::Return::edges) {
            link.append(&mut paths[i], j, cap[i].min(cap[j]));
        }
        paths
    }
}

impl Engine {
    // Read all delayed samples before writing any new emission. This
    // keeps propagation and the one-frame minimum delay independent of
    // kit iteration order. Never reset the age of a passive receiver.
    pub(super) fn receive(&mut self) -> [f32; N] {
        let mut drives = [0.; N];
        if self.state.kit.coupling == 0. {
            return drives;
        }
        for (i, row) in self.transfer.iter().enumerate() {
            let v = &mut self.voices[i];
            let unstruck = if tom(i) { 1. - v.onset() } else { 0. };
            let mut activity = f32x4::ZERO;
            for group in row {
                activity += if tom(i) {
                    group.receive::<true>(v, &self.mics, unstruck)
                } else {
                    group.receive::<false>(v, &self.mics, 0.)
                };
            }
            let [x, y, a, b] = activity.to_array();
            drives[i] = x.max(y).max(a.max(b) * unstruck);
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
        let net = Network::new(&kit, &g, &Plates::default());
        let full = net.render(1.);
        let mut outgoing = [0.; N];
        for (i, row) in full.iter().enumerate() {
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
