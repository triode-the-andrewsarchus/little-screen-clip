//! A single eight-line scattering network, observed at each capsule. Each
//! lane is a linear combination of source pressures through the *same*
//! operator. This keeps individual mixer sends without assigning different
//! decay, echoes or decorrelation to different microphone groups.
use super::*;
use acoustics::{Bands, Decay};
use paths::{Arrival, Destination, Projector};
use wide::f32x4;

// tan(pi*f/fs) / (1 + tan(pi*f/fs)) at 300 and 2000 Hz.
const CROSSOVERS: [f32; 2] = [0.019_259_274, 0.116_336_51];
const LINES: usize = 8;
const PACKS: usize = 1 + N.div_ceil(4);
const CAPACITY: usize = 4096;
type Frame = [f32x4; LINES];

mod bass;
pub use bass::Resonances;
mod layout;
pub(in super::super) use layout::{Layout, Survey};
use layout::{Mix, Network};

#[derive(Default)]
struct Absorber {
    low: f32x4,
    high: f32x4,
}

impl Absorber {
    // Trapezoidal one-poles. Adjacent bands sum to unity when their
    // gains agree. Unlike a plain feedback lowpass this preserves the
    // target attenuation even at Nyquist.
    fn apply(&mut self, input: f32x4, loss: Bands) -> f32x4 {
        let pole = |memory: &mut f32x4, a: f32| {
            let delta = (input - *memory) * a;
            let value = *memory + delta;
            let next = value + delta;
            *memory = next & next.abs().simd_gt(f32x4::splat(1e-20));
            value
        };
        let low = pole(&mut self.low, CROSSOVERS[0]);
        let mid = pole(&mut self.high, CROSSOVERS[1]);
        input * loss[2] + mid * (loss[1] - loss[2]) + low * (loss[0] - loss[1])
    }
}

struct Bank {
    lines: [[Box<[f32; CAPACITY + 4]>; 4]; LINES],
    damping: [Absorber; LINES],
    cursor: usize,
    valid: usize,
}

impl Bank {
    fn new() -> Self {
        Self {
            lines: std::array::from_fn(|_| {
                std::array::from_fn(|_| vec![0.; CAPACITY + 4].try_into().unwrap())
            }),
            damping: std::array::from_fn(|_| Absorber::default()),
            cursor: 0,
            valid: 0,
        }
    }

    fn reset(&mut self) {
        if self.valid > 0 {
            self.valid = 0;
            self.damping = std::array::from_fn(|_| Absorber::default());
        }
    }

    #[inline]
    fn read(&self, i: usize, age: usize) -> f32x4 {
        if age > self.valid {
            return f32x4::ZERO;
        }
        let j = self.cursor.wrapping_sub(age) & (CAPACITY - 1);
        f32x4::new(std::array::from_fn(|lane| self.lines[i][lane][j]))
    }

    // All eight feedback delays exceed the four-sample batch.
    // Repeating four samples at the wrap point keeps both interpolation
    // reads contiguous. Unwritten slots after deactivation count as zero.
    fn listen(&self, i: usize, lane: usize, age: usize, fraction: f32) -> f32x4 {
        let j = self.cursor.wrapping_sub(age + 1) & (CAPACITY - 1);
        let line = &self.lines[i][lane];
        let mut xs: [f32; 5] = line[j..j + 5].try_into().unwrap();
        if age + 1 > self.valid {
            xs[..(age + 1 - self.valid).min(5)].fill(0.);
        }
        let a = f32x4::new([xs[1], xs[2], xs[3], xs[4]]);
        let b = f32x4::new([xs[0], xs[1], xs[2], xs[3]]);
        a + (b - a) * fraction
    }

    fn feedback(&self, network: &Network) -> Frame {
        std::array::from_fn(|i| self.read(i, network.lengths[i]))
    }

    fn scatter(&mut self, incoming: Frame, delayed: Frame, losses: [Bands; LINES]) {
        let twice_mean = delayed.into_iter().sum::<f32x4>() * (2. / LINES as f32);
        for i in 0..LINES {
            // Householder reflection and a permutation are both
            // orthogonal. The sole loop loss is in the absorber.
            let pressure = incoming[i] + (twice_mean - delayed[(i + 3) % LINES]);
            let sample = self.damping[i].apply(pressure, losses[i]);
            let out = sample & sample.abs().simd_gt(f32x4::splat(1e-20));
            for (line, value) in self.lines[i].iter_mut().zip(out.to_array()) {
                line[self.cursor] = value;
                if self.cursor < 4 {
                    line[CAPACITY + self.cursor] = value;
                }
            }
        }
        self.cursor = (self.cursor + 1) & (CAPACITY - 1);
        self.valid = (self.valid + 1).min(CAPACITY);
    }
}

