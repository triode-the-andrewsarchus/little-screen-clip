//! One-shot balancing uses audio frames, not the UI's peak meter. The window
//! is measured after the manual faders but before adaptive matching or master.
use super::*;
pub(super) const SECONDS: u32 = 3;
pub(super) type ResultDb = Result<f32, &'static str>;

pub(super) struct Measurement {
    pub start: Instant,
    remaining: u32,
    window: u32,
    samples: u32,
    sum: [f64; 2],
    squares: [f64; 2],
    energy: [f64; 2],
    accepted: u32,
    dropped: u32,
}
impl Measurement {
    pub fn new(start: Instant, rate: u32, dropped: u32) -> Self {
        Self {
            start,
            remaining: rate * SECONDS,
            window: rate / 50,
            samples: 0,
            sum: [0.; 2],
            squares: [0.; 2],
            energy: [0.; 2],
            accepted: 0,
            dropped,
        }
    }
    pub fn push(&mut self, frame: [f32; 2], dropped: u32) -> Option<ResultDb> {
        if dropped != self.dropped {
            return Some(Err("Audio dropped. Retry the measurement."));
        }
        for (i, x) in frame.into_iter().enumerate() {
            let x = f64::from(x);
            self.sum[i] += x;
            self.squares[i] += x * x;
        }
        self.samples += 1;
        self.remaining -= 1;
        if self.samples == self.window {
            self.accumulate();
        }
        (self.remaining == 0).then(|| self.difference())
    }
    fn accumulate(&mut self) {
        let n = self.samples as f64;
        // Reject DC offsets and compare exactly the same 20 ms on each side.
        let power: [f64; 2] =
            std::array::from_fn(|i| self.squares[i] / n - (self.sum[i] / n).powi(2));
        if power.iter().all(|p| p.is_finite() && *p > 1e-6) {
            for (total, p) in self.energy.iter_mut().zip(power) {
                *total += p;
            }
            self.accepted += 1;
        }
        self.samples = 0;
        self.sum = [0.; 2];
        self.squares = [0.; 2];
    }
    fn difference(&self) -> ResultDb {
        if self.accepted < 15 {
            return Err("Need more signal on both mics. Play or speak into both and retry.");
        }
        let delta = (10. * (self.energy[0] / self.energy[1]).log10()) as f32;
        if delta.abs() > 30. {
            return Err("Mics differ by over 30 dB. Check their inputs and preamp levels.");
        }
        Ok(delta)
    }
}
#[derive(Default)]
pub(super) enum Pass {
    #[default]
    Idle,
    Listening(Instant),
    Matched {
        before: [f32; 2],
        after: [f32; 2],
        adaptive: bool,
    },
    Failed(&'static str),
}
impl Pass {
    pub fn listening(&self) -> bool {
        matches!(self, Self::Listening(_))
    }
    pub fn apply(&mut self, start: Instant, result: ResultDb, signal: &mut Signal) {
        if !matches!(self,Self::Listening(token) if *token==start) {
            return;
        }
        let delta = match result {
            Ok(value) => value,
            Err(error) => {
                *self = Self::Failed(error);
                return;
            }
        };
        let before = signal.mic;
        let mut after = before;
        let loud = usize::from(delta < 0.);
        // Never raise the noise floor or the loop gain to make up for a
        // missing input. Leave both controls intact if a limit would bind.
        after[loud] -= delta.abs();
        if after[loud] < -60. {
            *self = Self::Failed("Matching would exceed the fader range. Check the input levels.");
            return;
        }
        *self = Self::Matched {
            before,
            after,
            adaptive: signal.matching,
        };
        signal.matching = false;
        signal.mic = after;
    }
    fn undo(&mut self, signal: &mut Signal) {
        if let Self::Matched {
            before, adaptive, ..
        } = *self
        {
            signal.mic = before;
            signal.matching = adaptive;
            *self = Self::Idle;
        }
    }
}
impl State {
    pub(super) fn can_adjust_mics(&self) -> bool {
        !self.calibration.listening()
    }
    pub(super) fn listen_button(&mut self, ui: &mut Ui) {
        if self.calibration.listening() {
            return;
        }
        let enabled = self.started
            && self.setup.stereo_mics()
            && self.controls.feedback_hz.load(Relaxed) == 0;
        let action = ui.add_enabled(enabled,egui::Button::new("Match once · 3 s"))
            .on_hover_text("Feed both microphones the same sound. Match their RMS levels by lowering the louder mic, then keep the faders fixed for all views.")
            .on_disabled_hover_text("Start with both microphones assigned to measure them.");
        if action.clicked() {
            let start = Instant::now();
            self.calibration = Pass::Listening(start);
            self.command(Command::Measure(Some(start)));
        }
        if let Pass::Matched { after, .. } = self.calibration {
            if self.signal.mic != after || self.signal.matching {
                self.calibration = Pass::Idle;
            } else if ui.button("Undo match").clicked() {
                self.calibration.undo(&mut self.signal);
            }
        }
    }
    pub(super) fn mic_status(&mut self, ui: &mut Ui) {
        let hz = self.controls.feedback_hz.load(Relaxed);
        if hz != 0 {
            self.signal.monitor = false;
            if self.calibration.listening() {
                self.command(Command::Measure(None));
                self.calibration = Pass::Idle;
            }
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    format!("Monitor muted · Possible mic feedback near {hz} Hz"),
                );
                ui.label("Lower the level or use headphones.");
                if ui
                    .button("Reset guard")
                    .on_hover_text("Monitoring stays off until you enable it again.")
                    .clicked()
                {
                    self.signal.publish(&self.controls);
                    self.controls
                        .feedback_hz
                        .store(0, std::sync::atomic::Ordering::Release);
                }
            });
        }
        match self.calibration {
            Pass::Listening(start) => {
                ui.horizontal(|ui| {
                    ui.label("Play or speak into both mics");
                    ui.add(
                        egui::ProgressBar::new(
                            (start.elapsed().as_secs_f32() / SECONDS as f32).min(1.),
                        )
                        .desired_width(160.)
                        .text("Listening…"),
                    );
                    if ui.button("Cancel").clicked() {
                        self.command(Command::Measure(None));
                        self.calibration = Pass::Idle;
                    }
                });
            }
            Pass::Failed(message) => {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, message);
                    if ui.button("Dismiss").clicked() {
                        self.calibration = Pass::Idle;
                    }
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn measure(levels: [f32; 2]) -> ResultDb {
        let rate = 48000;
        let mut pass = Measurement::new(Instant::now(), rate, 0);
        for i in 0..rate * SECONDS {
            let t = i as f32 / rate as f32;
            let sample = if i < rate / 2 {
                0.
            } else {
                (t * std::f32::consts::TAU * 320.).sin()
            };
            if let Some(result) =
                pass.push([levels[0] * sample + 0.02, levels[1] * sample - 0.01], 0)
            {
                assert_eq!(i + 1, rate * SECONDS);
                return result;
            }
        }
        panic!("measurement failed to finish");
    }
    #[test]
    fn measurement_ignores_dc_and_quiet_gaps_and_uses_shared_reversible_gains() {
        for (levels, expected) in [([0.4, 0.1], [-16.0412, -3.]), ([0.2, 0.4], [-4., -9.0206])] {
            let start = Instant::now();
            let mut pass = Pass::Listening(start);
            let mut signal = Signal {
                mic: [-4., -3.],
                matching: true,
                ..Default::default()
            };
            pass.apply(start, measure(levels), &mut signal);
            assert!(!signal.matching);
            for (db, want) in signal.mic.into_iter().zip(expected) {
                assert!((db - want).abs() < 0.001);
            }
            pass.undo(&mut signal);
            assert!(signal.matching);
            assert_eq!(signal.mic, [-4., -3.]);
        }
    }
    #[test]
    fn bad_or_cancelled_pass_leaves_both_faders_and_adaptive_mode_untouched() {
        for pair in [[0., 0.], [0., 0.2], [0.5, 0.003]] {
            assert!(measure(pair).is_err());
        }
        let start = Instant::now();
        let mut measurement = Measurement::new(start, 44100, 4);
        assert!(measurement.push([0.1; 2], 5).unwrap().is_err());
        let mut signal = Signal {
            mic: [-55., -3.],
            matching: true,
            ..Default::default()
        };
        let mut pass = Pass::Listening(start);
        pass.apply(start, Ok(6.), &mut signal);
        assert!(matches!(pass, Pass::Failed(_)));
        pass.apply(start, Ok(-6.), &mut signal);
        assert_eq!(signal.mic, [-55., -3.]);
        assert!(signal.matching);
    }

    #[test]
    fn rig_pass_carries_into_stereo_view_and_feedback_reset_leaves_monitor_off() {
        use egui_kittest::kittest::Queryable;
        use engine::mix::Fader;
        let mut rig = State::default();
        rig.setup.ports = LABELS.map(|name| format!("Interface:{name}"));
        rig.started = true;
        let mut h = egui_kittest::Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([1160., 550.])
            .build_ui_state(|ui, (state, index)| state.show(ui, *index), (rig, 0));
        h.get_by_label("Match once · 3 s").click();
        h.run();
        h.get_by_label("Cancel").click();
        h.run();
        assert!(!h.state().0.calibration.listening());
        h.get_by_label("Match once · 3 s").click();
        h.run();
        let (rig, index) = h.state_mut();
        let Pass::Listening(token) = rig.calibration else {
            panic!("No listening pass")
        };
        rig.calibration.apply(token, Ok(-6.0206), &mut rig.signal);
        *index = 3;
        h.run();
        let gains = engine::mix::Mix::from(&h.state().0.signal);
        assert_eq!(gains[Fader::Mic1], 1.);
        assert!((gains[Fader::Mic2] - 0.5).abs() < 1e-5);
        let (rig, index) = h.state_mut();
        rig.signal.monitor = true;
        rig.controls.feedback_hz.store(935, Relaxed);
        *index = 0;
        h.run();
        h.get_by_label("Undo match").click();
        h.run();
        assert_eq!(h.state().0.signal.mic, [0.; 2]);
        h.get_by_label("Reset guard").click();
        h.run();
        assert!(!h.state().0.signal.monitor);
        assert_eq!(h.state().0.controls.feedback_hz.load(Relaxed), 0);
    }
}
