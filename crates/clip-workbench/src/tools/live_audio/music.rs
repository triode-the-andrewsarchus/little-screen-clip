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
        .button(RichText::new(&s).monospace())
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
        ui.horizontal_wrapped(|ui| {
            ui.heading("Pitch");
            self.reference(ui);
            ui.separator();
            let mut hz = self.reference_hz * 2f32.powf((self.midi - 69.) / 12.);
            ui.label("MIDI");
            if ui
                .add(
                    egui::DragValue::new(&mut self.midi)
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
            let (name, oct, m) =
                little_clip_core::audio::freq_to_note(hz * 440. / self.reference_hz);
            ui.strong(format!(
                "{name}{oct}   {:+.1} cents",
                100. * (m - m.round())
            ));
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.midi >= 12., egui::Button::new("− Oct"))
                .clicked()
            {
                self.midi -= 12.;
            }
            let base = (self.midi.round() as i32 / 12) * 12;
            for i in 0..12 {
                let id = base + i;
                let label = little_clip_core::audio::CHROMATIC_NOTE_NAMES[i as usize];
                if ui
                    .add_enabled(
                        id <= 127,
                        egui::Button::selectable(id == self.midi.round() as i32, label),
                    )
                    .clicked()
                {
                    self.midi = id as f32;
                }
            }
            if ui
                .add_enabled(self.midi <= 115., egui::Button::new("+ Oct"))
                .clicked()
            {
                self.midi += 12.;
            }
        });
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            ui.label("Equal divisions per octave");
            ui.add(egui::DragValue::new(&mut self.division).range(1..=1200));
            ui.label("Interval");
            ui.add(
                egui::DragValue::new(&mut self.steps)
                    .range(-2400..=2400)
                    .suffix(" steps"),
            );
            let oct = self.steps as f32 / self.division as f32;
            let hz = self.reference_hz * 2f32.powf((self.midi - 69.) / 12. + oct);
            if oct.abs() <= 20. {
                ui.monospace(format!(
                    "{:.2} cents   × {:.5}   {hz:.3} Hz",
                    oct * 1200.,
                    2f32.powf(oct)
                ));
            }
        });
        ui.add_space(10.);
        ui.separator();
        ui.add_space(8.);
        self.delays(ui, rate);
    }
    fn delays(&mut self, ui: &mut Ui, rate: u32) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Tempo");
            if ui.button("Tap beat").clicked() {
                self.tap(Instant::now());
            }
            ui.add(
                egui::DragValue::new(&mut self.bpm)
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
                    .range(8000..=384000)
                    .suffix(" Hz"),
            );
            ui.weak("Click any result to copy");
        });
        ui.add_space(8.);
        egui::Grid::new("delays")
            .min_col_width(((ui.available_width() - 96.) / 6.).clamp(60., 190.))
            .striped(true)
            .spacing([16., 5.])
            .show(ui, |ui| {
                for name in [
                    "Note",
                    "Straight · ms",
                    "Dotted · ms",
                    "Triplet · ms",
                    "Frequency · Hz",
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
            ui.heading("Buffer duration");
            ui.add(
                egui::DragValue::new(&mut self.buffer)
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