struct Endpoint<'a> {
    mix: &'a mut Mix,
    bass: Option<&'a bass::Chamber>,
    room: &'a Network,
    inlet: &'a [[f32; LINES]; N],
}

impl Endpoint<'_> {
    fn drive(&self) -> Frame {
        let mut sums = [f32x4::ZERO; LINES];
        for &(id, weights) in &self.mix.injection {
            for (sum, pressure) in sums.iter_mut().zip(self.inlet[id]) {
                *sum += weights * pressure;
            }
        }
        sums
    }

    fn receive(&mut self, bank: &Bank, buses: &mut Levels, gain: f32) {
        let index = self.mix.next;
        if index == 0 {
            for mic in &mut self.mix.outputs {
                let mut sum = f32x4::ZERO;
                for (i, tap) in mic.taps.iter().enumerate() {
                    let delay = self.room.lengths[i] + tap.delay;
                    sum += bank.listen(i, mic.lane, delay, tap.fraction) * tap.level;
                }
                mic.frames = sum.to_array();
            }
        }
        self.mix.next = (index + 1) & 3;
        for mic in &mut self.mix.outputs {
            let diffuse = mic.frames[index];
            let signal = match self.bass {
                Some(room) => mic.bass.mix(room, diffuse),
                None => diffuse,
            } * gain;
            let pair = &mut buses[mic.bus];
            if mic.bus < N {
                pair[0] += signal;
                pair[1] += signal;
            } else {
                pair[mic.side] += signal;
            }
        }
    }
}

impl Bank {
    fn process(
        &mut self,
        mut new: Option<Endpoint<'_>>,
        mut old: Option<Endpoint<'_>>,
        shared_drive: bool,
        t: f32,
        buses: &mut Levels,
    ) {
        let (Some(now), Some(prev)) = (&mut new, &mut old) else {
            let (mut endpoint, gain) = match (new, old) {
                (Some(now), _) => (now, 1. - t),
                (_, Some(prev)) => (prev, t),
                _ => return self.reset(),
            };
            endpoint.receive(self, buses, gain);
            return self.scatter(
                endpoint.drive(),
                self.feedback(endpoint.room),
                endpoint.room.losses,
            );
        };
        // Two stationary taps, never a swept read head. Interpolate
        // before the single feedback loop, not between two ringing rooms.
        now.receive(self, buses, 1. - t);
        prev.receive(self, buses, t);
        let blend = |a: Frame, b: Frame| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let mut delayed = self.feedback(now.room);
        let mut input = now.drive();
        if !shared_drive {
            delayed = blend(delayed, self.feedback(prev.room));
            input = blend(input, prev.drive());
        }
        let loss = std::array::from_fn(|i| {
            std::array::from_fn(|b| now.room.losses[i][b] * (1. - t) + prev.room.losses[i][b] * t)
        });
        self.scatter(input, delayed, loss);
    }
}

pub(in super::super) struct Field {
    banks: [Bank; PACKS],
}

impl Field {
    pub(in super::super) fn new() -> Self {
        Self {
            banks: std::array::from_fn(|_| Bank::new()),
        }
    }
    pub(in super::super) fn process(
        &mut self,
        mics: &[Mics; N],
        buses: &mut Levels,
        plan: &mut Layout,
        old: Option<(&mut Layout, f32)>,
    ) {
        let next = plan.pressure(mics);
        let t = old.as_ref().map_or(0., |(_, t)| *t);
        let mut prior = old.map(|(p, _)| {
            if plan.shared_drive {
                p.follow(plan);
                (None, p)
            } else {
                (Some(p.pressure(mics)), p)
            }
        });
        let shared_drive = plan.shared_drive;
        for (i, bank) in self.banks.iter_mut().enumerate() {
            let now = plan.endpoint(i, &next);
            let prev = prior
                .as_mut()
                .and_then(|(input, p)| p.endpoint(i, input.as_ref().unwrap_or(&next)));
            bank.process(now, prev, shared_drive, t, buses);
        }
    }
}

#[cfg(test)]
mod tests;
