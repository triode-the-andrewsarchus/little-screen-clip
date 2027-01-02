//! Ordered track and master effects. The render thread owns all signal history.
//! Serial stages see the project time and key signal of their own input.
mod equalize;
mod signals;
mod update;
pub use update::Adjustment;
use update::Ramp;
mod utility;
use super::{AudacityEngine, AudacityInsert, BLOCK, Frame, check, routing::Delay};
use crate::{
    Clock, Id,
    compression::Compressor,
    effects::{Insert, MAX_SOURCES, Rack, Unit},
    equalizer::MAX_BANDS,
};
use signals::{Signal, Values};
use std::sync::atomic::AtomicBool;

pub struct Observation<'a> {
    /// Track ID, or zero for the master.
    pub track: Id,
    pub slot: usize,
    pub rate: u32,
    pub input: &'a [Frame],
    pub output: &'a [Frame],
    pub key: Option<&'a [Frame]>,
    pub modulation: &'a [f32],
    pub meters: [f32; MAX_BANDS],
}

/// An optional read-only tap on the producer thread. Implementations must
/// drop frames rather than block when a consumer is busy.
pub trait Observer: Send {
    fn wants(&self, track: Id, slot: usize) -> bool;
    fn observe(&mut self, view: Observation<'_>);
}

pub(super) struct Build<'a> {
    pub rate: u32,
    pub cancel: &'a AtomicBool,
    pub history: usize,
    serial: usize,
    memory: usize,
}
impl<'a> Build<'a> {
    pub fn new(rate: u32, cancel: &'a AtomicBool) -> Self {
        Self {
            rate,
            cancel,
            history: 8_000_000,
            serial: 0,
            memory: 192 << 20,
        }
    }

    pub fn charge(&mut self, bytes: usize) -> Result<(), String> {
        self.memory = self
            .memory
            .checked_sub(bytes)
            .ok_or("Effects exceed the per-render memory budget")?;
        Ok(())
    }

    fn stage(&mut self, unit: &Unit, channels: usize) -> Result<Stage, String> {
        check(self.cancel)?;
        let rate = self.rate;
        match unit {
            Unit::Utility(u) => Ok(Stage::Utility(Ramp::new(utility::values(u)))),
            Unit::Compressor(v) => Ok(Stage::Compressor(Box::new(Compressor::new(*v, rate)))),
            Unit::Equalizer(eq) => {
                let selective = eq
                    .bands
                    .iter()
                    .any(|b| b.enabled && b.dynamic() && b.dynamics.spectral);
                let filter = eq
                    .phase
                    .taps()
                    .map_or(eq.bands.len() * 8192, |t| 160 * 1024 + 100 * t);
                self.charge(filter + if selective { 3 << 20 } else { 0 })?;
                Ok(Stage::Eq(Box::new(equalize::Bank::new(
                    eq,
                    rate,
                    self.cancel,
                )?)))
            }
            Unit::Compatible(effect) => {
                self.serial += 1;
                Ok(Stage::Worker(AudacityInsert {
                    id: self.serial,
                    channels,
                    rate,
                    latency: effect.latency(rate),
                    effect: effect.clone(),
                }))
            }
        }
    }
}

pub(super) struct Strip {
    signals: Vec<Signal>,
    stages: Vec<Slot>,
    pub latency: usize,
    pub tail: usize,
    track: Id,
    rate: u32,
}

struct Slot {
    index: usize,
    history: usize,
    key_delay: Delay,
    processor: Stage,
}

enum Stage {
    Utility(Ramp<4>),
    Eq(Box<equalize::Bank>),
    Compressor(Box<Compressor>),
    Worker(AudacityInsert),
}

pub(super) struct Render<'a> {
    pub clock: &'a Clock,
    pub engine: &'a mut Option<Box<dyn AudacityEngine>>,
    pub observer: &'a mut Option<Box<dyn Observer>>,
    pub cancel: &'a AtomicBool,
}

impl Stage {
    fn latency(&self) -> usize {
        match self {
            Self::Eq(bank) => bank.latency(),
            Self::Worker(v) => v.latency,
            _ => 0,
        }
    }
    fn tail(&self, rate: u32) -> usize {
        // Allow decay on whole renders. Explicit ranges stay sample-bounded.
        if let Self::Worker(v) = self
            && v.effect.kind == crate::audacity::Builtin::Reverb
        {
            let e = &v.effect;
            let delay = e.number("Delay", 10.).clamp(0., 200.) * 0.001;
            let room = e.number("RoomSize", 75.).clamp(0., 100.) * 0.009 + 0.1;
            let decay = e.number("Reverberance", 50.).clamp(0., 100.) * 0.01;
            let feedback = 1. - 0.7 * (0.02_f32 / 0.7).powf(decay);
            let seconds = delay + 0.12 + 0.038 * room * (-4.5 / feedback.log10());
            (seconds * rate as f32).ceil() as usize
        } else {
            0
        }
    }

