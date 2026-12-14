//! No file I/O, mutexes or analysis on the PipeWire data thread.
use super::{Route, effects::Chain};
use std::{
    f32::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
};

pub const WAVES: &[&str] = &[
    "Sine",
    "Triangle",
    "Square",
    "Log sweep",
    "White",
    "Pink",
    "Brown",
];
#[derive(Default)]
pub struct Controls {
    pub stop: AtomicBool,
    pub monitor: AtomicBool,
    pub matching: AtomicBool,
    pub level: AtomicU32,
    pub send: AtomicU32,
    pub frequency: AtomicU32,
    pub end: AtomicU32,
    pub seconds: AtomicU32,
    pub wave: AtomicU32,
    pub restart: AtomicBool,
    pub dropped: AtomicU32,
    pub actual_rate: AtomicU32,
    pub failed: AtomicBool,
}
fn value(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub audio: [f32; 2],
    pub dry: f32,
    pub trim: [f32; 2],
}
#[derive(Default)]
pub struct Tone {
    phase: f32,
    elapsed: u32,
    seed: u32,
    brown: f32,
    pink: [f32; 3],
}
impl Tone {
    pub fn next(&mut self, wave: u32, start: f32, end: f32, seconds: f32, rate: f32) -> f32 {
        self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let white = self.seed as f32 / (u32::MAX as f32) * 2. - 1.;
        let phase = self.phase;
        let frequency = if wave == 3 {
            start * (end / start).powf(self.elapsed as f32 / (seconds * rate))
        } else {
            start
        };
        self.phase = (phase + frequency.min(rate * 0.49) / rate).fract();
        self.elapsed += 1;
        if self.elapsed as f32 >= seconds * rate {
            self.elapsed = 0;
        }
        match wave {
            1 => 1. - 4. * (phase - 0.5).abs(),
            2 => {
                if phase < 0.5 {
                    1.
                } else {
                    -1.
                }
            }
            4 => white,
            5 => {
                // Three differently spaced one-pole low-pass bands.
                let mut sum = white * 0.12;
                for (pole, (a, b)) in
                    self.pink
                        .iter_mut()
                        .zip([(0.998, 0.016), (0.96, 0.075), (0.55, 0.29)])
                {
                    *pole = *pole * a + b * white;
                    sum += *pole;
                }
                sum.clamp(-1., 1.)
            }
            6 => {
                self.brown = (0.997 * self.brown + 0.04 * white).clamp(-1., 1.);
                self.brown
            }
            _ => (TAU * phase).sin(),
        }
    }
}
struct Match {
    power: [f32; 2],
    trim: [f32; 2],
    smoothing: f32,
}
impl Match {
    fn new(rate: u32) -> Self {
        Self {
            power: [0.; 2],
            trim: [1.; 2],
            smoothing: 1. - (-2. / rate as f32).exp(),
        }
    }
    fn apply(&mut self, audio: &mut [f32; 2], matched: bool) {
        for (p, x) in self.power.iter_mut().zip(*audio) {
            *p += self.smoothing * (x * x - *p);
        }
        let floor = self.power[0].min(self.power[1]);
        for (ch, x) in audio.iter_mut().enumerate() {
            // Attenuate only, with a -60 dBFS gate and a 12 dB correction limit.
            let target = if !matched {
                1.
            } else if floor < 1e-6 {
                self.trim[ch]
            } else {
                (floor / self.power[ch]).sqrt().max(0.25119)
            };
            self.trim[ch] += self.smoothing * (target - self.trim[ch]);
            *x *= self.trim[ch];
        }
    }
}

