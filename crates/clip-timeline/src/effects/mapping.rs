//! Translate compatible Audacity devices to ordinary editable patches. An
//! Audacity copy must never silently drop a native modulation or a band.
use super::{
    Band, Builtin, Effect, Equalizer, Insert, Rack, Shape, Source, Target, Unit, Utility,
    modulation::Oscillator,
};
use crate::audacity::EffectChain;

impl Effect {
    pub fn number(&self, key: &str, default: f32) -> f32 {
        self.parameters
            .get(key)
            .and_then(|s| s.trim().replace(',', ".").parse::<f32>().ok())
            .filter(|x| x.is_finite())
            .unwrap_or(default)
    }

    /// Lookahead must be known before the graph can schedule its first sample.
    /// The worker verifies the actual delay when it accepts the settings.
    pub fn latency(&self, rate: u32) -> usize {
        let default = match self.kind {
            Builtin::Compressor if self.version == 4 => 3.,
            Builtin::Compressor | Builtin::Limiter => 1.,
            _ => return 0,
        };
        let ms = self
            .parameters
            .get("lookaheadMs")
            .and_then(|v| v.trim().replace(',', ".").parse::<f64>().ok())
            .unwrap_or(default);
        (ms.clamp(0., 1000.) * f64::from(rate) / 1000.) as usize
    }

    fn shelves(&self) -> Unit {
        // Convert the shelf slope S = 0.4 into Q at the saved gain.
        let band = |shape, hz, name| {
            let db = self.number(name, 0.).clamp(-30., 30.);
            let a = 10_f32.powf(db / 40.);
            let q = (1.5 * (a + a.recip()) + 2.).sqrt().recip();
            Band {
                q,
                ..Band::new(shape, hz, db)
            }
        };
        Unit::Equalizer(Equalizer {
            bands: vec![
                band(Shape::LowShelf, 250., "Bass"),
                band(Shape::HighShelf, 4000., "Treble"),
            ],
            trim_db: self.number("Gain", 0.).clamp(-30., 30.),
            ..Default::default()
        })
    }

    fn sweep(&self, rate: u32) -> (Unit, Source, f32) {
        // Audacity sweeps exponentially from an offset below Nyquist.
        // Convert to octaves so the filter can be assigned any other source.
        let offset = self.number("Offset", 30.).clamp(0., 100.) * 0.01;
        let depth = self.number("Depth", 70.).clamp(0., 100.) * 0.01;
        let low = 6. * (1. - offset);
        let hz = rate as f32 * 0.5 * (-low).exp();
        let band = Band {
            q: self.number("Resonance", 2.5).clamp(0.1, 10.),
            ..Band::new(Shape::HighCut, hz, 0.)
        };
        let eq = Equalizer {
            bands: vec![band],
            trim_db: self.number("Gain", -6.).clamp(-30., 30.),
            ..Default::default()
        };
        let osc = Oscillator {
            hz: self.number("Freq", 1.5).clamp(0.1, 4.),
            phase: self.number("Phase", 0.).clamp(0., 360.) / 360.,
            beats: None,
            bipolar: false,
            ..Default::default()
        };
        (
            Unit::Equalizer(eq),
            Source::Oscillator(osc),
            low * depth * std::f32::consts::LOG2_E,
        )
    }
}

impl Rack {
    pub fn import(chain: EffectChain, rate: u32) -> Self {
        let mut rack = Self {
            active: chain.active,
            ..Default::default()
        };
        for effect in chain.entries {
            rack.add_builtin(effect, rate);
        }
        rack
    }

    pub fn add_builtin(&mut self, mut effect: Effect, rate: u32) {
        let enabled = std::mem::replace(&mut effect.active, true);
        let mut insert = match effect.kind {
            Builtin::Wahwah => {
                let (eq, source, depth) = effect.sweep(rate);
                let mut insert = Insert::new(eq);
                insert.map(self.sources.len(), Target::Frequency(0), depth);
                self.sources.push(source);
                insert
            }
            Builtin::BassTreble => Insert::new(effect.shelves()),
            _ => Insert::new(Unit::Compatible(effect.clone())),
        };
        if !matches!(insert.unit, Unit::Compatible(_)) {
            insert.recipe = Some(effect);
        }
        insert.active = enabled;
        self.entries.push(insert);
    }

    pub fn tremolo(&mut self) {
        let mut insert = Insert::new(Unit::Utility(Utility::default()));
        insert.map(self.sources.len(), Target::Amplitude, -0.75);
        self.sources.push(Source::Oscillator(Oscillator {
            beats: Some(0.5),
            bipolar: false,
            ..Default::default()
        }));
        self.entries.push(insert);
    }

    pub(crate) fn audacity(&self, rate: u32) -> Result<EffectChain, String> {
        if self.key.is_some() {
            return Err("Sidechain routing needs a native timeline copy".into());
        }
        let entries: Option<Vec<_>> = self
            .entries
            .iter()
            .map(|entry| entry.compatible(&self.sources, rate))
            .collect();
        let entries =
            entries.ok_or("Native effects or modulation need a timeline copy or rendered audio")?;
        if self.sources.len() != entries.iter().filter(|e| e.kind == Builtin::Wahwah).count() {
            return Err("Keep modulation sources in a native timeline copy".into());
        }
        Ok(EffectChain {
            active: self.active,
            entries,
        })
    }
}

impl Insert {
    pub fn origin(&self) -> Option<Builtin> {
        match &self.unit {
            Unit::Compatible(e) => Some(e.kind),
            _ => self.recipe.as_ref().map(|e| e.kind),
        }
    }

    fn compatible(&self, sources: &[Source], rate: u32) -> Option<Effect> {
        let mut out = if let Unit::Compatible(effect) = &self.unit {
            effect.clone()
        } else {
            let mut effect = self.recipe.clone()?;
            match effect.kind {
                Builtin::BassTreble if self.links.is_empty() => {
                    let Unit::Equalizer(eq) = &self.unit else {
                        return None;
                    };
                    let Unit::Equalizer(mut expected) = effect.shelves() else {
                        return None;
                    };
                    if eq.bands.len() != 2 {
                        return None;
                    }
                    for (key, db, field) in [
                        ("Bass", eq.bands[0].gain_db, &mut expected.bands[0].gain_db),
                        ("Gain", eq.trim_db, &mut expected.trim_db),
                    ] {
                        update(&mut effect, key, db, field)?;
                    }
                    update(
                        &mut effect,
                        "Treble",
                        eq.bands[1].gain_db,
                        &mut expected.bands[1].gain_db,
                    )?;
                    if *eq != expected {
                        return None;
                    }
                }
                Builtin::Wahwah => {
                    let (unit, source, depth) = effect.sweep(rate);
                    let [link] = self.links.as_slice() else {
                        return None;
                    };
                    if self.unit != unit
                        || link.depth != depth
                        || link.target != Target::Frequency(0)
                        || sources.get(link.source) != Some(&source)
                    {
                        return None;
                    }
                }
                _ => return None,
            }
            effect
        };
        out.active = self.active;
        Some(out)
    }
}

fn update(effect: &mut Effect, key: &str, db: f32, field: &mut f32) -> Option<()> {
    if db.abs() > 30. {
        return None;
    }
    if *field != db {
        effect.parameters.insert(key.into(), db.to_string());
        *field = db;
    }
    Some(())
}