    fn meters(&self) -> [f32; MAX_BANDS] {
        match self {
            Self::Eq(bank) => std::array::from_fn(|i| bank.meter(i)),
            Self::Compressor(compressor) => {
                let mut meters = [0.; MAX_BANDS];
                meters[0] = -compressor.reduction_db();
                meters
            }
            _ => [0.; MAX_BANDS],
        }
    }
}

struct Input<'a> {
    at: i64,
    data: &'a mut [Frame],
    key: Option<&'a [Frame]>,
    controls: Values<'a>,
}

impl Slot {
    fn process(
        &mut self,
        entry: &Insert,
        input: Input<'_>,
        render: &mut Render<'_>,
    ) -> Result<(), String> {
        let Input {
            at,
            data,
            key,
            controls,
        } = input;
        match (&mut self.processor, &entry.unit) {
            (Stage::Worker(setup), _) => render
                .engine
                .as_mut()
                .ok_or("This project requires the Audacity worker")?
                .process(setup, data, render.cancel)?,
            (Stage::Utility(ramp), Unit::Utility(u)) => utility::utility(u, ramp, controls, data),
            (Stage::Eq(bank), Unit::Equalizer(eq)) => bank.process(eq, at, data, key, controls)?,
            (Stage::Compressor(c), Unit::Compressor(s)) => {
                let key = key.filter(|_| entry.external);
                if controls.links.is_empty() {
                    c.process(data, key);
                } else {
                    for (i, f) in data.iter_mut().enumerate() {
                        if (at + i as i64).rem_euclid(16) == 0 {
                            c.update(utility::compression(*s, controls, i));
                        }
                        c.process(std::slice::from_mut(f), key.map(|k| &k[i..=i]));
                    }
                }
            }
            _ => return Err("Device state changed during render".into()),
        }
        Ok(())
    }
}

impl Strip {
    pub fn new(
        rack: &Rack,
        track: Id,
        channels: usize,
        build: &mut Build<'_>,
    ) -> Result<Self, String> {
        let mut stages = vec![];
        let mut latency = 0;
        let mut tail = 0;
        for (index, entry) in rack
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| rack.active && e.active)
        {
            let processor = build.stage(&entry.unit, channels)?;
            let delay = processor.latency();
            let key_delay = Delay::allocate(
                if rack.key.is_some() { delay } else { 0 },
                &mut build.history,
            )?;
            tail += processor.tail(build.rate);
            stages.push(Slot {
                index,
                history: latency,
                processor,
                key_delay,
            });
            latency += delay;
            if latency > 4_000_000 {
                return Err("Excessive device latency".into());
            }
        }
        let signals = Signal::allocate(rack, build.rate, latency, &mut build.history)?;
        Ok(Self {
            signals,
            stages,
            latency,
            tail,
            track,
            rate: build.rate,
        })
    }

    pub fn process(
        &mut self,
        rack: &Rack,
        start: i64,
        frames: &mut [Frame],
        mut key: Option<&mut [Frame]>,
        render: &mut Render<'_>,
    ) -> Result<(), String> {
        if self.stages.is_empty() {
            return Ok(());
        }
        let mut values = [0.; MAX_SOURCES];
        for (i, signal) in self.signals.iter_mut().enumerate() {
            signal.render(
                &rack.sources[i],
                render.clock,
                start,
                self.rate.into(),
                frames,
                key.as_deref(),
            );
            values[i] = signal.last();
        }
        let mut scratch = [[0.; 2]; BLOCK];
        let input = &mut scratch[..frames.len()];
        for stage in &mut self.stages {
            check(render.cancel)?;
            let entry = &rack.entries[stage.index];
            let controls = Values {
                links: &entry.links,
                state: &self.signals,
                back: frames.len() + stage.history,
            };
            let tap = render
                .observer
                .as_deref()
                .is_some_and(|o| o.wants(self.track, stage.index));
            if tap {
                input.copy_from_slice(frames);
            }
            stage.process(
                entry,
                Input {
                    at: start - stage.history as i64,
                    data: frames,
                    key: key.as_deref(),
                    controls,
                },
                render,
            )?;
            if tap && let Some(observer) = render.observer.as_mut() {
                observer.observe(Observation {
                    track: self.track,
                    slot: stage.index,
                    rate: self.rate,
                    input,
                    output: frames,
                    key: key.as_deref(),
                    modulation: &values[..rack.sources.len()],
                    meters: stage.processor.meters(),
                });
            }
            if let Some(k) = key.as_deref_mut() {
                for f in k {
                    *f = stage.key_delay.next(*f);
                }
            }
        }
        Ok(())
    }
}
