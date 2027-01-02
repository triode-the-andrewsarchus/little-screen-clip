//! A source is sampled once per strip, ahead of its destinations. The small
//! history ring keeps all routings aligned through lookahead and FIR latency.
use crate::{
    Clock,
    effects::{
        Rack,
        modulation::{Link, Source, Target},
    },
    mix::{BLOCK, Frame},
};

pub(super) struct Signal {
    samples: Vec<f32>,
    head: usize,
    level: f32,
    smoothing: [f32; 2],
}

impl Signal {
    pub(super) fn allocate(
        rack: &Rack,
        rate: u32,
        delay: usize,
        remaining: &mut usize,
    ) -> Result<Vec<Self>, String> {
        if !rack.active || rack.sources.is_empty() {
            return Ok(vec![]);
        }
        let length = delay + BLOCK;
        if !rack.enabled().any(|d| !d.links.is_empty()) {
            return Ok(vec![]);
        }
        *remaining = remaining
            .checked_sub(length * rack.sources.len())
            .ok_or("Modulation history exceeds its memory budget")?;
        Ok(rack
            .sources
            .iter()
            .map(|s| Self::new(s, rate, length))
            .collect())
    }

    pub(super) fn new(source: &Source, rate: u32, length: usize) -> Self {
        let mut signal = Self {
            samples: vec![0.; length],
            head: 0,
            level: 0.,
            smoothing: [0.; 2],
        };
        signal.tune(source, rate);
        signal
    }

    pub(super) fn tune(&mut self, source: &Source, rate: u32) {
        if let Source::Follower(f) = source {
            self.smoothing =
                [f.attack_ms, f.release_ms].map(|ms| -(-1000. / (rate as f32 * ms)).exp_m1());
        }
    }

    pub(super) fn render(
        &mut self,
        source: &Source,
        clock: &Clock,
        at: i64,
        rate: f64,
        frames: &[Frame],
        key: Option<&[Frame]>,
    ) {
        for (i, frame) in frames.iter().enumerate() {
            let sec = (at + i as i64) as f64 / rate;
            let value = match source {
                Source::Envelope(curve) => curve.at(sec, 0.),
                Source::Oscillator(osc) => osc.at(
                    sec,
                    if osc.beats.is_some() {
                        clock.beat(sec)
                    } else {
                        0.
                    },
                ),
                Source::Follower(f) => {
                    let [a, b] = if f.external {
                        key.map_or(*frame, |k| k[i])
                    } else {
                        *frame
                    };
                    let peak = a.abs().max(b.abs());
                    self.level +=
                        self.smoothing[usize::from(peak < self.level)] * (peak - self.level);
                    ((20. * self.level.max(1e-8).log10() - f.floor_db) / f.span_db).clamp(0., 1.)
                }
            };
            self.samples[self.head] = value;
            self.head = (self.head + 1) % self.samples.len();
        }
    }
    pub(super) fn last(&self) -> f32 {
        self.sample(1)
    }
    fn sample(&self, back: usize) -> f32 {
        self.samples[(self.head + self.samples.len() - back) % self.samples.len()]
    }
}

#[derive(Clone, Copy)]
pub(super) struct Values<'a> {
    pub links: &'a [Link],
    pub state: &'a [Signal],
    pub back: usize,
}
impl Values<'_> {
    pub fn at(&self, target: Target, i: usize) -> f32 {
        self.links
            .iter()
            .filter(|l| l.target == target)
            .map(|l| l.depth * self.state[l.source].sample(self.back - i))
            .sum()
    }
}
