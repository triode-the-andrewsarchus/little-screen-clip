use super::*;
pub struct Music {
    pub reference_hz: f32,
    midi: f32,
    steps: i32,
    division: i32,
    bpm: f32,
    taps: VecDeque<Instant>,
    custom_rate: u32,
    buffer: u32,
}
impl Default for Music {
    fn default() -> Self {
        Self {
            reference_hz: 440.,
            midi: 69.,
            steps: 7,
            division: 12,
            bpm: 120.,
            taps: Default::default(),
            custom_rate: 0,
            buffer: 128,
        }
    }
}
fn copy(ui: &mut Ui, s: String) {
    if ui
        .add(egui::Button::new(RichText::new(&s).monospace()).frame(false))
        .on_hover_text("Copy value")
        .clicked()
    {
        ui.ctx().copy_text(s);
    }
}
impl Music {
    pub fn reference(&mut self, ui: &mut Ui) {
        ui.label("A4");
        let r = ui.add(
            egui::DragValue::new(&mut self.reference_hz)
                .min_size(number_size(ui, "488.888 Hz"))
                .range(390.0..=490.)
                .suffix(" Hz")
                .speed(0.1),
        );
        if r.double_clicked() {
            self.reference_hz = 440.;
        }
    }
    fn tap(&mut self, now: Instant) {
        if self
            .taps
            .back()
            .is_some_and(|last| now.duration_since(*last).as_secs_f32() > 3.)
        {
            self.taps.clear();
        }
        self.taps.push_back(now);
        if self.taps.len() > 8 {
            self.taps.pop_front();
        }
        if let Some(first) = self.taps.front()
            && self.taps.len() > 1
        {
            self.bpm = (60. * (self.taps.len() - 1) as f32
                / now.duration_since(*first).as_secs_f32())
            .clamp(20., 400.);
        }
    }
    pub fn show(&mut self, ui: &mut Ui, rate: u32) {
        if ui.available_width() < 1040. {
            self.pitch(ui);
            ui.separator();
            self.delays(ui, rate);
        } else {
            let width = (ui.available_width() * 0.345).clamp(350., 500.);
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(width);
                    self.pitch(ui);
                });
                ui.separator();
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    self.delays(ui, rate);
                });
            });
        }
    }
    fn pitch(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Pitch").strong().size(20.));
            self.reference(ui);
            if ui
                .add_enabled(self.midi >= 12., egui::Button::new("− Oct"))
                .clicked()
            {
                self.midi -= 12.;
            }
            if ui
                .add_enabled(self.midi <= 115., egui::Button::new("+ Oct"))
                .clicked()
            {
                self.midi += 12.;
            }
        });
        self.keyboard(ui);
        ui.horizontal_wrapped(|ui| {
            let mut hz = self.reference_hz * 2f32.powf((self.midi - 69.) / 12.);
            ui.label("MIDI");
            if ui
                .add(
                    egui::DragValue::new(&mut self.midi)
                        .min_size(number_size(ui, "888.88"))
                        .range(0.0..=127.)
                        .speed(0.1)
                        .fixed_decimals(2),
                )
                .changed()
            {
                hz = self.reference_hz * 2f32.powf((self.midi - 69.) / 12.);
            }
            if ui
                .add(
                    egui::DragValue::new(&mut hz)
                        .min_size(number_size(ui, "88888.888 Hz"))
                        .range(
                            self.reference_hz * 2f32.powf(-69. / 12.)
                                ..=self.reference_hz * 2f32.powf(58. / 12.),
                        )
                        .suffix(" Hz")
                        .speed(0.1)
                        .fixed_decimals(3),
                )
                .changed()
            {
                self.midi = (69. + 12. * (hz / self.reference_hz).log2()).clamp(0., 127.);
            }
        });
        ui.add_space(12.);
        ui.separator();
        ui.label(RichText::new("Interval").strong().size(18.));
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            ui.label("Equal divisions per octave");
            ui.add(
                egui::DragValue::new(&mut self.division)
                    .min_size(number_size(ui, "8888"))
                    .range(1..=1200),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Distance");
            ui.add(
                egui::DragValue::new(&mut self.steps)
                    .min_size(number_size(ui, "−8888 steps"))
                    .range(-2400..=2400)
                    .suffix(" steps"),
            );
        });
        if self.division == 12 {
            ui.horizontal_wrapped(|ui| {
                for (steps, title) in [
                    (3, "Minor 3rd"),
                    (4, "Major 3rd"),
                    (5, "4th"),
                    (7, "5th"),
                    (12, "Octave"),
                ] {
                    ui.selectable_value(&mut self.steps, steps, title);
                }
            });
        }
        let oct = self.steps as f32 / self.division as f32;
        if oct.abs() <= 20. {
            let hz = self.reference_hz * 2f32.powf((self.midi - 69.) / 12. + oct);
            ui.horizontal_wrapped(|ui| {
                ui.label("Result");
                copy(ui, format!("{hz:.3}"));
                ui.label("Hz");
            });
            ui.monospace(format!(
                "{:.2} cents    × {:.5}",
                oct * 1200.,
                2f32.powf(oct)
            ));
        } else {
            ui.label("Interval exceeds 20 octaves");
        }
    }
    fn keyboard(&mut self, ui: &mut Ui) {
        let selected = self.midi.round() as u8;
        let low = selected / 12 * 12;
        let keyboard = crate::tools::keyboard::Piano::new(low, low.saturating_add(11).min(127));
        if let Some(key) = keyboard.draw(ui, 112., |k| {
            (k == selected).then_some(Color32::from_rgb(78, 216, 186))
        }) {
            self.midi = key as f32;
        }
        ui.label(format!(
            "{}    {:+.1} cents",
            crate::tools::keyboard::note(self.midi.round() as u8),
            100. * (self.midi - self.midi.round())
        ));
    }
    fn delays(&mut self, ui: &mut Ui, rate: u32) {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Tempo").strong().size(20.));
            if ui.button("Tap beat").clicked() {
                self.tap(Instant::now());
            }
            ui.add(
                egui::DragValue::new(&mut self.bpm)
                    .min_size(number_size(ui, "888.88 BPM"))
                    .range(20.0..=400.)
                    .speed(0.1)
                    .fixed_decimals(2)
                    .suffix(" BPM"),
            );
            if ui.button("½").clicked() {
                self.bpm = (self.bpm / 2.).max(20.);
            }
            if ui.button("×2").clicked() {
                self.bpm = (self.bpm * 2.).min(400.);
            }
            if self.custom_rate == 0 {
                self.custom_rate = rate;
            }
            ui.add(
                egui::DragValue::new(&mut self.custom_rate)
                    .min_size(number_size(ui, "888888 Hz"))
                    .range(8000..=384000)
                    .suffix(" Hz"),
            );
            ui.label("Click to copy");
        });
        ui.add_space(8.);
        egui::Grid::new("delays")
            .min_col_width(((ui.available_width() - 85.) / 6.).clamp(60., 190.))
            .striped(true)
            .spacing([10., 4.])
            .show(ui, |ui| {
                for name in [
                    "Note",
                    "Straight · ms",
                    "Dotted · ms",
                    "Triplet · ms",
                    "Rate · Hz",
                    "Samples",
                ] {
                    ui.strong(name);
                }
                ui.end_row();
                for div in [1, 2, 4, 8, 16, 32, 64] {
                    let secs = 240. / (self.bpm * div as f32);
                    ui.label(format!("1/{div}"));
                    for factor in [1000., 1500., 2000. / 3.] {
                        copy(ui, format!("{:.3}", secs * factor));
                    }
                    copy(ui, format!("{:.4}", 1. / secs));
                    copy(ui, format!("{:.0}", secs * self.custom_rate as f32));
                    ui.end_row();
                }
            });
        ui.add_space(12.);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Buffer");
            ui.add(
                egui::DragValue::new(&mut self.buffer)
                    .min_size(number_size(ui, "888888 samples"))
                    .range(1..=131072)
                    .suffix(" samples"),
            );
            for frames in [64, 128, 256, 512, 1024] {
                ui.selectable_value(&mut self.buffer, frames, frames.to_string());
            }
            copy(
                ui,
                format!(
                    "{:.3}",
                    self.buffer as f32 * 1000. / self.custom_rate as f32
                ),
            );
            ui.weak("ms per buffer");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tap_tempo_averages_recent_beats_and_resets_after_pause() {
        let mut music = Music::default();
        let start = Instant::now();
        for offset in [0, 480, 1020, 1500] {
            music.tap(start + Duration::from_millis(offset));
        }
        assert!((music.bpm - 120.).abs() < 1e-4);
        music.tap(start + Duration::from_secs(6));
        music.tap(start + Duration::from_millis(6750));
        assert!((music.bpm - 80.).abs() < 1e-4);
    }
}
