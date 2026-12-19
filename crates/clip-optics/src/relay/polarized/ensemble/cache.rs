//! Incident phase screens depend on the emitter and first lens. The
//! drawing, polarization plate, gate and downstream optics can all change.
use super::*;
use crate::relay::Lens;
use std::sync::Arc;

/// An immutable prefix of the fields at the entrance of the mask plane.
/// The source is retained to regenerate missing screens on demand.
pub struct Probes {
    light: Arc<Emitter>,
    sampling: Sampling,
    lens: Lens,
    model: Model,
    vector: bool,
    fields: Vec<Wave>,
    warnings: Vec<String>,
}

impl Probes {
    pub fn source(&self) -> &Arc<Emitter> {
        &self.light
    }

    pub fn cached_count(&self) -> usize {
        self.fields.len()
    }

    pub(super) fn check(&self, instrument: &Ensemble<'_>) -> Result<(), String> {
        if self.sampling != instrument.sampling
            || self.lens != instrument.relay.lenses[0]
            || self.model != instrument.relay.model
            || self.vector != instrument.pupil.is_some()
        {
            return Err(
                "The saved probes need their original source sampling and first lens.".into(),
            );
        }
        Ok(())
    }

    pub(super) fn prefix(&self, warnings: &mut Vec<String>) -> &[Wave] {
        warnings.extend(self.warnings.iter().cloned());
        &self.fields
    }
}

impl Sampling {
    /// Prepare the first half of an independent-pixel exposure. At most
    /// 128 MiB of extra field samples are retained. A zero budget streams
    /// the same probes, in the same order, without keeping any fields.
    pub fn prepare(
        self,
        light: Arc<Emitter>,
        relay: &Relay,
        vector: bool,
        cache_bytes: usize,
        cancel: &AtomicBool,
    ) -> Result<Probes, String> {
        if !self.valid() {
            return Err("Check the phase cycle and the number of independent repeats.".into());
        }
        let grid = light.grid();
        let bytes = grid.size() * std::mem::size_of::<C>() * if vector { 2 } else { 1 };
        let count = (cache_bytes.min(128 * 1024 * 1024) / bytes).min(self.exposures());
        let mut fields = Vec::with_capacity(count);
        let mut warnings = vec![];
        for index in 0..count {
            let pattern = self.pattern(grid, vector, index);
            let wave = Wave::launch(pattern, grid, vector, &|i| light.states()[i], cancel)?;
            fields.push(wave.illuminate(relay, cancel, &mut warnings)?);
        }
        warnings.sort();
        warnings.dedup();
        Ok(Probes {
            light,
            sampling: self,
            lens: relay.lenses[0],
            model: relay.model,
            vector,
            fields,
            warnings,
        })
    }

    pub(super) fn pattern(self, grid: Grid, vector: bool, index: usize) -> Pattern {
        Pattern::new(
            self,
            grid.side(),
            vector,
            index / self.cycle,
            index % self.cycle,
        )
    }
}
