//! Geometry and send weights are built once on the producer. No source
//! position, polar pattern or transcendental function is needed at playback.
use super::*;

#[derive(Default)]
pub(super) struct Network {
    pub lengths: [usize; LINES],
    pub losses: [Bands; LINES],
}

// Stratified, non-symmetric wall samples. Unlike a stereo decorrelator,
// these directions are fixed in the room irrespective of microphone motion.
const SCATTER: [[f32; 3]; LINES] = [
    [0., 0.31, 0.72],
    [0.71, 0.46, 0.],
    [0.85, 1., 0.25],
    [0.35, 0.61, 1.],
    [1., 0.32, 0.89],
    [0.25, 0., 0.25],
    [0., 0.84, 0.33],
    [1., 0.75, 0.38],
];

fn attenuation(distance: f32, seconds: f32) -> f32 {
    if seconds <= 0. {
        return 0.;
    }
    (-3. * std::f32::consts::LN_10 * distance / (SOUND_SPEED * seconds)).exp()
}

// Incommensurate flight times prevent the entire network recurring at
// one basic rate. Keep the eight delays distinct in cube-shaped rooms.
fn next_prime(samples: usize, used: &[usize]) -> usize {
    let mut n = samples | 1;
    while used.contains(&n)
        || (3..)
            .step_by(2)
            .take_while(|d| d * d <= n)
            .any(|d| n.is_multiple_of(d))
    {
        n += 2;
    }
    n
}

// A one-pole transition is broad. Solve for the three controls using
// the actual complex digital response at each band centre, instead
// of treating the bands as brick walls. Bounded parameters keep even
// unattainably steep targets passive during automation.
fn loop_gains(target: Bands) -> Bands {
    let response = [125., 1000., 4000.].map(|f| {
        let w = (std::f32::consts::PI * f / RATE).tan();
        CROSSOVERS.map(|a| {
            let r = w * (1. - a) / a;
            let re = 1. / (1. + r * r);
            [re, -r * re]
        })
    });
    let mut g = target;
    for _ in 0..6 {
        let [l, m, h] = g;
        g = std::array::from_fn(|i| {
            let [p, q] = response[i];
            let x = h + (m - h) * q[0] + (l - m) * p[0];
            let y = (m - h) * q[1] + (l - m) * p[1];
            (g[i] + (target[i] - (x * x + y * y).sqrt())).clamp(0., 0.9999)
        });
    }
    g
}

impl Network {
    fn new(g: &Geometry, decay: &Decay) -> Self {
        let mut lengths = [0; LINES];
        for (i, ratio) in [0.61, 0.69, 0.83, 0.92, 1.04, 1.12, 1.29, 1.50]
            .into_iter()
            .enumerate()
        {
            let axis = g.bounds.size[[0, 2, 1, 2, 0, 1, 0, 0][i]];
            let metres = 0.85 * ratio * decay.free_path + 0.10 * axis;
            lengths[i] = next_prime(travel(metres).round() as usize, &lengths[..i]);
            debug_assert!(lengths[i] + travel(g.bounds.size.norm()).ceil() as usize + 1 < CAPACITY);
        }
        let losses = lengths.map(|t| {
            loop_gains(
                decay
                    .seconds
                    .map(|s| attenuation(t as f32 * SOUND_SPEED / RATE, s)),
            )
        });
        Self { lengths, losses }
    }
}

