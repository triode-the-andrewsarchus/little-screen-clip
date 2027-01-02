//! Linked detection for stereo bands. Each detector hears the input to the
//! equalizer, not the result of a preceding boost in the same instance.
use super::{Ramp, signals::Values};
use crate::{
    effects::modulation::Target::*,
    equalizer::{
        Band, Channel, Design, Dynamics, Equalizer, Shape, filter::Filter, linear::Linear,
        selective::Selective,
    },
    mix::Frame,
};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) struct Bank {
    rate: u32,
    voices: Vec<Voice>,
    linear: Option<Linear>,
    selective: Selective,
    trim: Ramp<1>,
}

struct Voice {
    index: usize,
    current: Band,
    filter: [Filter; 2],
    detector: Option<Box<Detector>>,
}

struct Detector {
    filter: [Filter; 2],
    attack: f32,
    release: f32,
    average: f32,
    power: f32,
    baseline: f32,
    change: f32,
    db: f32,
}

fn stereo(design: &Design) -> [Filter; 2] {
    std::array::from_fn(|_| Filter::new(design))
}

fn key_design(band: &Band, rate: u32) -> Design {
    let shape = match band.shape {
        Shape::LowShelf => Shape::HighCut,
        Shape::HighShelf => Shape::LowCut,
        _ => Shape::BandPass,
    };
    Design::new(
        shape,
        band.hz.into(),
        0.,
        f64::from(band.q.clamp(0.2, 40.)),
        12.,
        rate.into(),
    )
}

impl Detector {
    fn new(band: &Band, rate: u32) -> Self {
        let d = band.dynamics;
        let coeff = |ms: f32| -(-1000. / (rate as f32 * ms)).exp_m1();
        Self {
            filter: stereo(&key_design(band, rate)),
            attack: coeff(d.attack_ms),
            release: coeff(d.release_ms),
            average: coeff(1200.),
            power: 0.,
            baseline: 1e-7,
            change: coeff(4.),
            db: 0.,
        }
    }

    fn sample(&mut self, frame: Frame, band: &Band) {
        let [a, b] = components(frame, band.channel);
        let left = self.filter[0].sample(a) as f32;
        let right = if band.channel == Channel::Stereo {
            self.filter[1].sample(b) as f32
        } else {
            0.
        };
        let energy = left.mul_add(left, right * right).min(1e12);
        self.power += self.change * (energy - self.power);
        self.baseline += self.average * (energy - self.baseline);
        let d = band.dynamics;
        let threshold = if d.auto {
            (self.baseline * 1.5).max(1e-7)
        } else {
            10_f32.powf(d.threshold_db / 10.)
        };
        let over = 10. * (self.power.max(1e-14) / threshold).log10();
        let target = range(d, over);
        let speed = if target.abs() > self.db.abs() {
            self.attack
        } else {
            self.release
        };
        self.db += speed * (target - self.db);
    }
}

fn range(d: Dynamics, over: f32) -> f32 {
    let knee = d.knee_db;
    let excess = if knee > 0. && over.abs() < knee * 0.5 {
        (over + knee * 0.5).powi(2) / (2. * knee)
    } else {
        over.max(0.)
    };
    d.range_db * (excess / 12.).min(1.)
}

fn components([a, b]: Frame, channel: Channel) -> [f64; 2] {
    let (a, b) = (f64::from(a), f64::from(b));
    match channel {
        Channel::Stereo | Channel::Left => [a, b],
        Channel::Right => [b, a],
        Channel::Mid => [(a + b) * 0.5, (a - b) * 0.5],
        Channel::Side => [(a - b) * 0.5, (a + b) * 0.5],
    }
}

impl Voice {
    fn new(index: usize, band: Band, rate: u32) -> Self {
        let detector = (band.dynamic() && !band.dynamics.spectral)
            .then(|| Box::new(Detector::new(&band, rate)));
        Self {
            index,
            current: band,
            filter: stereo(&band.design(rate)),
            detector,
        }
    }

    fn adjust(&mut self, mut band: Band, rate: u32, v: Values<'_>, i: usize) {
        let slot = self.index;
        band.hz = (band.hz * v.at(Frequency(slot), i).exp2()).clamp(1., rate as f32 * 0.49999);
        band.q = (band.q * v.at(Resonance(slot), i).exp2()).clamp(0.025, band.shape.max_q());
        let db = self.detector.as_ref().map_or(0., |d| d.db);
        band.gain_db = (band.gain_db + v.at(BandGain(slot), i) + db).clamp(-48., 48.);
        self.tune(band, rate);
    }
    fn tune(&mut self, band: Band, rate: u32) {
        if self.current == band {
            return;
        }
        if (self.current.hz != band.hz
            || self.current.q != band.q
            || self.current.shape != band.shape)
            && let Some(d) = &mut self.detector
        {
            let design = key_design(&band, rate);
            for f in &mut d.filter {
                f.update(&design);
            }
        }
        self.current = band;
        let design = band.design(rate);
        for f in &mut self.filter {
            f.update(&design);
        }
    }

