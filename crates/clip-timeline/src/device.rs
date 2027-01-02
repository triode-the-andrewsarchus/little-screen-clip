//! Persistent device descriptions are inert. They deliberately have no
//! executable path. Only the host can bind an explicitly chosen local module.
use crate::{Curve, Id};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    sync::Arc,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub id: u32,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub inputs: u8,
    pub outputs: u8,
    pub midi: bool,
    pub ara: bool,
    pub parameters: Vec<Parameter>,
    pub latency: u32,
}
impl Device {
    pub fn valid(&self) -> bool {
        let mut used = HashSet::new();
        self.name.len() <= 512
            && self.inputs <= 2
            && (1..=2).contains(&self.outputs)
            && self.latency <= 4_000_000
            && self.parameters.len() <= 512
            && self.parameters.iter().all(|p| {
                used.insert(p.id)
                    && p.name.len() <= 512
                    && p.min.is_finite()
                    && p.max.is_finite()
                    && (p.min..=p.max).contains(&p.default)
            })
    }
    pub fn parameter(&self, id: u32) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub id: Id,
    pub device: Arc<Device>,
    pub format: String,
    /// Identifier for a local executable. Never used for automatic discovery.
    pub fingerprint: String,
    pub state: Option<Arc<str>>,
    pub values: BTreeMap<u32, f64>,
    /// Absolute timeline seconds in the native parameter's units.
    pub automation: BTreeMap<u32, Curve>,
    pub bypass: bool,
    pub wet: f32,
    pub keys: [u8; 2],
    pub velocity: [u8; 2],
}

impl Slot {
    pub fn new(id: Id, device: Device, format: String, fingerprint: String) -> Self {
        Self {
            id,
            device: Arc::new(device),
            format,
            fingerprint,
            state: None,
            values: BTreeMap::new(),
            automation: BTreeMap::new(),
            bypass: false,
            wet: 1.,
            keys: [0, 127],
            velocity: [1, 127],
        }
    }
    pub fn instrument(&self) -> bool {
        self.device.inputs == 0 && self.device.midi
    }
    pub fn value(&self, p: &Parameter) -> f64 {
        self.values.get(&p.id).copied().unwrap_or(p.default)
    }
    pub fn valid(&self) -> bool {
        self.device.valid()
            && self.format.len() <= 32
            && self.fingerprint.len() <= 256
            && self
                .state
                .as_ref()
                .is_none_or(|s| !s.is_empty() && s.len() <= 5_592_408)
            && (0.0..=1.).contains(&self.wet)
            && self.keys[0] <= self.keys[1]
            && self.keys[1] < 128
            && self.velocity[0] > 0
            && self.velocity[0] <= self.velocity[1]
            && self.velocity[1] < 128
            && self.valid_values()
    }
    pub fn accepts(&self, id: u32, value: f64) -> bool {
        self.device
            .parameter(id)
            .is_some_and(|p| (p.min..=p.max).contains(&value))
    }
    fn valid_values(&self) -> bool {
        self.values.iter().all(|(&id, &v)| self.accepts(id, v))
            && self.automation.iter().all(|(&id, curve)| {
                self.device
                    .parameter(id)
                    .is_some_and(|p| curve.valid(p.min as f32..=p.max as f32))
            })
    }
}

pub(crate) fn valid_chain(slots: &[Slot]) -> bool {
    let mut processing = false;
    slots.len() <= 64
        && slots.iter().all(|slot| {
            if !slot.instrument() {
                processing = true;
            }
            slot.valid() && !(processing && slot.instrument())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_invalid_parameter_overrides_and_instruments_below_inserts() {
        let mut dev = Device {
            name: "probe".into(),
            inputs: 0,
            outputs: 2,
            midi: true,
            ara: false,
            parameters: vec![Parameter {
                id: 2,
                name: "knob".into(),
                min: -1.,
                max: 1.,
                default: 0.,
            }],
            latency: 0,
        };
        let synth = Slot::new(1, dev.clone(), "CLAP".into(), String::new());
        dev.inputs = 2;
        let mut fx = Slot::new(2, dev, "VST3".into(), String::new());
        assert!(valid_chain(&[synth.clone(), fx.clone()]));
        assert!(!valid_chain(&[fx.clone(), synth]));
        fx.values.insert(2, f64::INFINITY);
        assert!(!fx.valid());
    }
}
