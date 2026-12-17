//! Signal path after acoustic propagation. No control in here changes the
//! mechanical state. Spill travels from a source into another close mic,
//! before the receiving strip's pan, filters, mute and fader.
use super::*;
use crate::tools::live_audio::{compressor::Compressor, engine::mix::Mix};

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
    pub peaks: Levels,
}
impl Console {
    pub fn set(&mut self, k: &Kit, solos: u32) {
        for (i, (strip, c)) in self.strips.iter_mut().zip(&k.channels).enumerate() {
            strip.set(
                c,
                i == MASTER || solos == 0 || solos & (1 << i) != 0,
                i >= OVERHEAD,
            );
        }
    }
    pub fn reductions(&self) -> [f32; CHANNELS] {
        self.strips.each_ref().map(|s| s.reduction)
    }
    pub fn settle(&mut self) {
        for s in &mut self.strips {
            s.gain = s.target;
        }
    }
    pub fn mix(&mut self, buses: Levels, mono: bool) -> [f32; 2] {
        let mut sum = [0.; 2];
        for (i, signal) in buses.into_iter().take(MASTER).enumerate() {
            let pair = self.strips[i].sample(signal.map(|v| v * INPUT_GAIN), &mut self.peaks[i]);
            sum[0] += pair[0];
            sum[1] += pair[1];
        }
        if mono {
            sum = [(sum[0] + sum[1]) * 0.5; 2];
        }
        let pair = self.strips[MASTER].sample(sum, &mut self.peaks[MASTER]);
        pair.map(|v| v / (1. + v.abs()))
    }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Spill {
    cancellation: f32,
    bright: f32,
    delay: usize,
    level: f32,
}
pub struct Incidence {
    pub distance: f32,
    pub cosine: f32,
    axial: f32,
}
impl Incidence {
    pub fn at([x, y, z]: [f32; 3], mic: Piece, bottom: bool) -> Self {
        let phi = mic.azimuth.to_radians();
        let offset = mic.size * 1.27 * mic.radial;
        let dx = x - offset * phi.cos();
        let dy = y - offset * phi.sin();
        let height = -z;
        let dz = if bottom {
            mic.close + mic.shell_cm() - height
        } else if mic.inside.is_some() {
            mic.close - height
        } else {
            mic.close + height
        };
        let distance = (dx * dx + dy * dy + dz * dz).sqrt().max(1.);
        let (sin, cos) = mic.angle.to_radians().sin_cos();
        let cosine =
            ((dz * cos - (dx * phi.cos() + dy * phi.sin()) * sin) / distance).clamp(-1., 1.);
        Self {
            distance,
            cosine,
            axial: dy.abs() / distance,
        }
    }
}

impl Spill {
    pub fn between(source: usize, dest: usize, k: &Kit, listen: usize, bottom: bool) -> Self {
        if source == dest
            || (source < TIMP) != (dest < TIMP)
            || (listen != 0 && listen != 1 + usize::from(bottom))
        {
            return Self::default();
        }
        let p = k.pieces[dest];
        let mic = p.mic(bottom);
        let path = Incidence::at(k.positions.relative_cm(source, dest), mic, bottom);
        let polarity = if bottom && p.invert { -1. } else { 1. };
        let gain = k.channels[dest].spill[source] * k.bleed * mic.level * polarity;
        Self {
            cancellation: if source == KICK { 1. - path.axial } else { 0. },
            bright: if source == KICK { DISTANT_IMPACT } else { 0.58 },
            delay: (path.distance * RATE / 34300.).round() as usize,
            level: gain * mic.polar.response(path.cosine) * 16. / path.distance.max(16.),
        }
    }
    pub fn feed(&self, mic: &Mics, bus: &mut [f32; 2]) {
        if self.level == 0. {
            return;
        }
        let [body, detail, _, _, _, directional] =
            mic.line[mic.pos.wrapping_sub(self.delay) & 4095];
        let v = (body - self.cancellation * directional + self.bright * detail) * self.level;
        bus[0] += v;
        bus[1] += v;
    }
}
