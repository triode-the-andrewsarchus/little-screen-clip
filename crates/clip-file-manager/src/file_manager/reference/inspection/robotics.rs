//! A single log-time cursor drives both inspectors. All payloads are decoded
//! on the preview worker. Moving the cursor only switches retained samples.
mod sensor;
use super::{Rect, Report, Ui, pos2};
use clip_file_formats::inspection::robotics::{Recording, Topic};
use sensor::Panel;
use std::{
    sync::{Arc, Weak},
    time::Duration,
};

#[derive(Default)]
pub(super) struct State {
    source: Weak<Recording>,
    clock: Clock,
    query: String,
    primary: Panel,
    compare: Option<Panel>,
}

#[derive(Default)]
struct Clock {
    time: u64,
    playing: bool,
    rate: f64,
}

impl Clock {
    fn seek(&mut self, time: u64) {
        self.time = time;
        self.playing = false;
    }

    fn controls(&mut self, ui: &mut Ui, r: &Recording, topic: &Topic) {
        let [start, end] = r.interval;
        if start == end {
            return;
        }
        if self.playing {
            let elapsed = ui.input(|i| i.stable_dt) as f64;
            self.time = self
                .time
                .saturating_add((elapsed * self.rate * 1e9) as u64)
                .min(end);
            self.playing = self.time < end;
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .clicked()
            {
                if self.time >= end {
                    self.time = start;
                }
                self.playing = !self.playing;
                ui.ctx().request_repaint();
            }
            self.step(ui, topic);
            egui::ComboBox::from_id_salt("playback speed")
                .width(60.)
                .selected_text(format!("{}×", self.rate))
                .show_ui(ui, |ui| {
                    for speed in [0.25, 0.5, 1., 2., 4.] {
                        ui.selectable_value(&mut self.rate, speed, format!("{speed}×"));
                    }
                });
            ui.monospace(format!(
                "{:.4} / {:.4} s",
                r.seconds(self.time),
                r.seconds(end)
            ))
            .on_hover_text(format!("Log time {} ns", self.time));
        });
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = ui.available_width();
            let mut offset = self.time - start;
            let slider = egui::Slider::new(&mut offset, 0..=(end - start))
                .show_value(false)
                .smart_aim(false);
            if ui.add(slider).changed() {
                self.seek(start.saturating_add(offset).min(end));
            }
        });
    }

    fn step(&mut self, ui: &mut Ui, topic: &Topic) {
        let samples = &topic.samples;
        let before = samples.partition_point(|s| s.time < self.time);
        let after = samples.partition_point(|s| s.time <= self.time);
        if ui
            .add_enabled(before > 0, egui::Button::new("Previous"))
            .on_hover_text("Previous retained event on the first topic")
            .clicked()
        {
            self.seek(samples[before - 1].time);
        }
        if ui
            .add_enabled(after < samples.len(), egui::Button::new("Next"))
            .on_hover_text("Next retained event on the first topic")
            .clicked()
        {
            self.seek(samples[after].time);
        }
    }
}

impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, doc: &Report, r: &Arc<Recording>) {
        ui.strong(&doc.summary);
        if r.topics.is_empty() {
            ui.weak("No recorded topics");
            return;
        }
        if !self.source.ptr_eq(&Arc::downgrade(r)) {
            let time = r.topics[r.primary]
                .samples
                .first()
                .map_or(r.interval[0], |s| s.time);
            *self = Self {
                source: Arc::downgrade(r),
                primary: Panel::new(r.primary),
                clock: Clock {
                    time,
                    rate: 1.,
                    playing: false,
                },
                ..Self::default()
            };
        }
        self.clock.controls(ui, r, &r.topics[self.primary.index]);
        let (sidebar, area) = super::panes(ui);
        if !area.is_positive() {
            return;
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(sidebar), |ui| {
            ui.set_clip_rect(ui.clip_rect().intersect(sidebar));
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Filter topics or types")
                    .desired_width(ui.available_width()),
            );
            let search = self.query.trim().to_lowercase();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (i, t) in r.topics.iter().enumerate() {
                        if search.is_empty()
                            || t.name.to_lowercase().contains(&search)
                            || t.schema.to_lowercase().contains(&search)
                        {
                            ui.push_id(i, |ui| self.topic(ui, i, t));
                        }
                    }
                });
        });
        if let Some(other) = &mut self.compare {
            let (a, b) = if area.width() >= 650. || area.height() < 390. {
                area.split_left_right_at_fraction(0.5)
            } else {
                area.split_top_bottom_at_fraction(0.5)
            };
            self.primary.show(ui, a, r, &mut self.clock);
            other.show(ui, b, r, &mut self.clock);
        } else {
            self.primary.show(ui, area, r, &mut self.clock);
        }
    }

    fn topic(&mut self, ui: &mut Ui, index: usize, t: &Topic) {
        let selected = index == self.primary.index;
        let pinned = self.compare.as_ref().is_some_and(|p| p.index == index);
        if ui.selectable_label(selected, &t.name).clicked() && !selected {
            if pinned {
                self.compare = Some(std::mem::take(&mut self.primary));
            }
            self.primary = Panel::new(index);
        }
        ui.small(&t.schema);
        ui.horizontal_wrapped(|ui| {
            ui.weak(format!("{} · {:.1} Hz", t.count, t.frequency()));
            if !selected
                && ui
                    .small_button(if pinned { "Remove" } else { "Compare" })
                    .on_hover_text("Show a second topic at the same log time")
                    .clicked()
            {
                self.compare = (!pinned).then(|| Panel::new(index));
            }
        });
        ui.separator();
    }
}

#[test]
fn paired_views_follow_one_clock_and_reset_for_another_recording() {
    let context = egui::Context::default();
    let mut state = State::default();
    let camera = super::fixture("rover.mcap");
    let battery = super::fixture("rover.bag");
    let paint = |state: &mut State, doc: &Report, w: f32| {
        let super::Visual::Recording(r) = &doc.visual else {
            panic!()
        };
        context
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, 650.))),
                    ..Default::default()
                },
                |ui| state.show(ui, doc, r),
            )
            .drop_without_applying_deltas();
    };
    paint(&mut state, &camera, 1100.);
    let start = state.clock.time;
    state.compare = Some(Panel::new(2));
    state.clock.seek(start + 650_000_000);
    for width in [1040., 640., 410.] {
        paint(&mut state, &camera, width);
        assert_eq!(state.clock.time, start + 650_000_000);
    }
    state.compare = Some(Panel::new(1));
    paint(&mut state, &camera, 740.);
    paint(&mut state, &battery, 720.);
    assert!(state.compare.is_none());
    assert_eq!(state.clock.time, 100_000_000_000);
}
