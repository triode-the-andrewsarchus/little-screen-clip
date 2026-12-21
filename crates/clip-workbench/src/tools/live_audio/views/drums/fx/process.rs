//! Stereo processors with independent circular histories. Changing an
//! algorithm invalidates its prior history in O(1) without clearing a delay.
use super::super::voice::RATE;
use super::*;
use std::f32::consts::TAU;
type Stereo = [f32; 2];
const LEN: usize = 32768;
const MS: f32 = RATE / 1000.;
fn amp(db: f32) -> f32 {
    10f32.powf(db / 20.)
}
fn smooth(ms: f32) -> f32 {
    1. - (-1. / (ms * MS)).exp()
}
fn cutoff(hz: f32) -> f32 {
    1. - (-TAU * hz / RATE).exp()
}
fn peak(x: Stereo) -> f32 {
    x[0].abs().max(x[1].abs())
}
fn approach(y: &mut f32, x: f32, a: f32) -> f32 {
    *y += (x - *y) * a;
    *y
}
fn blend(a: Stereo, b: Stereo, mix: f32) -> Stereo {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * mix)
}

pub(in super::super) struct Rack {
    units: Box<[Unit]>,
    count: usize,
}
impl Default for Rack {
    fn default() -> Self {
        let units = (0..SLOTS)
            .map(|_| Unit {
                delay: vec![[0.; 2]; LEN].into_boxed_slice(),
                ..Default::default()
            })
            .collect();
        Self { units, count: 0 }
    }
}
impl Rack {
    pub fn set(&mut self, c: &Chain) {
        self.count = 0;
        for (i, (u, s)) in self.units.iter_mut().zip(c.slots).enumerate() {
            u.set(s, c.bypass);
            if u.active {
                self.count = i + 1;
            }
        }
    }
    pub fn run(&mut self, mut x: Stereo) -> Stereo {
        let key = peak(x);
        for u in &mut self.units[..self.count] {
            if u.active {
                x = blend(x, u.sample(x, key), u.insert.mix);
            }
        }
        x
    }
}
#[derive(Default)]
struct Memory {
    head: usize,
    age: usize,
    hold: usize,
    lfo: f32,
    env: Stereo,
    gain: f32,
    y: Stereo,
    z: Stereo,
    stages: [Stereo; 6],
}
#[derive(Default)]
struct Unit {
    active: bool,
    insert: Insert,
    coef: [f32; 4],
    delay: Box<[Stereo]>,
    mem: Memory,
}
impl Unit {
    fn set(&mut self, s: Insert, bypass: bool) {
        let active = !bypass && !s.bypass && s.effect != Empty && s.mix > 0.;
        if self.insert.effect != s.effect || active != self.active {
            self.mem = Memory::default();
        }
        self.active = active;
        self.insert = s;
        let [a, b, c, d] = s.values;
        self.coef = match s.effect {
            Gate | Trigger => [amp(a), smooth(b), c * MS, smooth(d)],
            Transient => [amp(a), amp(b), smooth(c), smooth(0.45)],
            Limit => [amp(a), smooth(b), 0., 0.],
            Squeeze => [amp(a), 1. - 1. / b, smooth(c), amp(d)],
            Bands => [amp(a), 1. - 1. / b, cutoff(c), amp(d)],
            Bell | LowPass | HighPass => [(TAU * 0.5 * a / RATE).tan(), 1. / b, amp(c) - 1., 0.],
            Wah => [a, 1. / b, amp(c), smooth(d)],
            Tape | Valve | Fuzz | Excite => [amp(a), cutoff(b), amp(c), 0.],
            Crush => [2f32.powf(a.round() - 1.), b.round(), 0., 0.],
            Echo | Dub => [a * MS, b / 100., cutoff(c), d / 100.],
            Chorus | Phase | Flange | Tremolo => [
                a / RATE,
                b / 100.,
                if s.effect == Tremolo {
                    c / 360.
                } else {
                    c / 100.
                },
                0.,
            ],
            Hall | Plate | Room => [
                10f32.powf(-3. * self.mean_time() / a),
                b * MS,
                1. - c / 100.,
                d / 100.,
            ],
            Inverse => [a * MS, b * MS, 1. - c / 100., 0.],
            Empty => [0.; 4],
        };
    }
    fn sample(&mut self, x: Stereo, key: f32) -> Stereo {
        match self.insert.effect {
            Gate | Trigger => self.gate(x, key),
            Squeeze | Bands | Transient | Limit => self.dynamics(x),
            Bell | LowPass | HighPass | Wah => self.filter(x),
            Tape | Valve | Fuzz | Crush | Excite => self.colour(x),
            Chorus | Flange | Phase | Tremolo => self.modulate(x),
            Echo | Dub => self.echo(x),
            Room | Plate | Hall => self.reverb(x),
            Inverse => self.inverse(x),
            Empty => x,
        }
    }
    fn gate(&mut self, x: Stereo, key: f32) -> Stereo {
        let [threshold, attack, hold, release] = self.coef;
        let edge = if self.insert.effect == Trigger {
            let fast = approach(&mut self.mem.env[0], key, smooth(1.5));
            let slow = approach(&mut self.mem.env[1], key, smooth(42.));
            fast > 2.35 * slow
        } else {
            true
        };
        if edge && key >= threshold {
            self.mem.hold = hold as usize + 1;
        }
        let open = self.mem.hold > 0;
        self.mem.hold = self.mem.hold.saturating_sub(1);
        let env = approach(
            &mut self.mem.gain,
            f32::from(open),
            if open { attack } else { release },
        );
        x.map(|v| v * env)
    }
    fn dynamics(&mut self, x: Stereo) -> Stereo {
        let [a, b, c, d] = self.coef;
        let m = &mut self.mem;
        let p = peak(x);
        match self.insert.effect {
            Limit => {
                let detector = approach(&mut m.env[0], p, b).max(p);
                m.env[0] = detector;
                x.map(|v| v * a / detector.max(a))
            }
            Transient => {
                let fast = approach(&mut m.env[0], p, d);
                let slow = approach(&mut m.env[1], p, c);
                let edge = ((fast - slow) / (fast + 0.00001)).clamp(0., 1.);
                x.map(|v| v * (b + (a - b) * edge))
            }
            Bands => {
                let lo: Stereo = std::array::from_fn(|i| approach(&mut m.y[i], x[i], c));
                let hi: Stereo = std::array::from_fn(|i| x[i] - lo[i]);
                let l = compress(&mut m.env[0], peak(lo), a, b, smooth(110.));
                let h = compress(&mut m.env[1], peak(hi), a, b, smooth(45.));
                std::array::from_fn(|i| d * (l * lo[i] + h * hi[i]))
            }
            _ => {
                let gain = compress(&mut m.env[0], p, a, b, c);
                x.map(|v| (v * gain * d).tanh())
            }
        }
    }
    fn filter(&mut self, x: Stereo) -> Stereo {
        let [mut g, k, c, release] = self.coef;
        let m = &mut self.mem;
        if self.insert.effect == Wah {
            let p = peak(x);
            let speed = if p > m.gain { smooth(3.) } else { release };
            let env = approach(&mut m.gain, p, speed);
            g = (TAU * 0.5 * (g * (1. + c * env)).min(16000.) / RATE).tan();
        }
        let scale = 1. / (1. + g * (g + k));
        std::array::from_fn(|i| {
            let band = (m.y[i] + g * (x[i] - m.z[i])) * scale;
            let low = m.z[i] + g * band;
            m.y[i] = 2. * band - m.y[i];
            m.z[i] = 2. * low - m.z[i];
            match self.insert.effect {
                Bell => x[i] + k * band * c,
                LowPass => low,
                HighPass => x[i] - k * band - low,
                _ => k * band,
            }
        })
    }
    fn colour(&mut self, x: Stereo) -> Stereo {
        let [drive, tone, out, _] = self.coef;
        if self.insert.effect == Crush {
            if self.mem.hold == 0 {
                self.mem.y = x.map(|v| (v * drive).round() / drive);
                self.mem.hold = tone as usize;
            }
            self.mem.hold -= 1;
            return self.mem.y;
        }
        std::array::from_fn(|i| {
            let v = x[i] * drive;
            let lo = approach(&mut self.mem.y[i], v, tone);
            let wet = match self.insert.effect {
                Excite => v / drive + (v - lo).tanh() * 0.25,
                Fuzz => lo.clamp(-0.65, 0.65),
                Valve => {
                    let shifted = (lo + 0.18).tanh() - 0.18f32.tanh();
                    shifted - approach(&mut self.mem.z[i], shifted, cutoff(18.))
                }
                _ => (0.75 * lo + 0.25 * v).tanh(),
            };
            out * wet
        })
    }
    fn read(&self, n: usize) -> Stereo {
        if n > self.mem.age {
            return [0.; 2];
        }
        self.delay[self.mem.head.wrapping_sub(n) & (LEN - 1)]
    }
    fn push(&mut self, x: Stereo) {
        self.delay[self.mem.head] = x;
        self.mem.head = (self.mem.head + 1) & (LEN - 1);
        self.mem.age = (self.mem.age + 1).min(LEN);
    }
    fn advance(&mut self, rate: f32) -> f32 {
        self.mem.lfo = (self.mem.lfo + rate).fract();
        self.mem.lfo
    }
    fn modulate(&mut self, x: Stereo) -> Stereo {
        let [rate, depth, fb, _] = self.coef;
        let phase = self.advance(rate);
        let kind = self.insert.effect;
        let y = std::array::from_fn(|i| {
            let offset = if kind == Tremolo { fb } else { 0.25 };
            let wave = ((phase + i as f32 * offset) * TAU).sin();
            match kind {
                Tremolo => x[i] * (1. - depth * 0.5 * (1. - wave)),
                Phase => {
                    let a = 0.6 + 0.35 * depth * wave;
                    let mut v = x[i] + fb * self.mem.y[i];
                    for stage in &mut self.mem.stages {
                        let y = stage[i] - a * v;
                        stage[i] = v + a * y;
                        v = y;
                    }
                    v
                }
                _ => {
                    let d = MS
                        * if kind == Chorus {
                            16. + wave * depth * 6.
                        } else {
                            2.5 + wave * depth * 2.35
                        };
                    let t = d as usize;
                    let v = self.read(t)[i];
                    v + (self.read(t + 1)[i] - v) * d.fract()
                }
            }
        });
        self.mem.y = y;
        self.push(std::array::from_fn(|i| x[i] + fb * y[i]));
        y
    }
    fn echo(&mut self, x: Stereo) -> Stereo {
        let [time, fb, tone, ping] = self.coef;
        let wobble = if self.insert.effect == Dub {
            12. * (TAU * self.advance(0.65 / RATE)).sin()
        } else {
            0.
        };
        let d = time + wobble;
        let y = blend(self.read(d as usize), self.read(d as usize + 1), d.fract());
        let feedback = blend(y, [y[1], y[0]], ping);
        let next = std::array::from_fn(|i| {
            let signal = x[i] + fb * approach(&mut self.mem.y[i], feedback[i], tone);
            if self.insert.effect == Dub {
                (signal * 2.).tanh() * 0.5
            } else {
                signal
            }
        });
        self.push(next);
        y
    }
    fn lengths(&self) -> [usize; 4] {
        match self.insert.effect {
            Room => [397, 523, 601, 743],
            Plate => [787, 911, 1061, 1229],
            _ => [1451, 1663, 1973, 2269],
        }
    }
    fn mean_time(&self) -> f32 {
        self.lengths().iter().sum::<usize>() as f32 / (RATE * 4.)
    }
    // Four independent lines per side with a lossless Householder junction.
    // Use disjoint segments and a pre-delay in the same fixed allocation.
    fn reverb(&mut self, x: Stereo) -> Stereo {
        let [feedback, pre, damping, width] = self.coef;
        let lengths = self.lengths();
        let m = &mut self.mem;
        let pos = m.head;
        self.delay[pos & 8191] = x;
        let launch = if m.age < pre as usize {
            [0.; 2]
        } else {
            self.delay[pos.wrapping_sub(pre as usize) & 8191]
        };
        let mut y = [0.; 2];
        let indices = std::array::from_fn::<_, 4, _>(|j| 8192 + j * 4096 + pos % lengths[j]);
        let delayed = std::array::from_fn::<_, 4, _>(|j| {
            let raw = if m.age >= lengths[j] {
                self.delay[indices[j]]
            } else {
                [0.; 2]
            };
            std::array::from_fn::<_, 2, _>(|i| approach(&mut m.stages[j][i], raw[i], damping))
        });
        for i in 0..2 {
            let other = 1 - i;
            let sum = delayed.iter().map(|v| v[i]).sum::<f32>() * 0.5;
            for j in 0..4 {
                let drive = if j % 2 == 0 { launch[i] } else { launch[other] };
                let sign = if j == i || j == 3 { -1. } else { 1. };
                self.delay[indices[j]][i] = drive * 0.5 + feedback * (delayed[j][i] - sum);
                y[i] += sign * 0.5 * delayed[j][i];
            }
        }
        m.head = m.head.wrapping_add(1);
        m.age = (m.age + 1).min(LEN);
        let mid = (y[0] + y[1]) * 0.5;
        y.map(|v| mid + (v - mid) * width)
    }
    fn inverse(&mut self, x: Stereo) -> Stereo {
        let [rise, pre, damping, _] = self.coef;
        let mut y = [0.; 2];
        for j in 0..24 {
            let t = (j as f32 + 1.) / 24.;
            let tap = self.read((pre + rise * t * t) as usize);
            for i in 0..2 {
                let sign = if (j * 13 + i * 7) % 19 < 9 { -1. } else { 1. };
                y[i] += sign * t * t * tap[(i + j % 2) % 2] * 0.42;
            }
        }
        self.push(x);
        std::array::from_fn(|i| approach(&mut self.mem.y[i], y[i], damping))
    }
}
fn compress(env: &mut f32, p: f32, t: f32, ratio: f32, release: f32) -> f32 {
    let speed = if p > *env { smooth(0.32) } else { release };
    let level = approach(env, p, speed);
    (t / level.max(t)).powf(ratio)
}
