//! Time and frequency selections for native spectral processing.
pub mod analysis;
mod brush;
mod layers;
mod mask;
pub use brush::{Band, Brush, MAX_PARTIALS, MAX_POINTS};
use mask::Mask;
pub mod noise;
mod stft;

pub use realfft::num_complex::Complex32;
pub use stft::Stft;

use serde::{Deserialize, Serialize};

/// Maximum number of spectral edits accepted by one render instance.
pub const MAX_EDITS: usize = 256;

/// Frequency treatment within a spectral selection.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Adjust amplitude by decibels in the range -120 through +48.
    Gain(f32),
    Delete,
    /// Keep the selected band and suppress other frequencies during the edit.
    Isolate,
    /// Estimate the selected magnitudes from nearby bins, retaining phase.
    Repair,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub window: usize,
    pub edits: Vec<Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<RoomTone>,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            window: 2048,
            edits: vec![],
            noise: None,
        }
    }
}

/// A track-wide reduction and its learned reference. The sample media remain unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoomTone {
    pub profile: std::sync::Arc<noise::Profile>,
    pub settings: noise::Settings,
    pub enabled: bool,
}

impl Layer {
    pub fn processor(&self, rate: u32) -> Result<Editor, String> {
        let mut editor = Editor::new(&self.edits, rate, self.window)?;
        if let Some(n) = self.active_noise() {
            editor.noise = Some(noise::Reduction::new(
                &n.profile,
                n.settings,
                rate,
                self.window,
            )?);
        }
        Ok(editor)
    }
    fn active_noise(&self) -> Option<&RoomTone> {
        self.noise
            .as_ref()
            .filter(|n| n.enabled && n.settings.reduction_db > 0.)
    }

    pub fn valid(&self) -> bool {
        (64..=32768).contains(&self.window)
            && self.window.is_power_of_two()
            && self
                .noise
                .as_ref()
                .is_none_or(|n| n.profile.valid() && n.settings.valid())
            && self.edits.len() <= MAX_EDITS
            && self.edits.iter().all(|e| {
                e.valid()
                    && e.start.abs() <= crate::MAX_TIME
                    && e.end.abs() <= crate::MAX_TIME
                    && e.high_hz <= 384000.
            })
    }

    pub fn latency(&self) -> usize {
        if self
            .edits
            .iter()
            .any(|e| e.enabled && e.action != Action::Gain(0.))
            || self.active_noise().is_some()
        {
            self.window
        } else {
            0
        }
    }
}

/// A spectral selection bounded in absolute project seconds and Hertz.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edit {
    pub start: f64,
    pub end: f64,
    pub low_hz: f32,
    pub high_hz: f32,
    /// Width of the transition extending beyond each frequency edge.
    pub feather_hz: f32,
    /// Width of each transition inside the time selection.
    pub fade_ms: f32,
    pub action: Action,
    #[serde(default, skip_serializing_if = "Brush::plain")]
    pub brush: Brush,
    pub enabled: bool,
}

impl Edit {
    pub fn valid(&self) -> bool {
        self.start.is_finite()
            && self.end.is_finite()
            && self.start < self.end
            && self.low_hz >= 0.
            && self.high_hz.is_finite()
            && self.low_hz < self.high_hz
            && self.feather_hz.is_finite()
            && self.feather_hz >= 0.
            && self.fade_ms.is_finite()
            && self.fade_ms >= 0.
            && self.brush.valid()
            && match self.action {
                Action::Gain(db) => (-120. ..=48.).contains(&db),
                _ => true,
            }
    }
}

/// Stateful stereo rendering for spectral selections, applied in listed order.
///
/// The time edges are applied to the delayed samples, so audio outside the
/// selected time ranges is passed through exactly. Overlap-add window length
/// determines the joint time/frequency resolution of nearby edits.
pub struct Editor {
    stft: Stft,
    masks: Vec<Mask>,
    layers: layers::Layers,
    noise: Option<noise::Reduction>,
    audition_removed: bool,
}

impl Editor {
    pub fn new(edits: &[Edit], rate: u32, window: usize) -> Result<Self, String> {
        if edits.len() > MAX_EDITS {
            return Err(format!(
                "At most {MAX_EDITS} spectral edits can be processed together"
            ));
        }
        let stft = Stft::new(rate, window)?;
        let masks = edits
            .iter()
            .filter_map(|edit| Mask::new(edit, rate, window).transpose())
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            stft,
            masks,
            layers: layers::Layers::new(window, edits.len()),
            noise: None,
            audition_removed: false,
        })
    }

    pub fn latency(&self) -> usize {
        self.stft.latency()
    }

    /// Audition the polarity-preserving difference between input and edited audio.
    pub fn set_audition_removed(&mut self, enabled: bool) {
        self.audition_removed = enabled;
    }

    /// Process input at its absolute project frame. The output is delayed by
    /// `latency()` frames. See [Stft] for pre-roll and flushing requirements.
    pub fn process(&mut self, start: i64, block: &mut [[f32; 2]]) -> Result<(), String> {
        let masks = &self.masks;
        let half = self.stft.window() as f64 * 0.5;
        let audition = self.audition_removed;
        let noise = &mut self.noise;
        let denoise = noise.is_some();
        self.stft.process_with_output(
            start,
            block,
            |center| denoise || masks.iter().any(|m| m.overlaps(center, half)),
            |center, bins, out| {
                if let Some(noise) = noise {
                    let [l, r] = bins;
                    noise.apply(center, l, r);
                }
                self.layers.render(masks, center, bins, out, denoise)
            },
            |position, dry, wet| {
                let amount = if denoise {
                    1.
                } else {
                    masks
                        .iter()
                        .map(|m| m.amount(position as f64 + 0.5))
                        .fold(0., f32::max)
                };
                std::array::from_fn(|c| {
                    if audition {
                        dry[c] * amount - wet[c]
                    } else {
                        dry[c] * (1. - amount) + wet[c]
                    }
                })
            },
        )
    }
}

fn smooth(amount: f32) -> f32 {
    let amount = amount.clamp(0., 1.);
    amount * amount * (3. - 2. * amount)
}

#[cfg(test)]
mod tests;
