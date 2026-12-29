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
    /// Draw the controls and return the selected zero-based frame.
    pub fn show(&mut self, ui: &mut egui::Ui, frames: usize, fps: f32) -> usize {
        if frames < 2 {
            self.frame = 0;
            self.playing = false;
            return 0;
        }
        let fps = fps.clamp(0.01, 1000.);
        let dt = ui.input(|i| i.stable_dt.min(0.25));
        self.advance(frames, f64::from(dt * fps));
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if self.playing { "Pause" } else { "Play" })
                .clicked()
            {
                self.playing = !self.playing;
                if self.playing && self.frame == frames - 1 {
                    self.frame = 0;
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
                self.frame as f32 / fps
            ));
            ui.checkbox(&mut self.looping, "Loop");
            ui.add(
                egui::DragValue::new(&mut self.speed)
                    .range(0.1..=4.)
                    .speed(0.05)
                    .suffix("×"),
            );
        });
        if self.playing {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f32(
                    (1. / (fps * self.speed)).clamp(0.008, 0.1),
                ));
        }
        self.frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
