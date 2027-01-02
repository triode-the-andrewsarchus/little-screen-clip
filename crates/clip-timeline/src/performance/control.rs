//! Sample-accurate changes for scalar plug-in controls. The most recently
//! played lock overrides the lane until it releases, then any earlier held
//! lock resumes. The underlying automation never gets overwritten.
use crate::{Clock, Curve, Id, Note, Slot};
use std::collections::{BTreeMap, BTreeSet};

pub type Change = (u32, u32, f64);
type Edge = (i64, bool, (i64, Id), f64);
type Overrides = Vec<(i64, Option<f64>)>;

struct Control {
    id: u32,
    default: f64,
    limits: (f64, f64),
    envelope: Curve,
    events: Overrides,
    last: Option<f64>,
    touch: Option<f64>,
}
impl Control {
    fn new(slot: &Slot, p: &crate::Parameter) -> Self {
        Self {
            id: p.id,
            default: slot.value(p),
            limits: (p.min, p.max),
            envelope: slot.automation.get(&p.id).cloned().unwrap_or_default(),
            events: vec![],
            last: None,
            touch: None,
        }
    }
    fn value(&self, at: i64, rate: f64) -> f64 {
        let i = self.events.partition_point(|e| e.0 <= at);
        if let Some(v) = i.checked_sub(1).and_then(|i| self.events[i].1) {
            return v;
        }
        if self.envelope.points.is_empty() {
            return self.default;
        }
        let v = self.envelope.at(at as f64 / rate, self.default as f32) as f64;
        v.clamp(self.limits.0, self.limits.1)
    }
    fn emit(
        &mut self,
        out: &mut Vec<Change>,
        start: i64,
        at: i64,
        rate: f64,
    ) -> Result<(), String> {
        let value = self.touch.unwrap_or_else(|| self.value(at, rate));
        if self.last != Some(value) {
            if out.len() >= 8192 {
                return Err("Too many control changes in one plug-in block".into());
            }
            out.push(((at - start) as u32, self.id, value));
            self.last = Some(value);
        }
        Ok(())
    }
    fn changes(
        &mut self,
        out: &mut Vec<Change>,
        start: i64,
        end: i64,
        rate: f64,
        reset: bool,
    ) -> Result<(), String> {
        if self.touch.is_some() {
            return self.emit(out, start, start, rate);
        }
        if reset || self.last.is_none() {
            self.last = None;
            self.emit(out, start, start, rate)?;
        }
        let mut at = self.events.partition_point(|e| e.0 < start);
        let frame = |t: f64| (t * rate).round() as i64;
        let mut index = self
            .envelope
            .points
            .partition_point(|p| frame(p.time) < start);
        // Anchor interpolation samples to the timeline, never to host
        // buffer boundaries. Authored points and gate changes are exact.
        let mut tick = if self.envelope.points.len() < 2 {
            end
        } else {
            start + (-start).rem_euclid(32)
        };
        loop {
            let edge = self.events.get(at).map_or(end, |e| e.0);
            let knot = self
                .envelope
                .points
                .get(index)
                .map_or(end, |p| frame(p.time));
            let next = edge.min(knot).min(tick);
            if next >= end {
                break;
            }
            self.emit(out, start, next, rate)?;
            if next == edge {
                at += 1;
            }
            if next == knot {
                index += 1;
            }
            if next == tick {
                tick += 32;
            }
        }
        Ok(())
    }
}

fn overrides(mut edges: Vec<Edge>) -> Overrides {
    edges.sort_by_key(|e| (e.0, e.1));
    let mut held = BTreeMap::new();
    let mut events = Vec::with_capacity(edges.len());
    for (at, start, id, v) in edges {
        if start {
            held.insert(id, v);
        } else {
            held.remove(&id);
        }
        events.push((at, held.last_key_value().map(|(_, v)| *v)));
    }
    events
}

pub(super) struct Controls(Vec<Control>);

impl Controls {
    pub fn new<'a>(
        slot: &Slot,
        notes: impl Iterator<Item = &'a Note>,
        clock: &Clock,
        rate: f64,
    ) -> Result<Self, String> {
        let frame = |beat| (clock.seconds(beat) * rate).round() as i64;
        let mut gates: BTreeMap<u32, Vec<Edge>> = BTreeMap::new();
        let mut ids: BTreeSet<_> = slot.automation.keys().copied().collect();
        let mut count = 0;
        for n in notes {
            for lock in n.locks.iter().filter(|l| l.slot == slot.id) {
                count += 1;
                if count > super::MAX_EVENTS || !slot.accepts(lock.parameter, lock.value) {
                    return Err("Invalid or excessive per-note parameter locks".into());
                }
                let start = frame(n.beat);
                let end = frame(n.end()).max(start + 1);
                let list = gates.entry(lock.parameter).or_default();
                list.push((start, true, (start, n.id), lock.value));
                list.push((end, false, (start, n.id), lock.value));
                ids.insert(lock.parameter);
            }
        }
        let mut controls = Vec::new();
        for id in ids {
            let param = slot
                .device
                .parameter(id)
                .ok_or("Unknown parameter in automation")?;
            controls.push(Control {
                events: overrides(gates.remove(&id).unwrap_or_default()),
                ..Control::new(slot, param)
            });
        }
        Ok(Self(controls))
    }
    pub fn resume(&mut self, previous: &Self, old: &Slot, slot: &Slot) {
        let ids: BTreeSet<_> = self.0.iter().map(|c| c.id).collect();
        for p in &slot.device.parameters {
            if !ids.contains(&p.id)
                && (old.value(p) != slot.value(p)
                    || previous.0.iter().any(|c| {
                        c.id == p.id
                            && (c.touch.is_some()
                                || !c.events.is_empty()
                                || !c.envelope.points.is_empty())
                    }))
            {
                self.0.push(Control::new(slot, p));
            }
        }
    }
    pub fn touch(&mut self, slot: &Slot, values: &BTreeMap<u32, f64>) -> Result<(), String> {
        for (&id, &value) in values {
            if !slot.accepts(id, value) {
                return Err("Invalid live plug-in parameter".into());
            }
        }
        let mut fresh = values.clone();
        for c in &mut self.0 {
            let value = fresh.remove(&c.id);
            if c.touch != value {
                c.last = None;
                c.touch = value;
            }
        }
        for (id, value) in fresh {
            let p = slot.device.parameter(id).ok_or("Unknown live parameter")?;
            self.0.push(Control {
                touch: Some(value),
                ..Control::new(slot, p)
            });
        }
        Ok(())
    }
    pub fn changes(
        &mut self,
        out: &mut Vec<Change>,
        start: i64,
        end: i64,
        rate: f64,
        reset: bool,
    ) -> Result<(), String> {
        out.clear();
        for c in &mut self.0 {
            c.changes(out, start, end, rate, reset)?;
        }
        out.sort_by_key(|e| e.0);
        Ok(())
    }
}
