use super::{Cut, Cutter, Pt, Shape, TAU, noise, unit};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Ring,
    Spiral,
    Rosette,
}

/// Independent arrays can be layered, e.g. large radial slots between
/// two staggered rings. Omitted instances retain their index on edits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pattern {
    pub layout: Layout,
    pub count: u16,
    pub tool: Cutter,
    pub radius: f32,
    pub offset: f32,
    pub radial: bool,
    pub reach: f32,
    pub turns: f32,
    pub clusters: u16,
    pub wander: f32,
    pub jitter: f32,
    pub variation: f32,
    pub seed: u32,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub omitted: BTreeSet<u16>,
}

impl Default for Pattern {
    fn default() -> Self {
        Self {
            layout: Layout::Ring,
            count: 8,
            tool: Cutter::round(0.065),
            radius: 0.72,
            offset: 0.,
            radial: true,
            reach: 0.11,
            turns: 2.,
            clusters: 4,
            wander: 0.,
            jitter: 0.,
            variation: 0.,
            seed: 127,
            omitted: BTreeSet::new(),
        }
    }
}

impl Pattern {
    pub fn ring(count: usize, radius: f32, width: f32) -> Self {
        Self {
            count: count as u16,
            tool: Cutter::round(width),
            radius,
            offset: 0.5 * TAU / count as f32,
            ..Self::default()
        }
    }

    pub(super) fn valid(&self) -> bool {
        (1..=384).contains(&self.count)
            && self.omitted.len() <= 384
            && self.omitted.iter().all(|&i| i < 384)
            && self.tool.valid()
            && (0.0..=1.).contains(&self.radius)
            && self.offset.is_finite()
            && (0.0..=0.5).contains(&self.reach)
            && (-10.0..=10.).contains(&self.turns)
            && (1..=64).contains(&self.clusters)
            && (0.0..=0.5).contains(&self.wander)
            && (0.0..=1.).contains(&self.jitter)
            && (0.0..=0.75).contains(&self.variation)
    }

    pub fn instances(&self) -> impl Iterator<Item = (u16, Cut)> + '_ {
        (0..self.count)
            .filter(|i| !self.omitted.contains(i))
            .map(|i| (i, self.instance(i)))
    }

    fn placement(&self, i: u16) -> (Pt, f32) {
        let t = f32::from(i) / f32::from(self.count);
        let (angle, radius, shift) = match self.layout {
            Layout::Ring => (self.offset + TAU * t, self.radius, Pt::zeros()),
            Layout::Spiral => {
                let s = f32::from(i) / f32::from((self.count - 1).max(1));
                (
                    self.offset + TAU * t * self.turns,
                    self.radius + self.reach * (2. * s - 1.),
                    Pt::zeros(),
                )
            }
            Layout::Rosette => {
                let c = self.clusters.min(self.count);
                let group = i % c;
                let a = self.offset + TAU * f32::from(group) / f32::from(c);
                let k = 1 + (self.count - 1 - group) / c;
                let b = a + TAU * f32::from(i / c) / f32::from(k);
                (a, self.radius, unit(b) * self.reach)
            }
        };
        let radius = radius + self.wander * noise(self.seed, i, 0);
        let angle =
            angle + self.jitter * noise(self.seed, i, 1) * 0.5 * TAU / f32::from(self.count);
        (radius * unit(angle) + shift, angle)
    }

    fn instance(&self, i: u16) -> Cut {
        let (center, angle) = self.placement(i);
        let scale = 1. + self.variation * noise(self.seed, i, 2);
        let mut tool = self.tool;
        // A generated cut must still be movable as a valid hand cut,
        // including at the extremes of the variation control.
        tool.width = (tool.width * scale).clamp(0.001, 0.4);
        tool.length = (tool.length * scale).clamp(0.001, 0.55);
        if self.radial {
            tool.angle += angle;
        }
        Cut {
            center: center.into(),
            tool,
        }
    }

    // Rotations that leave *all* generated shapes unchanged. A fixed-axis
    // noncircular punch can have at most twofold rotational symmetry.
    pub(super) fn symmetry(&self) -> usize {
        if !self.omitted.is_empty() || self.wander + self.jitter + self.variation > 0. {
            return 1;
        }
        let order = match self.layout {
            Layout::Ring => self.count,
            Layout::Rosette if self.count.is_multiple_of(self.clusters) => self.clusters,
            _ => 1,
        };
        if !self.radial && self.tool.shape != Shape::Circle {
            return if order.is_multiple_of(2) { 2 } else { 1 };
        }
        usize::from(order)
    }
}
