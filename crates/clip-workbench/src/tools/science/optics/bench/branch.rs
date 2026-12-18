//! Per-launch budgets shared by all paths, including non-Fresnel splitters.
//! Photographic sampling uses the same draw for every incident Stokes basis.
use super::fresnel::Coefficients;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
pub(super) enum Mode {
    #[default]
    Direct,
    Enumerate,
    Sample,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Limits {
    pub diagram: bool,
    pub image: Mode,
    pub threshold: f64,
    pub interactions: usize,
    pub branches: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            diagram: true,
            image: Mode::Direct,
            threshold: 1e-5,
            interactions: 192,
            branches: 32,
        }
    }
}

impl Limits {
    pub fn legacy() -> Self {
        Self {
            diagram: false,
            threshold: 1e-10,
            branches: 192,
            ..Self::default()
        }
    }

    pub fn valid(self) -> bool {
        (1e-12..=0.1).contains(&self.threshold)
            && (1..=2048).contains(&self.interactions)
            && (1..=512).contains(&self.branches)
    }

    pub fn controls(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.diagram, "Show glass reflections");
        ui.horizontal_wrapped(|ui| {
            ui.label("Photo paths");
            ui.selectable_value(&mut self.image, Mode::Direct, "Direct");
            ui.selectable_value(&mut self.image, Mode::Enumerate, "Split");
            ui.selectable_value(&mut self.image, Mode::Sample, "Sample");
        });
        ui.weak(match self.image {
            Mode::Direct => "Keep transmission and total reflection. Use Ghosts for selected double reflections.",
            Mode::Enumerate => "Follow both arms. The photo includes internal reflections and replaces the ghost pass.",
            Mode::Sample => "Importance sample one arm per interface. Increase pupil samples to reduce noise.",
        });
        ui.add(
            egui::Slider::new(&mut self.threshold, 1e-12..=0.1)
                .logarithmic(true)
                .custom_formatter(|v, _| format!("{v:.1e}"))
                .text("Min fraction"),
        );
        ui.add(
            egui::Slider::new(&mut self.interactions, 1..=2048)
                .logarithmic(true)
                .text("Interactions"),
        );
        ui.add(
            egui::Slider::new(&mut self.branches, 1..=512)
                .logarithmic(true)
                .text("Paths"),
        );
        ui.weak("Limits apply to the whole tree per launch. Pruned power is discarded.");
    }
}

pub(super) struct Budget {
    pub cutoff: f64,
    remaining: usize,
    available: usize,
    pub pruned: usize,
    pub gradient_steps: usize,
}

impl Budget {
    pub fn new(limits: Limits, power: f64) -> Self {
        Self {
            cutoff: limits.threshold * power,
            remaining: limits.interactions,
            available: limits.branches.saturating_sub(1),
            pruned: 0,
            gradient_steps: 8192,
        }
    }

    pub fn step(&mut self) -> bool {
        if self.remaining == 0 {
            self.pruned += 1;
            return false;
        }
        self.remaining -= 1;
        true
    }

    pub fn admit<T>(&mut self, pending: &mut Vec<T>, start: usize, power: impl Fn(&T) -> f64) {
        let count = pending.len() - start;
        if count == 0 {
            return;
        }
        let mut accepted = 0;
        for k in start..pending.len() {
            if self.available > 0 && power(&pending[k]) > self.cutoff {
                pending.swap(start + accepted, k);
                self.available -= 1;
                accepted += 1;
            }
        }
        pending.truncate(start + accepted);
        self.pruned += count - accepted;
    }
}

// SplitMix64 gives repeatable, decorrelated draws at consecutive contacts.
pub(super) fn random(sample: f64, depth: usize, dimension: u64) -> f64 {
    let seed = (sample * (1_u64 << 52) as f64) as u64;
    let mut z =
        seed.wrapping_add((depth as u64 * 4 + dimension + 1).wrapping_mul(0x9e3779b97f4a7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
}

impl Mode {
    /// Returns inverse sampling weights for reflection and transmission.
    pub fn weights(self, c: Coefficients, sample: f64, depth: usize) -> [f64; 2] {
        if c.cos_t.is_none() {
            return [1., 0.];
        }
        match self {
            Self::Direct => [0., 1.],
            Self::Enumerate => [1., 1.],
            Self::Sample => {
                // Choose between the surviving channels. Feed the same
                // choice to every Stokes basis vector, including for a
                // strongly absorbing film with R + T far below one.
                let r = c.r[0].norm_sqr() + c.r[1].norm_sqr();
                let t = c.t[0].norm_sqr() + c.t[1].norm_sqr();
                let p = if r == 0. { 0. } else { r / (r + t) };
                if random(sample, depth, 0) < p {
                    [1. / p, 0.]
                } else {
                    [0., 1. / (1. - p)]
                }
            }
        }
    }
}
