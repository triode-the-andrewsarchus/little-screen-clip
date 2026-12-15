//! No file I/O, locks or heap allocation on the PipeWire data thread.
mod feedback;
pub(super) mod mix;
pub(super) mod noise;
use super::{Route, Signal, effects::Chain};
use mix::{Fader::*, Mix, Parameters, Ramp};
use std::{
    f32::consts::TAU,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
};

pub const WAVES: &[&str] = &["Sine", "Triangle", "Square", "Log sweep", "Noise"];
pub const NOISE: usize = 4;
#[derive(Default)]
pub struct Controls {
    pub stop: AtomicBool,
    mix: Parameters,
    pub matching: AtomicBool,
    /// Nonzero until the user acknowledges a suspected feedback event.
    pub feedback_hz: AtomicU32,
    pub frequency: AtomicU32,
    pub end: AtomicU32,
    pub seconds: AtomicU32,
    pub wave: AtomicU32,
    pub(super) noise: noise::Parameters,
    pub restart: AtomicBool,
    pub dropped: AtomicU32,
    pub actual_rate: AtomicU32,
    pub failed: AtomicBool,
}
impl Controls {
    pub(super) fn publish_mix(&self, s: &Signal) {
        self.mix.publish(s);
    }
    pub(super) fn fx_bypass(&self) -> bool {
        self.mix.bypass()
    }
}
fn value(a: &AtomicU32) -> f32 {
    f32::from_bits(a.load(Relaxed))
}
#[derive(Clone, Copy, Default)]
pub struct Stages {
    pub mic: [f32; 2],
    pub instrument: f32,
    pub send: f32,
    pub returns: [f32; 2],
    pub amp_in: [f32; 2],
    pub amp_out: [f32; 2],
    pub cab: [f32; 2],
    pub monitor: [f32; 2],
}
impl Stages {
    pub(super) fn peaks(&mut self, x: Self) {
        self.instrument = self.instrument.max(x.instrument.abs());
        self.send = self.send.max(x.send.abs());
        for (dst, values) in [
            (&mut self.mic, x.mic),
            (&mut self.returns, x.returns),
            (&mut self.amp_in, x.amp_in),
            (&mut self.amp_out, x.amp_out),
            (&mut self.cab, x.cab),
            (&mut self.monitor, x.monitor),
        ] {
            for i in 0..2 {
                dst[i] = dst[i].max(values[i].abs());
            }
        }
    }
}
#[derive(Clone, Copy, Default)]
pub struct Frame {
    pub stages: Stages,
    pub audio: [f32; 2],
    pub dry: f32,
    pub trim: [f32; 2],
}
#[derive(Clone, Copy, Default)]
pub(super) struct Sample {
    pub frame: Frame,
    pub mix: Mix,
}
#[derive(Default)]
pub struct Tone {
    phase: f32,
    elapsed: u32,
    seed: u32,
    brown: f32,
    pink: [f32; 3],
    pub(super) filter: noise::LiveFilter,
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
            4 => self.filter.process(white),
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
                self.filter.process(sum.clamp(-1., 1.))
            }
            6 => {
                self.brown = (0.997 * self.brown + 0.04 * white).clamp(-1., 1.);
                self.filter.process(self.brown)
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

// These choices are immutable for the lifetime of one PipeWire graph.
// A temporarily empty buffer is silence, not a change to mono routing.
#[derive(Clone, Copy)]
struct Wiring {
    route: Route,
    linked: [bool; 2],
    hardware: bool,
    monitors: bool,
}
impl Wiring {
    fn pair(self, input: [f32; 2]) -> [f32; 2] {
        match self.linked {
            [true, false] => [input[0]; 2],
            [false, true] => [input[1]; 2],
            _ => input,
        }
    }
    fn frame(self, [l, r, di]: [f32; 3], mix: Mix, matcher: &mut Match, matched: bool) -> Frame {
        let mut f = Frame {
            trim: [1.; 2],
            ..Default::default()
        };
        let left = if self.linked[0] { l } else { 0. };
        let right = if self.linked[1] { r } else { 0. };
        match self.route {
            Route::Mic => {
                f.stages.mic = [left * mix[Mic1], right * mix[Mic2]];
                f.audio = self.pair(f.stages.mic);
                f.dry = f.audio[0];
                if self.linked == [true, true] {
                    matcher.apply(&mut f.audio, matched);
                    f.trim = matcher.trim;
                }
            }
            Route::Instrument => {
                f.dry = di * mix[Instrument];
                f.stages.instrument = f.dry;
                f.stages.send = f.dry * mix[Send];
                f.stages.returns = [left * mix[ReturnL], right * mix[ReturnR]];
                f.audio = self
                    .pair(f.stages.returns)
                    .map(|x| blend(f.dry, x, mix[Hardware]));
            }
            Route::Tone => {
                f.audio = [di; 2];
                f.dry = di;
            }
        }
        f
    }
}
pub(super) fn blend(dry: f32, wet: f32, mix: f32) -> f32 {
    (1. - mix) * dry + mix * wet
}
pub(super) fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0. }
}
pub(super) const BLOCK: usize = 256;
pub struct Engine {
    pub controls: Arc<Controls>,
    pub rate: u32,
    wiring: Wiring,
    tone: Tone,
    matcher: Match,
    guard: Option<feedback::Guard>,
    effects: Chain,
    queue: rtrb::Producer<Frame>,
    gains: Ramp,
    block: Box<[Sample; BLOCK]>,
}
impl Engine {
    pub fn new(
        route: Route,
        targets: &[String; 6],
        rate: u32,
        effects: Chain,
        controls: Arc<Controls>,
        queue: rtrb::Producer<Frame>,
    ) -> Self {
        let linked = [!targets[0].is_empty(), !targets[1].is_empty()];
        let hardware = route.instrument() && !targets[5].is_empty() && linked.contains(&true);
        let wiring = Wiring {
            route,
            linked,
            hardware,
            monitors: !targets[3].is_empty() && !targets[4].is_empty(),
        };
        Self {
            wiring,
            rate,
            effects,
            gains: Ramp::new(rate, controls.mix.read(wiring)),
            controls,
            queue,
            matcher: Match::new(rate),
            guard: (route == Route::Mic && wiring.monitors).then(|| feedback::Guard::new(rate)),
            tone: Tone::default(),
            block: Box::new([Sample::default(); BLOCK]),
        }
    }
    pub fn process(&mut self, inputs: [&[f32]; 3], mut outputs: [&mut [f32]; 3], count: usize) {
        let c = &*self.controls;
        let mut monitor =
            feedback::Monitor::prepare(c, self.wiring, &mut self.guard, &mut self.gains);
        let matched = c.matching.load(Relaxed);
        let wave = c.wave.load(Relaxed);
        let (start, end, seconds) = (value(&c.frequency), value(&c.end), value(&c.seconds));
        if c.restart.swap(false, Relaxed) {
            self.tone = Tone::default();
        }
        if self.wiring.route == Route::Tone && wave >= NOISE as u32 {
            self.tone.filter.set(c.noise.stage(), self.rate);
        }
        for offset in (0..count).step_by(BLOCK) {
            let n = BLOCK.min(count - offset);
            let block = &mut self.block[..n];
            for (i, s) in block.iter_mut().enumerate() {
                let mut input =
                    inputs.map(|a| finite(a.get(offset + i).copied().unwrap_or_default()));
                if self.wiring.route == Route::Tone {
                    input[2] = self.tone.next(wave, start, end, seconds, self.rate as f32);
                }
                s.mix = self.gains.next();
                s.frame = self.wiring.frame(input, s.mix, &mut self.matcher, matched);
            }
            self.effects.process(block);
            for (i, s) in block.iter_mut().enumerate() {
                let f = &mut s.frame;
                f.audio = f.audio.map(|x| finite(x * s.mix[Master]));
                f.stages.monitor = monitor.output(f, s.mix[Monitor]);
                let [l, r] = f.stages.monitor;
                for (out, v) in outputs.iter_mut().zip([l, r, f.stages.send]) {
                    if let Some(slot) = out.get_mut(offset + i) {
                        *slot = finite(v).clamp(-1., 1.);
                    }
                }
                if self.queue.push(*f).is_err() {
                    c.dropped.fetch_add(1, Relaxed);
                }
            }
        }
        if monitor.muted {
            self.gains.mute_monitor();
        }
    }
}

#[cfg(test)]
mod tests;