pub struct Engine {
    pub controls: Arc<Controls>,
    pub rate: u32,
    route: Route,
    tone: Tone,
    matcher: Match,
    effects: Chain,
    queue: rtrb::Producer<Frame>,
    monitor_gain: f32,
    send_gain: f32,
}
impl Engine {
    pub fn new(
        route: Route,
        rate: u32,
        effects: Chain,
        controls: Arc<Controls>,
        queue: rtrb::Producer<Frame>,
    ) -> Self {
        Self {
            route,
            rate,
            effects,
            controls,
            queue,
            matcher: Match::new(rate),
            tone: Tone::default(),
            monitor_gain: 0.,
            send_gain: 0.,
        }
    }
    pub fn process(&mut self, inputs: [&[f32]; 3], mut outputs: [&mut [f32]; 3], count: usize) {
        let c = &*self.controls;
        let monitor = if c.monitor.load(Relaxed) {
            value(&c.level)
        } else {
            0.
        };
        let send = if self.route == Route::Pedals {
            value(&c.send)
        } else {
            0.
        };
        let matched = c.matching.load(Relaxed);
        let wave = c.wave.load(Relaxed);
        let (start, end, seconds) = (value(&c.frequency), value(&c.end), value(&c.seconds));
        if c.restart.swap(false, Relaxed) {
            self.tone = Tone::default();
        }
        for offset in (0..count).step_by(256) {
            let n = 256.min(count - offset);
            let mut block = [[0.; 256]; 2];
            let mut dry = [0.; 256];
            for (i, d) in dry[..n].iter_mut().enumerate() {
                let [l, r, di] = inputs.map(|s| {
                    s.get(offset + i)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(0.)
                });
                *d = if self.route.instrument() { di } else { l };
                let [left, right] = match self.route {
                    Route::Tone => {
                        let x = self.tone.next(wave, start, end, seconds, self.rate as f32);
                        *d = x;
                        [x; 2]
                    }
                    Route::Direct => [di; 2],
                    Route::Pedals => [l, r],
                    Route::Mic => [l; 2],
                    Route::Pair => {
                        let mut pair = [l, r];
                        self.matcher.apply(&mut pair, matched);
                        pair
                    }
                };
                block[0][i] = left;
                block[1][i] = right;
            }
            for (ch, buf) in block.iter_mut().enumerate() {
                self.effects.apply(ch, &mut buf[..n]);
            }
            for (i, d) in dry[..n].iter().copied().enumerate() {
                self.monitor_gain += (monitor - self.monitor_gain) * 0.005;
                self.send_gain += (send - self.send_gain) * 0.005;
                let audio = std::array::from_fn(|ch| {
                    let x = block[ch][i];
                    if x.is_finite() { x } else { 0. }
                });
                let signals = [
                    audio[0] * self.monitor_gain,
                    audio[1] * self.monitor_gain,
                    d * self.send_gain,
                ];
                for (out, v) in outputs.iter_mut().zip(signals) {
                    if let Some(slot) = out.get_mut(offset + i) {
                        *slot = v.clamp(-1., 1.);
                    }
                }
                if self
                    .queue
                    .push(Frame {
                        audio,
                        dry: d,
                        trim: self.matcher.trim,
                    })
                    .is_err()
                {
                    c.dropped.fetch_add(1, Relaxed);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn match_reduces_only_hotter_mic_and_gates_silence() {
        let mut m = Match::new(48000);
        for _ in 0..240000 {
            m.apply(&mut [0.8, 0.2], true);
        }
        assert!((m.trim[0] - 0.25).abs() < 0.005);
        assert_eq!(m.trim[1], 1.);
        let mut m = Match::new(48000);
        for _ in 0..96000 {
            m.apply(&mut [0., 0.8], true);
        }
        assert_eq!(m.trim, [1.; 2]);
    }
    #[test]
    fn pedal_send_uses_dry_while_recording_uses_returns_and_monitor_is_muted() {
        let controls = Arc::new(Controls::default());
        controls.send.store(0.5_f32.to_bits(), Relaxed);
        let (tx, mut rx) = rtrb::RingBuffer::new(2048);
        let mut e = Engine::new(Route::Pedals, 48000, Chain::default(), controls, tx);
        let mut send = [0.; 2048];
        let mut left = [1.; 2048];
        e.process(
            [&[0.1; 2048], &[0.7; 2048], &[0.8; 2048]],
            [&mut left, &mut [], &mut send],
            2048,
        );
        assert!((send[2047] - 0.4).abs() < 0.001);
        assert_eq!(left, [0.; 2048]);
        let f = rx.pop().unwrap();
        assert_eq!(f.audio, [0.1, 0.7]);
        assert_eq!(f.dry, 0.8);
    }
}
