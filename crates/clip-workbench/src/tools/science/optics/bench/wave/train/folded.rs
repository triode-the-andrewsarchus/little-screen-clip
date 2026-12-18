//! A beam follows the center ray from plane to plane. Plan all reachable
//! output paths before allocating fields. Feedback requires an explicit
//! visit limit. Other budget overruns always abort the entire calculation.
mod cache;
mod controls;
pub(super) use cache::Cache;
mod example;
mod view;
pub(in super::super) use controls::Tuner;
pub(in super::super) use example::Example;
mod geometry;
mod propagation;
#[cfg(test)]
mod tests;
use super::*;
use crate::tools::science::optics::bench::{Kind, MAX_PARTS, V, trace::Ray};
use clip_optics::experiment::paths::{Coherence, Projection};
use geometry::{Layout, Route, Step};

const MAX_VISITS: usize = 32;
const MAX_ROUTES: usize = 2 * MAX_VISITS + 1;
pub(super) const MAX_EVENTS: usize = 256;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub(in super::super) struct Options {
    pub enabled: bool,
    /// Zero keeps the original open-path model. A positive limit includes
    /// the first hit at a station travelling in a given direction.
    visits: usize,
    receiver: Option<usize>,
    arm: usize,
    pub inspect: bool,
    coherence: Coherence,
}
impl Options {
    pub fn same_ports(&self, other: &Self) -> bool {
        self.enabled == other.enabled
            && self.visits == other.visits
            && self.receiver == other.receiver
            && self.arm == other.arm
            && self.inspect == other.inspect
    }

    pub(super) fn valid(&self) -> bool {
        self.receiver.is_none_or(|i| i < MAX_PARTS)
            && self.visits <= MAX_VISITS
            && self.arm < MAX_ROUTES
            && self.coherence.valid()
    }
}

pub(super) struct Plan {
    pub source: usize,
    routes: Vec<Route>,
    stopped: Vec<Route>,
    warnings: Vec<String>,
}

impl Plan {
    pub fn prepare(scene: &[Part], s: &Setup) -> Result<Self, String> {
        let options = &s.folded;
        let layout = Layout::new(scene, options.visits)?;
        let receiver = layout.receiver(options.receiver)?;
        let routes = layout
            .routes
            .into_iter()
            .filter(|r| r.receiver() == receiver)
            .collect::<Vec<_>>();
        let axis = scene[receiver].axis();
        let sign = routes[0].last().ray.d.dot(&axis).signum();
        if routes
            .iter()
            .any(|r| r.last().ray.d.dot(&axis) * sign <= 0.)
        {
            return Err(
                "Separate the two sides of the receiving plane before combining waves.".into(),
            );
        }
        let len = routes.len();
        let mut warnings = layout.warnings;
        if len > 2 {
            warnings.push(format!(
                "All {len} paths contribute. The two shown start with the selected arm."
            ));
        }
        Ok(Self {
            source: layout.source,
            stopped: layout.stopped,
            routes,
            warnings,
        })
    }
}
