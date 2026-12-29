//! Frame-based controls for decoded sequences and pose animation.
pub struct Transport {
    pub frame: usize,
    pub playing: bool,
    pub looping: bool,
    pub speed: f32,
    remainder: f64,
}
impl Default for Transport {
    fn default() -> Self {
        Self {
            frame: 0,
            playing: false,
            looping: true,
            speed: 1.,
            remainder: 0.,
        }
    }
}
impl Transport {
    fn advance(&mut self, frames: usize, elapsed: f64) {
        self.frame = self.frame.min(frames - 1);
        if !self.playing {
            return;
        }
        let frames_elapsed = elapsed * f64::from(self.speed) + self.remainder;
        self.remainder = frames_elapsed.fract();
        let next = self.frame.saturating_add(frames_elapsed as usize);
        if next >= frames && !self.looping {
            self.playing = false;
            self.frame = frames - 1;
        } else {
            self.frame = next % frames;
        }
    }
    fn advance_timed(&mut self, stamps: &[f64], dt: f64) {
        let count = stamps.len() - 1;
        self.frame = self.frame.min(count - 1);
        if !self.playing || dt <= 0. {
            return;
        }
        let length = stamps[count] - stamps[0];
        let elapsed = stamps[self.frame] - stamps[0] + self.remainder + dt * f64::from(self.speed);
        if !self.looping && elapsed >= length {
            self.frame = count - 1;
            self.playing = false;
            self.remainder = 0.;
            return;
        }
        let time = stamps[0] + elapsed.rem_euclid(length);
        self.frame = stamps[..count]
            .partition_point(|&t| t <= time)
            .saturating_sub(1);
        self.remainder = time - stamps[self.frame];
    }

    /// Draw the controls and return the selected zero-based frame.
    pub fn show(&mut self, ui: &mut egui::Ui, frames: usize, fps: f32) -> usize {
        self.show_buffered(ui, frames, fps, false)
    }

    /// Keep controls live while waiting for decoded frames, without advancing the clock.
    pub fn show_buffered(
        &mut self,
        ui: &mut egui::Ui,
        frames: usize,
        fps: f32,
        buffering: bool,
    ) -> usize {
        self.show_timed(ui, frames, fps, buffering, &[])
    }

    /// Pass a validated table of presentation times in seconds, including the final end.
    /// A constant-rate source can omit the table.
    pub fn show_timed(
        &mut self,
        ui: &mut egui::Ui,
        frames: usize,
        fps: f32,
        buffering: bool,
        timestamps: &[f64],
    ) -> usize {
        if frames < 2 {
            self.frame = 0;
            self.playing = false;
            return 0;
        }
        let fps = fps.clamp(0.01, 1000.);
        let dt = ui.input(|i| i.stable_dt.min(0.25));
        let dt = if buffering { 0. } else { dt };
        let timed = timestamps.len() == frames + 1 && timestamps[frames] > timestamps[0];
        if timed {
            self.advance_timed(timestamps, f64::from(dt));
        } else {
            self.advance(frames, f64::from(dt * fps));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .clicked()
            {
                self.playing = !self.playing;
                if self.playing && self.frame == frames - 1 {
                    self.frame = 0;
                    self.remainder = 0.;
                }
            }
            if ui
                .add(egui::Slider::new(&mut self.frame, 0..=frames - 1).show_value(false))
                .changed()
            {
                self.playing = false;
                self.remainder = 0.;
            }
            ui.label(format!(
                "{} / {}   {:.2} s",
                self.frame + 1,
                frames,
                if timed {
                    timestamps[self.frame] - timestamps[0]
                } else {
                    self.frame as f64 / f64::from(fps)
                }
            ));
            ui.checkbox(&mut self.looping, "Loop");
            ui.add(
                egui::DragValue::new(&mut self.speed)
                    .range(0.1..=4.)
                    .speed(0.05)
                    .suffix("×"),
            );
        });
        if self.playing && !buffering {
            let delay = if timed {
                (timestamps[self.frame + 1] - timestamps[self.frame] - self.remainder) as f32
            } else {
                1. / fps
            };
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f32(
                    (delay / self.speed).clamp(0.008, 0.1),
                ));
        }
        self.frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_frame_times_survive_buffering_wrap_and_stop() {
        let times = [0., 0.125, 0.625, 0.75];
        let mut t = Transport {
            playing: true,
            ..Default::default()
        };
        t.advance_timed(&times, 0.25);
        assert_eq!(t.frame, 1);
        t.advance_timed(&times, 0.);
        t.advance_timed(&times, 0.375);
        assert_eq!(t.frame, 2);
        t.advance_timed(&times, 0.125);
        assert_eq!(t.frame, 0);
        t.looping = false;
        t.advance_timed(&times, 1.);
        assert!(!t.playing);
        assert_eq!(t.frame, 2);
    }

    #[test]
    fn buffering_preserves_play_intent_without_advancing() {
        let mut transport = Transport {
            frame: 5,
            playing: true,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let output = ctx.run_ui(Default::default(), |ui| {
            assert_eq!(transport.show_buffered(ui, 10, 120., true), 5);
        });
        assert!(transport.playing);
        assert!(
            output.shapes.iter().any(
                |s| matches!(&s.shape, egui::Shape::Text(text) if text.galley.text()=="Pause")
            )
        );
        output.drop_without_applying_deltas();
    }

    #[test]
    fn fractional_frames_loop_and_stop_at_last_frame() {
        let mut t = Transport {
            playing: true,
            speed: 0.5,
            ..Default::default()
        };
        t.advance(4, 7.);
        assert_eq!(t.frame, 3);
        t.advance(4, 1.);
        assert_eq!(t.frame, 0);
        t.looping = false;
        t.advance(4, 12.);
        assert_eq!(t.frame, 3);
        assert!(!t.playing);
    }
}
