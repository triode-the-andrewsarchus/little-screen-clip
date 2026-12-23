//! Signal path after acoustic propagation. No control in here changes the
//! mechanical state. Spill travels from a source into another close mic,
//! before the receiving strip's pan, filters, mute and fader.
use super::*;
use crate::tools::live_audio::{compressor::Compressor, engine::mix::Mix};
use wide::f32x4;

pub(super) const SOURCE_GAIN: f32 = 0.09;
pub(super) const INPUT_GAIN: f32 = 0.28;
pub type Levels = [[f32; 2]; CHANNELS];
#[derive(Clone, Copy, Default)]
struct Filter {
    dc: f32,
    bottom: f32,
    top: f32,
}
#[derive(Default)]
struct Strip {
    rack: super::super::fx::Rack,
    compressor: Option<Compressor>,
    params: Mix,
    reduction: f32,
    gain: f32,
    target: f32,
    cutoff: f32,
    low: f32,
    high: f32,
    filter: [Filter; 2],
    balance: [f32; 2],
}
impl Strip {
    fn set(&mut self, c: &Channel, audible: bool, stereo: bool) {
        self.rack.set(&c.inserts);
        self.params.set_compressor(&c.dynamics);
        if c.dynamics.enabled {
            self.compressor
                .get_or_insert_with(|| Compressor::new(RATE as u32));
        } else {
            self.compressor = None;
            self.reduction = 0.;
        }
        let amplitude = |db: f32| 10f32.powf(db * 0.05);
        self.target = if !audible || c.mute || c.trim <= -60. {
            0.
        } else {
            amplitude(c.trim) * if c.invert { -1. } else { 1. }
        };
        self.cutoff = 1. - (-std::f32::consts::TAU * c.low_cut / RATE).exp();
        self.low = amplitude(c.bass) - 1.;
        self.high = amplitude(c.air) - 1.;
        self.balance = if stereo {
            [(1. - c.pan).min(1.), (1. + c.pan).min(1.)]
        } else {
            [((1. - c.pan) * 0.5).sqrt(), ((1. + c.pan) * 0.5).sqrt()]
        };
    }
    fn sample(&mut self, mut input: [f32; 2], peaks: &mut [f32; 2]) -> [f32; 2] {
        self.gain += (self.target - self.gain) * 0.012;
        for ((sample, f), gain) in input.iter_mut().zip(&mut self.filter).zip(self.balance) {
            let mut v = *sample * gain;
            if self.cutoff > 0. {
                f.dc += (v - f.dc) * self.cutoff;
                v -= f.dc;
            } else {
                f.dc = 0.;
            }
            // One-pole crossover branches at 150 Hz and 6 kHz, 48 kHz clock.
            f.bottom += (v - f.bottom) * 0.01944;
            f.top += (v - f.top) * 0.54406;
            *sample = v + f.bottom * self.low + (v - f.top) * self.high;
        }
        if let Some(comp) = &mut self.compressor {
            self.reduction = comp.frame(&mut input, &self.params);
        }
        input = self.rack.run(input);
        for (v, peak) in input.iter_mut().zip(peaks) {
            *v *= self.gain;
            *peak = peak.max(v.abs());
        }
        input
    }
}