    fn apply(&mut self, frame: &mut Frame) {
        let channel = self.current.channel;
        let [a, b] = components(*frame, channel);
        let a = self.filter[0].sample(a);
        *frame = match channel {
            Channel::Stereo => [a as f32, self.filter[1].sample(b) as f32],
            Channel::Left => [a as f32, b as f32],
            Channel::Right => [b as f32, a as f32],
            Channel::Mid => [(a + b) as f32, (a - b) as f32],
            Channel::Side => [(b + a) as f32, (b - a) as f32],
        }
    }
}

fn compatible(a: &Band, b: &Band) -> bool {
    let spectral = |band: &Band| band.dynamic() && band.dynamics.spectral;
    a.enabled == b.enabled
        && a.dynamic() == b.dynamic()
        && spectral(a) == spectral(b)
        && (!spectral(a) || a.dynamics.external == b.dynamics.external)
}

impl Bank {
    pub(super) fn new(eq: &Equalizer, rate: u32, cancel: &AtomicBool) -> Result<Self, String> {
        let mut voices = vec![];
        let linear = if let Some(taps) = eq.phase.taps() {
            Some(Linear::new_with_cancel(
                &eq.designs(rate),
                rate,
                taps,
                || cancel.load(Ordering::Relaxed),
            )?)
        } else {
            for (i, band) in eq.bands.iter().enumerate().filter(|(_, b)| b.enabled) {
                voices.push(Voice::new(i, *band, rate));
            }
            None
        };
        Ok(Self {
            rate,
            voices,
            linear,
            selective: Selective::new(&eq.bands, rate)?,
            trim: Ramp::new([eq.compensation(rate) + eq.trim_db]),
        })
    }
    pub(super) fn retune(&mut self, old: &Equalizer, new: &Equalizer) -> bool {
        if old.phase != new.phase || old.bands.len() != new.bands.len() {
            return false;
        }
        if old.bands != new.bands {
            if self.linear.is_some()
                || old
                    .bands
                    .iter()
                    .zip(&new.bands)
                    .any(|(a, b)| !compatible(a, b))
            {
                return false;
            }
            for v in &mut self.voices {
                let band = new.bands[v.index];
                if let Some(d) = &mut v.detector {
                    let response = |ms: f32| -(-1000. / (self.rate as f32 * ms)).exp_m1();
                    d.attack = response(band.dynamics.attack_ms);
                    d.release = response(band.dynamics.release_ms);
                }
                v.tune(band, self.rate);
            }
            self.selective.retune(&old.bands, &new.bands, self.rate);
        }
        self.trim
            .set([new.compensation(self.rate) + new.trim_db], self.rate);
        true
    }

    pub(super) fn latency(&self) -> usize {
        self.selective.latency() + self.linear.as_ref().map_or(0, Linear::latency)
    }
    pub(super) fn meter(&self, index: usize) -> f32 {
        self.voices
            .iter()
            .find(|v| v.index == index)
            .and_then(|v| v.detector.as_ref())
            .map_or_else(|| self.selective.meter(index), |d| d.db)
    }

    pub(super) fn process(
        &mut self,
        eq: &Equalizer,
        at: i64,
        data: &mut [Frame],
        key: Option<&[Frame]>,
        v: Values<'_>,
    ) -> Result<(), String> {
        if let Some(fir) = &mut self.linear {
            fir.process(data);
        } else {
            self.minimum(eq, at, data, key, v);
            self.selective.process(at, data, key)?;
        }
        let v = Values {
            back: v.back + self.latency(),
            ..v
        };
        if !self.trim.silent() || !v.links.is_empty() {
            for (i, f) in data.iter_mut().enumerate() {
                let gain =
                    10_f32.powf((self.trim.next()[0] + v.at(Gain, i)).clamp(-96., 48.) / 20.);
                *f = f.map(|s| s * gain);
            }
        }
        Ok(())
    }

    fn minimum(
        &mut self,
        eq: &Equalizer,
        at: i64,
        data: &mut [Frame],
        key: Option<&[Frame]>,
        v: Values<'_>,
    ) {
        for (i, f) in data.iter_mut().enumerate() {
            let dry = *f;
            let update = (at + i as i64).rem_euclid(16) == 0;
            for voice in &mut self.voices {
                let band = eq.bands[voice.index];
                if let Some(d) = &mut voice.detector {
                    let input = if band.dynamics.external {
                        key.map_or(dry, |k| k[i])
                    } else {
                        dry
                    };
                    d.sample(input, &band);
                }
                if update && (voice.detector.is_some() || !v.links.is_empty()) {
                    voice.adjust(band, self.rate, v, i);
                }
                voice.apply(f);
            }
        }
    }
}
