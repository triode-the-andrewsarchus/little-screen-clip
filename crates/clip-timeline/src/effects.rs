//! Track and master devices. Sources belong to a strip, so moving an insert
//! moves its routings and a single source can control many inserts.
mod mapping;
pub mod modulation;

use crate::{
    audacity::{Builtin, Effect},
    compression::{Model, Settings},
    equalizer::{Band, Equalizer, Phase, Shape},
};
use modulation::{Link, Source, Target};
use serde::{Deserialize, Serialize};

pub const MAX_SOURCES: usize = 64;
pub const MAX_INSERTS: usize = 64;
pub const MAX_LINKS: usize = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rack {
    pub active: bool,
    /// Optional pre-fader signal used by external detectors.
    #[serde(default)]
    pub key: Option<crate::Id>,
    pub sources: Vec<Source>,
    pub entries: Vec<Insert>,
}

impl Default for Rack {
    fn default() -> Self {
        Self {
            active: true,
            key: None,
            sources: vec![],
            entries: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Utility {
    pub gain_db: f32,
    pub amplitude: f32,
    pub pan: f32,
    pub width: f32,
    pub invert: [bool; 2],
    pub swap: bool,
}
impl Default for Utility {
    fn default() -> Self {
        Self {
            gain_db: 0.,
            amplitude: 1.,
            pan: 0.,
            width: 1.,
            invert: [false; 2],
            swap: false,
        }
    }
}
impl Utility {
    fn valid(&self) -> bool {
        (-96.0..=36.).contains(&self.gain_db)
            && (0.0..=2.).contains(&self.amplitude)
            && (-1.0..=1.).contains(&self.pan)
            && (0.0..=3.).contains(&self.width)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Unit {
    Equalizer(Equalizer),
    Compressor(Settings),
    Utility(Utility),
    /// Named, statically selected algorithms only. These cannot load plug-in code.
    Compatible(Effect),
}

impl Unit {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Equalizer(_) => "Parametric EQ",
            Self::Utility(_) => "Utility",
            Self::Compressor(_) => "Compressor",
            Self::Compatible(e) => e.kind.name(),
        }
    }

    pub fn eq(bands: impl IntoIterator<Item = Band>) -> Self {
        Self::Equalizer(Equalizer {
            bands: bands.into_iter().collect(),
            ..Default::default()
        })
    }

    /// Each preset remains an editable set of ordinary bands.
    pub fn graphic() -> Self {
        Self::eq((0..31).map(|i| Band {
            q: 4.318,
            ..Band::new(Shape::Bell, 1000. * ((i - 17) as f32 / 3.).exp2(), 0.)
        }))
    }

    pub fn compressor(model: Model) -> Self {
        Self::Compressor(Settings::preset(model))
    }

    fn valid(&self) -> bool {
        match self {
            Self::Equalizer(v) => v.valid(),
            Self::Compressor(v) => v.valid(),
            Self::Utility(v) => v.valid(),
            Self::Compatible(v) => {
                v.valid() && v.active && !matches!(v.kind, Builtin::Wahwah | Builtin::BassTreble)
            }
        }
    }

    pub fn supports(&self, target: Target) -> bool {
        use Target::*;
        match self {
            Self::Utility(_) => matches!(target, Gain | Pan | Width | Amplitude),
            Self::Equalizer(q) => match target {
                Gain => true,
                Frequency(i) | BandGain(i) | Resonance(i) => {
                    q.phase == Phase::Minimum
                        && q.bands.get(i).is_some_and(|b| {
                            !b.dynamics.spectral
                                && (!matches!(target, BandGain(_)) || b.shape.has_gain())
                        })
                }
                _ => false,
            },
            Self::Compressor(_) => matches!(
                target,
                Gain | Ratio | Threshold | Mix | Attack | Release | Drive
            ),
            Self::Compatible(_) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Insert {
    pub active: bool,
    #[serde(default)]
    pub external: bool,
    pub unit: Unit,
    pub links: Vec<Link>,
    /// Retain the Audacity spelling and defaults for an unmodified recipe.
    pub(crate) recipe: Option<Effect>,
}

impl Insert {
    pub fn new(unit: Unit) -> Self {
        Self {
            active: true,
            unit,
            external: false,
            links: vec![],
            recipe: None,
        }
    }

    pub fn remove_band(&mut self, index: usize) {
        if let Unit::Equalizer(eq) = &mut self.unit
            && index < eq.bands.len()
        {
            eq.bands.remove(index);
            self.links.retain_mut(|link| link.target.remove_band(index));
        }
    }

    pub fn map(&mut self, source: usize, target: Target, depth: f32) {
        if let Some(link) = self
            .links
            .iter_mut()
            .find(|l| l.source == source && l.target == target)
        {
            link.depth = depth;
        } else if self.links.len() < MAX_LINKS && self.unit.supports(target) {
            self.links.push(Link {
                source,
                target,
                depth,
            });
        }
    }

    pub(crate) fn valid(&self, sources: usize) -> bool {
        self.unit.valid()
            && self.recipe.as_ref().is_none_or(Effect::valid)
            && self.links.len() <= MAX_LINKS
            && self
                .links
                .iter()
                .all(|l| l.valid(sources) && self.unit.supports(l.target))
    }
}

impl Rack {
    pub fn enabled(&self) -> impl Iterator<Item = &Insert> {
        self.entries.iter().filter(|v| self.active && v.active)
    }

    pub fn valid(&self) -> bool {
        self.entries.len() <= MAX_INSERTS
            && self.sources.len() <= MAX_SOURCES
            && self.sources.iter().all(Source::valid)
            && self.entries.iter().all(|v| v.valid(self.sources.len()))
    }

    pub fn remove_source(&mut self, index: usize) {
        if index >= self.sources.len() {
            return;
        }
        self.sources.remove(index);
        for v in &mut self.entries {
            v.links.retain_mut(|l| {
                let keep = l.source != index;
                if l.source > index {
                    l.source -= 1;
                }
                keep
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audacity::EffectChain;
    use modulation::{Oscillator, Wave};

    #[test]
    fn sweeping_filter_and_two_shelves_are_ordinary_editable_devices() {
        let chain = EffectChain {
            active: true,
            entries: [Builtin::Wahwah, Builtin::BassTreble]
                .map(|kind| Effect {
                    kind,
                    version: 4,
                    active: true,
                    parameters: [("Offset".into(), "30".into()), ("Bass".into(), "13".into())]
                        .into(),
                })
                .to_vec(),
        };
        let mut rack = Rack::import(chain.clone(), 48000);
        assert!(rack.valid());
        assert_eq!(rack.audacity(48000).unwrap(), chain);
        let Unit::Equalizer(ref wah) = rack.entries[0].unit else {
            panic!()
        };
        assert_eq!(wah.bands[0].shape, Shape::HighCut);
        assert!((wah.bands[0].hz - 24000. * (-4.2f32).exp()).abs() < 0.002);
        let Unit::Equalizer(ref shelves) = rack.entries[1].unit else {
            panic!()
        };
        assert_eq!(shelves.bands[0].gain_db, 13.);
        assert_eq!(shelves.bands[1].hz, 4000.);
        rack.sources[0] = Source::Follower(Default::default());
        assert!(rack.valid());
        assert!(rack.audacity(48000).is_err());
    }

    #[test]
    fn removing_bands_and_sources_keeps_other_connections_intact() {
        let mut rack = Rack::default();
        rack.tremolo();
        rack.sources.push(Source::Follower(Default::default()));
        let mut insert = Insert::new(Unit::graphic());
        insert.map(0, Target::Frequency(1), -0.3);
        insert.map(1, Target::BandGain(2), -8.);
        insert.map(1, Target::Frequency(3), 1.);
        insert.remove_band(2);
        rack.entries.push(insert);
        rack.remove_source(0);
        assert!(rack.valid());
        assert!(rack.entries[0].links.is_empty());
        assert_eq!(
            rack.entries[1].links,
            [Link {
                source: 0,
                target: Target::Frequency(2),
                depth: 1.
            }]
        );
        assert!(rack.audacity(48000).is_err());
    }

    #[test]
    fn clocked_modulation_is_stable_through_loops_and_seeks() {
        let mut osc = Oscillator {
            beats: Some(2.),
            ..Default::default()
        };
        assert_eq!(osc.at(-3., -2.), osc.at(0., 0.));
        assert_eq!(osc.at(0.5, 1.), -1.);
        osc.wave = Wave::Random;
        assert_eq!(osc.at(0.8, 1.4), osc.at(0., 0.));
        assert_ne!(osc.at(5., 2.), osc.at(0., 0.));
    }
}