#[derive(Default)]
pub(super) struct Console {
    strips: [Strip; CHANNELS],
    source_mix: f32,
    protection: f32,
    pub pre_peak: f32,
    pub transport_gain: f32,
    width: f32,
    width_goal: f32,
    stereo_input: [f32; 2],
    pub peaks: Levels,
}
impl Console {
    pub fn update(&mut self, previous: &Setup, next: &Setup) {
        let (a, b) = (&previous.kit, &next.kit);
        let mask = |s: &Setup| (s.kit.present, s.play.solos);
        if mask(previous) != mask(next)
            || a.channels != b.channels
            || (a.mono, a.stereo_width) != (b.mono, b.stereo_width)
        {
            self.set(b, next.play.solos);
        }
    }
    pub fn set(&mut self, k: &Kit, solos: u32) {
        self.width_goal = if k.mono {
            0.
        } else {
            k.stereo_width / Kit::full_width()
        };
        for (i, (strip, c)) in self.strips.iter_mut().zip(&k.channels).enumerate() {
            strip.set(
                c,
                (i >= N || k.has(i)) && (i == MASTER || solos == 0 || solos & (1 << i) != 0),
                i >= OVERHEAD,
            );
        }
    }
    pub fn reductions(&self) -> [f32; CHANNELS] {
        self.strips.each_ref().map(|s| s.reduction)
    }
    pub fn settle(&mut self, play: &Play) {
        self.source_mix = f32::from(play.bypass_mics);
        self.protection = f32::from(play.protect_output);
        self.transport_gain = 1.;
        self.width = self.width_goal;
        self.stereo_input = [0, 1].map(|side| f32::from(play.solo_side.is_none_or(|s| s == side)));
        for s in &mut self.strips {
            s.gain = s.target;
        }
    }
    pub fn mix(&mut self, mut buses: Levels, source: f32, play: &Play) -> [f32; 2] {
        let mut sum = [0.; 2];
        // Isolate a single room/overhead capsule before linked dynamics
        // and inserts. Leave the acoustic engine and its history running.
        for (side, gain) in self.stereo_input.iter_mut().enumerate() {
            let target = f32::from(play.solo_side.is_none_or(|s| s == side));
            *gain += (target - *gain).clamp(-STEP, STEP);
            buses[OVERHEAD][side] *= *gain;
            buses[ROOM][side] *= *gain;
        }
        for (i, signal) in buses.into_iter().take(MASTER).enumerate() {
            let pair = self.strips[i].sample(signal.map(|v| v * INPUT_GAIN), &mut self.peaks[i]);
            sum[0] += pair[0];
            sum[1] += pair[1];
        }
        // Keep the entire wet path running so a mid-hit switch restores
        // the actual room tail, filter state and compressor envelopes.
        let master = &mut self.strips[MASTER];
        let mut pair = master.sample(sum, &mut [0.; 2]);
        // Narrow after master balance and linked dynamics. Folding the
        // bus here leaves the detector and all microphone paths intact.
        const STEP: f32 = 1. / 256.;
        self.width += (self.width_goal - self.width).clamp(-STEP, STEP);
        if self.width < 1. {
            let mid = (pair[0] + pair[1]) * 0.5;
            pair = pair.map(|v| mid + self.width * (v - mid));
        }
        // The raw monitor bypasses bus processing and pan, but follows
        // master mute and level. Crossfade both paths in the linear domain.
        self.source_mix += (f32::from(play.bypass_mics) - self.source_mix).clamp(-STEP, STEP);
        let raw = source * SOURCE_GAIN * master.gain.abs();
        self.protection += (f32::from(play.protect_output) - self.protection).clamp(-STEP, STEP);
        for (peak, v) in self.peaks[MASTER].iter_mut().zip(&mut pair) {
            *v = *v * (1. - self.source_mix) + raw * self.source_mix;
            self.pre_peak = self.pre_peak.max(v.abs());
            *v = protect(*v, self.protection) * self.transport_gain;
            *peak = peak.max(v.abs());
        }
        pair
    }
}

// Unity gain and slope up to the knee, then approach full scale smoothly.
// Avoid interpolating at the endpoints. In particular, linear rendering
// must retain all available floating-point headroom and precision.
fn protect(sample: f32, amount: f32) -> f32 {
    const KNEE: f32 = 0.85;
    if sample.abs() <= KNEE || amount == 0. {
        return sample;
    }
    let span = 1. - KNEE;
    let soft = sample.signum() * (1. - span / (1. + (sample.abs() - KNEE) / span));
    if amount == 1. {
        soft
    } else {
        sample * (1. - amount) + soft * amount
    }
}

#[derive(Clone, Copy)]
pub(super) struct Spill {
    direct: Response,
    plate: Option<paths::Tap>,
    floor: paths::Tap,
    bright: f32,
    frames: [f32; 4],
    index: usize,
}
#[derive(Clone, Copy, PartialEq)]
struct Response {
    delay: usize,
    fraction: f32,
    level: f32,
    cancellation: f32,
}
impl Response {
    fn preview(&self, source: &History, bright: f32) -> f32x4 {
        let start = source.pos.wrapping_sub(self.delay + 1);
        let samples: [_; 5] =
            std::array::from_fn(|n| source.line[start.wrapping_add(n) & (HISTORY - 1)]);
        let band = |i| {
            let a = f32x4::new(std::array::from_fn(|j| samples[j + 1][i]));
            let b = f32x4::new(std::array::from_fn(|j| samples[j][i]));
            a + (b - a) * self.fraction
        };
        (band(0) - band(5) * self.cancellation + band(1) * bright) * self.level
    }
}