struct Source {
    id: usize,
    front: [paths::Tap; LINES],
    back: Option<Box<[paths::Tap; LINES]>>,
}
impl Source {
    fn new(id: usize, k: &Kit, g: &Geometry, ends: &[Point; LINES], decay: &Decay) -> Self {
        let projector = Projector {
            id,
            target: Destination::Room(0),
            geometry: g,
            kit: k,
        };
        // For a unit impulse the image density in a spherical shell of
        // thickness dl is 4πr² dl / V. The 1/r² spreading cancels r²;
        // share that energy between the eight ray bundles.
        let strength =
            (4. * std::f32::consts::PI * decay.free_path / (LINES as f32 * decay.volume)).sqrt();
        let taps = |rear| {
            ends.map(|point| {
                let ray = Ray::direct(projector.origin(rear), point);
                let (mut gain, cancellation) = projector.radial(ray, rear);
                for (value, decay) in gain.iter_mut().zip(decay.seconds) {
                    *value *= strength * attenuation(ray.distance, decay);
                }
                Arrival {
                    ray,
                    gain,
                    cancellation,
                }
                .tap(0.)
            })
        };
        Self {
            id,
            front: taps(false),
            back: matches!(kind(id), KICK | SNARE).then(|| Box::new(taps(true))),
        }
    }

    fn pressure(&self, history: &History) -> [f32; LINES] {
        let pos = history.pos.wrapping_sub(1);
        let mut sum = self.front.map(|t| t.sample(&history.air, pos).reduce_add());
        if let Some(back) = &self.back {
            for (s, t) in sum.iter_mut().zip(back.iter()) {
                *s += t.sample(&history.back, pos).reduce_add();
            }
        }
        sum
    }
}

pub(super) struct Return {
    pub delay: usize,
    pub fraction: f32,
    pub level: f32,
}

pub(super) struct Listener {
    pub target: Destination,
    pub bass: bass::Observer,
    pub bus: usize,
    pub side: usize,
    pub lane: usize,
    pub taps: [Return; LINES],
    pub frames: [f32; 4],
}

#[derive(Default)]
pub(super) struct Mix {
    pub injection: Vec<(usize, f32x4)>,
    pub outputs: Vec<Listener>,
    pub coords: Vec<bass::Coordinate>,
    pub next: usize,
}

impl Mix {
    fn sources(&mut self, k: &Kit, weights: impl Fn(usize) -> [f32; 4]) {
        for i in (0..N).filter(|&i| k.has(i)) {
            let w = weights(i);
            if w != [0.; 4] {
                self.injection.push((i, f32x4::new(w)));
            }
        }
    }
}

struct Array<'a> {
    modes: &'a [acoustics::modes::Mode],
    k: &'a Kit,
    g: &'a Geometry,
    ends: [Point; LINES],
    decay: Decay,
    solo: usize,
}

impl Array<'_> {
    fn add(&self, mix: &mut Mix, lane: usize, dest: Destination) {
        let mic = dest.mic(self.g);
        let (bus, side, gain, group) = match dest {
            Destination::Close(i, bottom) => {
                let p = self.k.pieces[i];
                let polarity = if bottom && p.invert { -1. } else { 1. };
                (
                    i,
                    0,
                    0.18 * self.k.bleed * p.mic(bottom).level * polarity,
                    1 + usize::from(bottom),
                )
            }
            Destination::Overhead(side) => (
                OVERHEAD,
                side,
                0.74 * self.k.overhead * self.k.reflections,
                3,
            ),
            // Solo and pair gain are applied downstream of the IR switch.
            Destination::Room(side) => (ROOM, side, 1., 4),
        };
        if gain == 0. || mic.internal || (self.solo != 0 && self.solo != group) {
            return;
        }
        let taps = self.ends.map(|origin| {
            let ray = Ray::direct(origin, mic.position);
            let samples = travel(ray.distance);
            Return {
                delay: samples as usize,
                fraction: samples.fract(),
                level: gain * ray.response(mic) * attenuation(ray.distance, self.decay.seconds[1]),
            }
        });
        mix.outputs.push(Listener {
            target: dest,
            bass: bass::Observer::new(self.modes, mic, gain),
            bus,
            side,
            lane,
            taps,
            frames: [0.; 4],
        });
    }

    fn mixes(&self) -> [Mix; PACKS] {
        let mut mixes: [Mix; PACKS] = std::array::from_fn(|_| Mix::default());
        let k = self.k;
        // The two shared arrays and the two existing spot spill groups
        // normally fit in one SIMD pack. A non-default spill row gets
        // its own lane so disabling a single source also mutes its tail.
        mixes[0].sources(k, |i| {
            let c = &k.channels[i];
            [
                c.room,
                c.overhead,
                f32::from(!percussion(i)),
                f32::from(percussion(i)),
            ]
        });
        for side in 0..2 {
            self.add(&mut mixes[0], 0, Destination::Room(side));
            self.add(&mut mixes[0], 1, Destination::Overhead(side));
        }
        let mut custom = [false; PACKS];
        for i in (0..N).filter(|&i| k.has(i)) {
            let (pack, lane) = if k.channels[i].spill == [1.; N] {
                (0, 2 + usize::from(percussion(i)))
            } else {
                custom[1 + i / 4] = true;
                (1 + i / 4, i % 4)
            };
            for bottom in [false, true] {
                self.add(&mut mixes[pack], lane, Destination::Close(i, bottom));
            }
        }
        for (pack, mix) in mixes[1..]
            .iter_mut()
            .enumerate()
            .filter(|(i, _)| custom[1 + i])
        {
            mix.sources(k, |i| {
                std::array::from_fn(|lane| {
                    let d = pack * 4 + lane;
                    if d >= N || percussion(d) != percussion(i) {
                        0.
                    } else if d == i {
                        1.
                    } else {
                        k.channels[d].spill[i]
                    }
                })
            });
        }
        for mix in &mut mixes {
            if !mix.injection.is_empty() {
                mix.coords
                    .resize(self.modes.len(), bass::Coordinate::default());
            }
        }
        mixes
    }
}

