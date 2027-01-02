//! Parameter changes are applied only on the render producer, between blocks.
//! A change to routing, latency or processor layout needs a fresh graph.
use super::{BLOCK, Insert, Stage, Strip, Unit, signals::Signal, utility};
use crate::{
    Id,
    effects::{Rack, modulation::Source},
    mix::Renderer,
};

#[derive(Clone)]
pub struct Adjustment {
    pub track: Id,
    pub slot: usize,
    pub item: Insert,
    pub source: Option<(usize, Source)>,
}

impl Renderer {
    /// Apply a compatible gesture without losing playback position, plug-in
    /// state, lookahead or detector history. Failure leaves the graph intact.
    pub fn adjust(&mut self, change: Adjustment) -> bool {
        let project = &mut self.session.project;
        let (i, rack) = if change.track == 0 {
            (project.tracks.len(), &mut project.master_effects)
        } else {
            let Some((i, t)) = project
                .tracks
                .iter_mut()
                .enumerate()
                .find(|(_, t)| t.id == change.track)
            else {
                return false;
            };
            (i, &mut t.effects)
        };
        self.graph.strips[i].apply(rack, change)
    }
}

impl Strip {
    fn apply(&mut self, rack: &mut Rack, change: Adjustment) -> bool {
        let Adjustment {
            slot, item, source, ..
        } = change;
        let Some(old) = rack.entries.get_mut(slot) else {
            return false;
        };
        if !item.valid(rack.sources.len()) || item.active != old.active {
            return false;
        }
        if let Some((n, src)) = &source
            && !rack.sources.get(*n).is_some_and(|s| same_source(s, src))
        {
            return false;
        }
        let arm = self.signals.is_empty() && !item.links.is_empty();
        if arm && self.latency > 0 {
            return false;
        }
        if rack.active && item.active {
            let Some(stage) = self.stages.iter_mut().find(|s| s.index == slot) else {
                return false;
            };
            if !stage.processor.retune(old, &item, self.rate) {
                return false;
            }
        }
        if arm {
            // First mapping while dragging. Zero-delay strips need one block
            // per source, bounded by MAX_SOURCES and the channel count.
            self.signals = rack
                .sources
                .iter()
                .map(|s| Signal::new(s, self.rate, BLOCK))
                .collect();
        }
        if let Some((n, src)) = source {
            if let Some(signal) = self.signals.get_mut(n) {
                signal.tune(&src, self.rate);
            }
            rack.sources[n] = src;
        }
        *old = item;
        true
    }
}

fn same_source(old: &Source, new: &Source) -> bool {
    std::mem::discriminant(old) == std::mem::discriminant(new) && new.valid()
}

impl Stage {
    fn retune(&mut self, old: &Insert, new: &Insert, rate: u32) -> bool {
        if old == new {
            return true;
        }
        match (self, &old.unit, &new.unit) {
            (Self::Utility(ramp), Unit::Utility(_), Unit::Utility(u)) => {
                ramp.set(utility::values(u), rate)
            }
            (Self::Compressor(c), Unit::Compressor(_), Unit::Compressor(s)) => c.update(*s),
            (Self::Eq(bank), Unit::Equalizer(a), Unit::Equalizer(b)) => return bank.retune(a, b),
            _ => return false,
        }
        true
    }
}

/// Smooth hand-moved faders. Timed automation still has sample resolution.
pub(super) struct Ramp<const N: usize> {
    current: [f32; N],
    target: [f32; N],
    remaining: u32,
}
impl<const N: usize> Ramp<N> {
    pub fn new(current: [f32; N]) -> Self {
        Self {
            current,
            target: current,
            remaining: 0,
        }
    }
    pub fn set(&mut self, target: [f32; N], rate: u32) {
        if target != self.target {
            self.target = target;
            self.remaining = (rate / 250).max(1);
        }
    }
    pub fn silent(&self) -> bool {
        self.remaining == 0 && self.current == [0.; N]
    }
    pub fn next(&mut self) -> [f32; N] {
        if self.remaining == 1 {
            self.current = self.target;
            self.remaining = 0;
        } else if self.remaining > 1 {
            for (v, end) in self.current.iter_mut().zip(self.target) {
                *v += (end - *v) / self.remaining as f32;
            }
            self.remaining -= 1;
        }
        self.current
    }
}
