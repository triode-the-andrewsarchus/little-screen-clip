//! One atomic load per parameter and audio callback. Each changed gain ramps
//! from its *current* value over 6 ms, including interruptions mid-ramp.
use super::{AtomicU32, Relaxed, Signal, Wiring};
use std::ops::{Index, IndexMut};

#[repr(usize)]
#[derive(Clone, Copy)]
pub(crate) enum Fader {
    Mic1,
    Mic2,
    Instrument,
    ReturnL,
    ReturnR,
    Send,
    Hardware,
    Threshold,
    Slope,
    Attack,
    Release,
    Makeup,
    CompBlend,
    CompLevel,
    HighPass,
    AmpInput,
    AmpOutput,
    Bass,
    Mid,
    Treble,
    AmpWet,
    CabOutput,
    CabWet,
    Master,
    Monitor,
}
use Fader::*;
const COUNT: usize = Monitor as usize + 1;

#[derive(Clone, Copy, Default)]
pub(crate) struct Mix([f32; COUNT]);
impl Index<Fader> for Mix {
    type Output = f32;
    fn index(&self, k: Fader) -> &f32 {
        &self.0[k as usize]
    }
}
impl IndexMut<Fader> for Mix {
    fn index_mut(&mut self, k: Fader) -> &mut f32 {
        &mut self.0[k as usize]
    }
}
fn gain(db: f32) -> f32 {
    if db.is_finite() {
        10f32.powf(db.clamp(-60., 24.) / 20.)
    } else {
        0.
    }
}
impl Mix {
    pub fn set_compressor(&mut self, c: &super::super::compressor::Settings) {
        let curve = c.curve();
        self[Threshold] = curve.threshold;
        self[Slope] = 1. - curve.ratio.recip();
        self[Attack] = curve.attack;
        self[Release] = curve.release;
        self[Makeup] = gain(c.makeup_gain(curve));
        // Ease the wet path (including saturation) out near unity ratio.
        self[CompBlend] = if c.enabled {
            c.blend / 100. * ((curve.ratio - 1.) * 2.).min(1.)
        } else {
            0.
        };
        self[CompLevel] = if c.enabled { gain(c.level) } else { 1. };
        self[HighPass] = f32::from(c.high_pass);
    }
}
impl From<&Signal> for Mix {
    fn from(s: &Signal) -> Self {
        let mut m = Self::default();
        m[Mic1] = gain(s.mic[0]);
        m[Mic2] = gain(s.mic[1]);
        m[Instrument] = gain(s.instrument);
        m[ReturnL] = gain(s.returns[0]);
        m[ReturnR] = gain(s.returns[1]);
        m[Send] = gain(s.send).min(1.);
        m[Hardware] = f32::from(!s.fx_bypass);
        m.set_compressor(&s.comp);
        m[AmpInput] = gain(s.amp_in);
        m[AmpOutput] = gain(s.amp_out);
        for (band, db) in [Bass, Mid, Treble].into_iter().zip(s.eq) {
            m[band] = gain(db.clamp(-12., 12.));
        }
        m[AmpWet] = f32::from(!s.amp_bypass);
        m[CabOutput] = gain(s.cab_out);
        m[CabWet] = if s.cab_bypass || !s.cab_mix.is_finite() {
            0.
        } else {
            s.cab_mix.clamp(0., 1.)
        };
        m[Master] = gain(s.master);
        m[Monitor] = if s.monitor { gain(s.level).min(1.) } else { 0. };
        m
    }
}

pub(in crate::tools::live_audio) struct Parameters([AtomicU32; COUNT]);
impl Default for Parameters {
    fn default() -> Self {
        Self(
            Mix::from(&Signal::default())
                .0
                .map(|v| AtomicU32::new(v.to_bits())),
        )
    }
}
impl Parameters {
    pub fn publish(&self, s: &Signal) {
        for (slot, value) in self.0.iter().zip(Mix::from(s).0) {
            slot.store(value.to_bits(), Relaxed);
        }
    }
    pub fn bypass(&self) -> bool {
        self.0[Hardware as usize].load(Relaxed) == 0
    }
    pub fn snapshot(&self) -> Mix {
        Mix(std::array::from_fn(|i| {
            f32::from_bits(self.0[i].load(Relaxed))
        }))
    }
    pub(super) fn read(&self, wiring: Wiring) -> Mix {
        let mut mix = self.snapshot();
        if !wiring.monitors {
            mix[Monitor] = 0.;
        }
        if !wiring.hardware {
            mix[Hardware] = 0.;
        }
        if mix[Hardware] == 0. {
            mix[Send] = 0.;
        }
        mix
    }
}

pub(in crate::tools::live_audio) struct Ramp {
    frames: u32,
    remaining: [u32; COUNT],
    current: Mix,
    step: Mix,
    target: Mix,
}
impl Ramp {
    pub fn new(rate: u32, target: Mix) -> Self {
        // Enter the graph silently on all physical outputs. Analysis and
        // recording get the full input from sample zero.
        let mut current = target;
        current[Send] = 0.;
        current[Monitor] = 0.;
        Self {
            frames: (rate * 6 / 1000).max(1),
            remaining: [0; COUNT],
            current,
            step: Mix::default(),
            target: current,
        }
    }
    // A feedback trip must not resume a partly completed fade on reset.
    pub fn mute_monitor(&mut self) {
        self.current[Monitor] = 0.;
        self.target[Monitor] = 0.;
        self.remaining[Monitor as usize] = 0;
    }
    pub fn set(&mut self, target: Mix) {
        for i in 0..COUNT {
            if target.0[i] != self.target.0[i] {
                self.step.0[i] = (target.0[i] - self.current.0[i]) / self.frames as f32;
                self.remaining[i] = self.frames;
            }
        }
        self.target = target;
    }
    pub fn next(&mut self) -> Mix {
        for i in 0..COUNT {
            if self.remaining[i] != 0 {
                self.remaining[i] -= 1;
                self.current.0[i] = if self.remaining[i] == 0 {
                    self.target.0[i]
                } else {
                    self.current.0[i] + self.step.0[i]
                };
            }
        }
        self.current
    }
}