#[derive(Default)]
pub struct Layout {
    chamber: Option<bass::Chamber>,
    network: Network,
    sources: Vec<Source>,
    mixes: [Mix; PACKS],
}

impl Layout {
    pub fn new(k: &Kit, g: &Geometry, solo: usize) -> Self {
        let decay = k.space.decay();
        if decay.seconds == [0.; 3] {
            return Self::default();
        }
        let ends = SCATTER.map(|p| Point::from(p).component_mul(&g.bounds.size));
        let sources = (0..N)
            .filter(|&i| k.has(i))
            .map(|i| Source::new(i, k, g, &ends, &decay))
            .collect();
        let network = Network::new(g, &decay);
        let mut spectrum = if k.space.treatment.modes {
            k.space.spectrum()
        } else {
            acoustics::modes::Spectrum::default()
        };
        // Stable order lets ringing modes survive frequency crossings
        // during a change of dimensions, without real-time sorting.
        spectrum.modes.sort_by_key(|m| m.order);
        let mixes = Array {
            modes: &spectrum.modes,
            k,
            g,
            ends,
            decay,
            solo,
        }
        .mixes();
        Self {
            chamber: (!spectrum.modes.is_empty()).then(|| bass::Chamber::new(g, k, spectrum)),
            network,
            sources,
            mixes,
        }
    }
    pub fn inherit(&mut self, old: &Self) {
        if let (Some(now), Some(was)) = (&mut self.chamber, &old.chamber) {
            now.inherit(was, &mut self.mixes, &old.mixes);
        }
    }

    pub(super) fn pressure(&mut self, mics: &[Mics; N]) -> [[f32; LINES]; N] {
        if let Some(chamber) = &mut self.chamber {
            chamber.step(mics, &mut self.mixes);
        }
        let mut input = [[0.; LINES]; N];
        for s in &self.sources {
            let h = &mics[s.id].history;
            if h.quiet < HISTORY {
                input[s.id] = s.pressure(h);
            }
        }
        input
    }
    pub(super) fn endpoint<'a>(
        &'a mut self,
        i: usize,
        inlet: &'a [[f32; LINES]; N],
    ) -> Option<Endpoint<'a>> {
        let mix = &mut self.mixes[i];
        (!mix.injection.is_empty()).then_some(Endpoint {
            mix,
            room: &self.network,
            bass: self.chamber.as_ref(),
            inlet,
        })
    }
}
