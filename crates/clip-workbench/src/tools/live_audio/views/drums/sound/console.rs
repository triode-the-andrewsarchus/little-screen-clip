//! Signal path after acoustic propagation. No control in here changes the
//! mechanical state. Spill travels from a source into another close mic,
//! before the receiving strip's pan, filters, mute and fader.
use super::*;
use crate::tools::live_audio::{compressor::Compressor, engine::mix::Mix};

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
    source_mix: f32,
    protection: f32,
    pub pre_peak: f32,
    pub transport_gain: f32,
    width: f32,
    width_goal: f32,
    pub peaks: Levels,
}
impl Console {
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
        for s in &mut self.strips {
            s.gain = s.target;
        }
    }
    pub fn mix(&mut self, buses: Levels, source: f32, play: &Play) -> [f32; 2] {
        let mut sum = [0.; 2];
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

pub(super) struct Spill {
    floor_level: f32,
    floor_delay: usize,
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
    pub fn between(
        source: usize,
        dest: usize,
        k: &Kit,
        listen: usize,
        bottom: bool,
    ) -> Option<Self> {
        if source == dest
            || percussion(source) != percussion(dest)
            || !k.has(source)
            || !k.has(dest)
            || (listen != 0 && listen != 1 + usize::from(bottom))
        {
            return None;
        }
        let p = k.pieces[dest];
        let mic = p.mic(bottom);
        let mut offset = k.positions.relative_cm(source, dest);
        let path = Incidence::at(offset, mic, bottom);
        let polarity = if bottom && p.invert { -1. } else { 1. };
        let gain = k.channels[dest].spill[source] * k.bleed * mic.level * polarity;
        if gain == 0. {
            return None;
        }
        // A close mic hears the floor even with the room pair muted. Mirror
        // the source in the stage floor and evaluate the capsule again.
        let height = |id| k.space.source(id, &k.positions)[2] * 100.;
        offset[2] = -height(source) - height(dest);
        let floor = Incidence::at(offset, mic, bottom);
        // Extreme under-mic offsets can put the capsule below the modelled
        // floor. Never let the image arrive before the direct wave.
        let reflected = floor.distance.max(path.distance);
        let reflection = 1. - 0.45 * k.space.damping;
        // Effective source radii and off-axis losses from reciprocal
        // close-mic comparisons. See drum-calibration.md. Only the heads
        // store a low-band history. The ride uses that slot for its ping.
        let (radius, cancellation, bright) = match kind(source) {
            KICK => (18., 1. - path.axial, DISTANT_IMPACT),
            SNARE..HAT => (18., 0.66, 1.86),
            _ => (16., 0., 1.05),
        };
        let level = gain * radius;
        let delay = |cm: f32| (cm * RATE / 34300.).round() as usize;
        let path = Self {
            floor_level: level * mic.polar.response(floor.cosine) * reflection / reflected.max(40.),
            floor_delay: delay(reflected),
            cancellation,
            bright,
            delay: delay(path.distance),
            level: level * mic.polar.response(path.cosine) / path.distance.hypot(2. * radius),
        };
        (path.level != 0. || path.floor_level != 0.).then_some(path)
    }
    pub fn feed(&self, mic: &Mics, bus: &mut [f32; 2]) {
        let sample = |delay, cancellation| {
            let [body, detail, _, _, _, low] = mic.line[mic.pos.wrapping_sub(delay) & 4095];
            body - cancellation * low + self.bright * detail
        };
        // The reflection is less grazing, retaining more low head motion.
        let v = sample(self.delay, self.cancellation) * self.level
            + sample(self.floor_delay, 0.70 * self.cancellation) * self.floor_level;
        bus[0] += v;
        bus[1] += v;
    }
}
