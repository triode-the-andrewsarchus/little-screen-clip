use super::{Band, MAX_BANDS, Scene};
use crate::arrangement::fx::monitor::Traces;
use clip_timeline::equalizer::fit;
use egui::Ui;
use little_clip_core::{
    BackgroundJobs,
    jobs::task::{AsyncSlot, Task},
};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Match {
    reference: Option<Snapshot>,
    job: Option<AsyncSlot<(), Vec<Band>>>,
    pub draft: Option<Vec<Band>>,
    pub points: Vec<(f32, f32)>,
    pub mix: f32,
    error: Option<String>,
}
struct Snapshot {
    rate: u32,
    power: Vec<f32>,
}
impl Snapshot {
    fn save(v: &Traces, i: usize) -> Option<Self> {
        let src = v.power.get(i)?;
        if v.rate == 0 || src.len() < 2 || !src.iter().any(|&p| p > 1e-10) {
            return None;
        }
        Some(Self {
            rate: v.rate,
            power: src.clone(),
        })
    }
    fn db(&self, hz: f32) -> f32 {
        let center = hz * 2. * (self.power.len() - 1) as f32 / self.rate as f32;
        let width = (center * 0.12).max(1.);
        let start = ((center - width).ceil() as usize)
            .max(1)
            .min(self.power.len() - 1);
        let end = ((center + width).ceil() as usize).clamp(start + 1, self.power.len());
        let mean = self.power[start..end].iter().sum::<f32>() / (end - start) as f32;
        10. * mean.max(1e-12).log10()
    }
    fn difference(&self, current: &Self) -> Vec<(f32, f32)> {
        let lo = (self.rate.max(current.rate) as f32 * 2. / self.power.len() as f32).max(30.);
        let hi = 20000f32.min(self.rate.min(current.rate) as f32 * 0.475);
        if lo >= hi {
            return vec![];
        }
        let octaves = (hi / lo).log2();
        let mut v = vec![];
        for i in 0..96 {
            let hz = lo * 2f32.powf(octaves * i as f32 / 95.);
            let target = self.db(hz);
            let source = current.db(hz);
            if target.min(source) > -92. {
                v.push((hz, target - source));
            }
        }
        // Loudness alone should not become an EQ correction.
        let mean = v.iter().map(|p| p.1).sum::<f32>() / v.len().max(1) as f32;
        for (_, db) in &mut v {
            *db = (*db - mean).clamp(-12., 12.);
        }
        v
    }
}

impl Match {
    pub fn cancel(&mut self) {
        self.job = None;
        self.draft = None;
        self.points.clear();
        self.error = None;
    }
    pub fn start(&mut self, rate: u32, points: Vec<(f32, f32)>, count: usize) {
        self.cancel();
        let capacity = (MAX_BANDS - count).min(8);
        if capacity == 0 || points.is_empty() {
            self.error = Some("No space for bands or no shared signal".into());
            return;
        }
        self.points = points;
        self.mix = 1.;
        let v = self.points.clone();
        let job = Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(4),
            move |_| fit::fit(rate, &v, capacity),
        );
        self.job = Some(AsyncSlot::new((), job));
    }
    pub fn menu(&mut self, ui: &mut Ui, scene: Scene<'_>, live: &Traces) {
        ui.menu_button("Match", |ui| {
            ui.label("Reference spectrum");
            for (i, label) in ["Capture output", "Capture key"].into_iter().enumerate() {
                let slot = i + 1;
                let signal = live.power[slot].iter().any(|&x| x > 1e-10);
                if ui
                    .add_enabled(signal, egui::Button::new(label))
                    .on_disabled_hover_text("Play or freeze a signal first")
                    .clicked()
                {
                    self.reference = Snapshot::save(live, slot);
                    ui.close();
                }
            }
            if let Some(reference) = &self.reference {
                let current = Snapshot::save(live, 1);
                if ui
                    .add_enabled(
                        current.is_some(),
                        egui::Button::new("Match output to reference"),
                    )
                    .clicked()
                    && let Some(output) = current
                {
                    let points = reference.difference(&output);
                    let count = match &scene.rack.entries[scene.slot].unit {
                        clip_timeline::effects::Unit::Equalizer(q) => q.bands.len(),
                        _ => 0,
                    };
                    self.start(scene.project.rate, points, count);
                    ui.close();
                }
                if ui.small_button("Clear reference").clicked() {
                    self.reference = None;
                    ui.close();
                }
            } else {
                ui.small(
                    "Keep a reference here, then switch inserts and play the material to correct.",
                );
            }
        });
    }

    pub fn controls(&mut self, ui: &mut Ui, count: usize) -> Option<Vec<Band>> {
        if let Some((_, result)) = AsyncSlot::take_ready(&mut self.job) {
            match result {
                Ok(bands) if !bands.is_empty() => self.draft = Some(bands),
                Ok(_) => self.error = Some("No significant correction".into()),
                Err(_) => self.error = Some("Couldn’t fit the correction".into()),
            }
        }
        if self.job.is_none() && self.draft.is_none() && self.error.is_none() {
            return None;
        }
        let mut accepted = None;
        ui.horizontal_wrapped(|ui| {
            if let Some(msg) = &self.error {
                ui.label(msg);
            }
            if self.job.is_some() {
                ui.spinner();
                ui.label("Fitting bands…");
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            }
            if let Some(result) = &self.draft {
                ui.add(egui::Slider::new(&mut self.mix, 0.0..=1.).text("Amount"));
                let add = egui::Button::new(format!("Add {} bands", result.len()));
                if ui
                    .add_enabled(count + result.len() <= MAX_BANDS && self.mix > 0., add)
                    .clicked()
                {
                    accepted = Some(
                        result
                            .iter()
                            .map(|band| Band {
                                gain_db: band.gain_db * self.mix,
                                ..*band
                            })
                            .collect(),
                    );
                }
            }
            if ui.button("Discard").clicked() || accepted.is_some() {
                self.cancel();
            }
        });
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_ignores_silence_and_plain_level_offsets_and_clamps_tonal_changes() {
        let mut a = Snapshot {
            rate: 48000,
            power: vec![0.25; 2049],
        };
        let b = Snapshot {
            rate: 44100,
            power: vec![0.5; 2049],
        };
        assert!(a.difference(&b).iter().all(|p| p.1.abs() < 1e-4));
        a.power[10..60].fill(1e-8);
        let changes = a.difference(&b);
        assert!(changes.iter().any(|p| p.1 == -12.));
        a.power.fill(0.);
        assert!(a.difference(&b).is_empty());
    }
}