impl Spill {
    pub fn between(
        source: usize,
        dest: usize,
        k: &Kit,
        bottom: bool,
        geometry: &Geometry,
    ) -> Option<Self> {
        if source == dest
            || percussion(source) != percussion(dest)
            || !k.has(source)
            || !k.has(dest)
        {
            return None;
        }
        let projector = paths::Projector {
            id: source,
            target: paths::Destination::Close(dest, bottom),
            geometry,
            kit: k,
        };
        let path = projector.spill_direct();
        let samples = travel(path.ray.distance);
        let floor = projector
            .spill_floor()
            .map(|p| p.tap(0.))
            .unwrap_or_default();
        let plate = metal(k.role(source)).then(|| path.tap(0.));
        let bright = match k.role(source) {
            KICK => DISTANT_IMPACT,
            SNARE..HAT => 1.86,
            _ => 1.05,
        };
        Some(Self {
            direct: Response {
                delay: samples as usize,
                fraction: samples.fract(),
                cancellation: path.cancellation,
                level: path.gain[0],
            },
            plate,
            floor,
            bright,
            frames: [0.; 4],
            index: 4,
        })
    }
    pub fn same_path(&self, old: &Self) -> bool {
        self.plate == old.plate
            && self.direct == old.direct
            && self.floor == old.floor
            && self.bright == old.bright
    }
    pub fn scaled(mut self, gain: f32) -> Self {
        self.direct.level *= gain;
        if let Some(p) = &mut self.plate {
            p.weight *= gain;
        }
        self.floor.weight *= gain;
        self
    }
    pub fn reset(&mut self) {
        self.index = 4;
    }
    pub fn feed(&mut self, mic: &History, bus: &mut [f32; 2]) {
        if self.index >= 4 || self.index > self.direct.delay {
            let front = if let Some(tap) = self.plate {
                tap.spill(&mic.air, mic.pos)
            } else {
                self.direct.preview(mic, self.bright)
            };
            self.frames = (front + self.floor.spill(&mic.air, mic.pos)).to_array();
            self.index = 0;
        }
        let v = self.frames[self.index];
        self.index += 1;
        bus[0] += v;
        bus[1] += v;
    }
}

#[cfg(test)]
#[test]
fn spill_bursts_match_individual_reads_at_every_short_distance() {
    let mut m = Mics::new();
    let h = &mut m.history;
    for delay in [0, 1, 2, 3, 77, 170] {
        let mut path = Spill {
            plate: None,
            direct: Response {
                delay,
                fraction: 0.32,
                level: 0.096,
                cancellation: 0.6,
            },
            floor: Default::default(),
            bright: 1.12,
            frames: [0.; 4],
            index: 4,
        };
        h.line.fill([0.; 6]);
        for n in 0..500 {
            h.pos = (HISTORY - 15 + n) & (HISTORY - 1);
            h.line[h.pos] = std::array::from_fn(|i| ((n * 6 + i) as f32 * 0.71).cos());
            let [body, detail, _, _, _, low] = h.arrival(delay, path.direct.fraction);
            let expected =
                path.direct.level * (body - path.direct.cancellation * low + detail * path.bright);
            let mut out = [0.; 2];
            path.feed(h, &mut out);
            assert_eq!(out, [expected; 2]);
        }
    }
}

#[test]
fn stereo_solo_rejects_the_opposite_capsule_and_releases_smoothly() {
    for bus in [OVERHEAD, ROOM] {
        let mut console = Console::default();
        let mut kit = Kit::default();
        kit.channels.fill(Channel::default());
        let mut play = Play {
            solos: 1 << bus,
            solo_side: Some(1),
            ..Play::default()
        };
        console.set(&kit, play.solos);
        console.settle(&play);
        let mut buses = [[0.; 2]; CHANNELS];
        buses[bus] = [0.1; 2];
        console.mix(buses, 0., &play);
        assert_eq!(console.peaks[bus][0], 0.);
        assert!(console.peaks[bus][1] > 0.);
        play.solo_side = None;
        console.mix(buses, 0., &play);
        assert!(console.stereo_input[0] > 0. && console.stereo_input[0] < 1.);
        for _ in 1..256 {
            console.mix(buses, 0., &play);
        }
        assert_eq!(console.stereo_input, [1.; 2]);
    }
}
