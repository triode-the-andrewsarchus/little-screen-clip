use super::{Ink, Listen, Studio, Track};
use clip_timeline::{
    Id,
    spectral::{RoomTone, noise::Profile},
};
use egui::{Button, DragValue, RichText, Ui};
use little_clip_core::{
    BackgroundJobs,
    jobs::task::{AsyncSlot, Task},
};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Panel {
    pub open: bool,
    learning: Option<AsyncSlot<(Id, u64), Result<Profile, String>>>,
}

impl Studio {
    pub(super) fn poll_noise(&mut self, ui: &Ui, t: &Track) {
        let job = &mut self.spectrum.reduction.learning;
        if job.is_none() {
            return;
        }
        if self.doc.editing() {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            return;
        }
        let Some(((track, revision), result)) = AsyncSlot::take_ready(job) else {
            ui.ctx().request_repaint_after(Duration::from_millis(40));
            return;
        };
        if track != t.id || revision != self.doc.id() {
            self.warning =
                Some("Audio changed during learning. Select the room tone again.".into());
            return;
        }
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(profile) => {
                let settings = t
                    .spectral
                    .noise
                    .as_ref()
                    .map(|n| n.settings)
                    .unwrap_or_default();
                self.modify_track(t.id, |t| {
                    t.spectral.noise = Some(RoomTone {
                        profile: profile.into(),
                        settings,
                        enabled: true,
                    })
                });
                self.status = "Noise profile ready. Select another passage to compare.".into();
            }
            Err(e) => self.warning = Some(e),
        }
    }

    pub(super) fn noise_tools(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        let range = self
            .spectrum
            .current(t)
            .map(|e| (e.start, e.end))
            .or(self.selection);
        let job = &mut self.spectrum.reduction.learning;
        if job.is_some() {
            ui.spinner();
            if ui.button("Cancel learning").clicked() {
                *job = None;
            }
        } else {
            let title = range.map_or("Learn noise".into(), |(a, b)| {
                format!("Learn from {:.2} s", (b - a).min(20.))
            });
            if ui.add_enabled(range.is_some(),Button::new(title))
                .on_hover_text("Learn all frequencies within the selected time. Uses up to 20 seconds of source audio.").clicked()
                && let Some((a,b))=range {
                let session=self.doc.snapshot();
                let id=t.id;
                let task=Task::start(BackgroundJobs::global(),Duration::from_secs(90),move |cancel|{
                    let engine=Box::<super::super::bridge::audacity::Engine>::default();
                    session.learn_noise(id,a..b,Some(engine),cancel)
                });
                *job=Some(AsyncSlot::new((id,self.doc.id()),task));
                ui.ctx().request_repaint();
            }
        }
        let Some(noise) = &t.spectral.noise else {
            ui.label("Select room tone with no speech or instruments.");
            ui.small("The time span sets the reference. Reduction applies across this track.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(!noise.enabled, "Bypass").clicked() {
                self.modify_track(t.id, |t| {
                    if let Some(n) = &mut t.spectral.noise {
                        n.enabled = !n.enabled;
                    }
                });
            }
            if ui.button("Forget").clicked() {
                self.modify_track(t.id, |t| t.spectral.noise = None);
            }
        });
        let mut s = noise.settings;
        ui.separator();
        egui::Grid::new("noise controls")
            .num_columns(2)
            .spacing([4., 3.])
            .show(ui, |ui| {
                ui.small("Reduce");
                ui.add(
                    DragValue::new(&mut s.reduction_db)
                        .range(0.0..=48.)
                        .speed(0.1)
                        .suffix(" dB"),
                );
                ui.end_row();
                ui.small("Sensitivity");
                ui.add(
                    DragValue::new(&mut s.sensitivity)
                        .range(0.0..=24.)
                        .speed(0.1)
                        .suffix(" dB"),
                );
                ui.end_row();
                ui.small("Smoothing");
                ui.add(
                    DragValue::new(&mut s.smoothing)
                        .range(0..=12)
                        .speed(0.1)
                        .suffix(" bins"),
                );
                ui.end_row();
            });
        if s != noise.settings {
            self.modify_track(t.id, |t| {
                if let Some(n) = &mut t.spectral.noise {
                    n.settings = s;
                }
            });
        }
        ui.separator();
        ui.label(RichText::new("Listen").small().color(ink.soft));
        ui.add_enabled_ui(!self.live.recording(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (mode, label) in [
                    (Listen::Raw, "Before"),
                    (Listen::Clean, "After"),
                    (Listen::Noise, "Noise only"),
                ] {
                    if ui.button(label).clicked() {
                        self.listen_mask(mode);
                    }
                }
                if self.audition.is_some() && ui.button("Stop").clicked() {
                    self.audition = None;
                }
            });
        });
        ui.small("Check that Noise only contains no wanted audio.");
    }
}
