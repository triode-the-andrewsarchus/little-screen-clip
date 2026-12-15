//! One plucked string on the shared desktop output. Signed partials are
//! shared with the plot and can change while the note rings.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

#[derive(Default)]
pub(super) struct Preview {
    on_click: bool,
    playing: Option<Playing>,
    unavailable: bool,
}

struct Playing {
    player: rodio::Player,
    gains: Arc<[AtomicU32]>,
    selection: (Layout, Position, f32),
}

impl Preview {
    pub fn stop(&mut self) {
        if let Some(note) = self.playing.take() {
            // The oscillator fades out when the UI releases its gains.
            note.player.detach();
        }
    }

    pub fn controls(&mut self, ui: &mut Ui, clicked: bool) -> bool {
        let pluck = ui
            .button("Pluck")
            .on_hover_text("Play the selected string through the desktop output")
            .clicked();
        ui.checkbox(&mut self.on_click, "Play on click");
        if let Some(note) = &self.playing {
            if note.player.empty() || ui.button("Stop").clicked() {
                self.stop();
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(80));
            }
        }
        if self.unavailable {
            ui.colored_label(ui.visuals().error_fg_color, "No audio output");
        }
        pluck || clicked && self.on_click
    }

    pub fn update(&mut self, trigger: bool, selection: (Layout, Position, f32), levels: &[f32]) {
        if trigger
            || self
                .playing
                .as_ref()
                .is_some_and(|p| p.selection != selection)
        {
            self.stop();
        }
        if trigger && !levels.is_empty() {
            let Some(player) = clip_studios::new_shared_audio_player() else {
                self.unavailable = true;
                return;
            };
            self.unavailable = false;
            let gains: Arc<[_]> = levels.iter().map(|g| AtomicU32::new(g.to_bits())).collect();
            let rate = clip_studios::shared_output_sample_rate().unwrap_or(48000);
            player.append(Pluck::new(selection.2, gains.clone(), rate));
            self.playing = Some(Playing {
                player,
                gains,
                selection,
            });
        } else if let Some(note) = &self.playing {
            for (gain, level) in note.gains.iter().zip(levels) {
                gain.store(level.to_bits(), Relaxed);
            }
        }
    }
}

struct Partial {
    phase: (f32, f32),
    step: (f32, f32),
    level: f32,
}
struct Pluck {
    waves: Vec<Partial>,
    gains: Arc<[AtomicU32]>,
    rate: u32,
    remaining: u32,
    fade: u32,
}

impl Pluck {
    fn new(hz: f32, gains: Arc<[AtomicU32]>, rate: u32) -> Self {
        let waves = (1..=gains.len().min((rate as f32 * 0.49 / hz) as usize))
            .map(|n| {
                let freq = n as f32 * hz;
                let (sin, cos) = (std::f32::consts::TAU * freq / rate as f32).sin_cos();
                // Embed damping in the rotation so upper harmonics fade first.
                let decay = (-(1.25 + freq * 0.001) / rate as f32).exp();
                Partial {
                    phase: (0., 1.),
                    step: (sin * decay, cos * decay),
                    level: 0.,
                }
            })
            .collect();
        Self {
            waves,
            gains,
            rate,
            remaining: rate * 3,
            fade: (rate / 200).max(1),
        }
    }
}

impl Iterator for Pluck {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if Arc::strong_count(&self.gains) == 1 {
            self.remaining = self.remaining.min(self.fade);
        }
        self.remaining = self.remaining.checked_sub(1)?;
        let mut sample = 0.;
        let smooth = 1. / (self.rate as f32 * 0.001);
        for (part, gain) in self.waves.iter_mut().zip(self.gains.iter()) {
            part.level += (f32::from_bits(gain.load(Relaxed)) - part.level) * smooth;
            let (s, c) = part.phase;
            let (ds, dc) = part.step;
            sample += s * part.level;
            part.phase = (s * dc + c * ds, c * dc - s * ds);
        }
        let fade = self.remaining.min(self.fade) as f32 / self.fade as f32;
        Some((sample * 0.12).clamp(-0.85, 0.85) * fade)
    }
}

impl rodio::Source for Pluck {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        rodio::ChannelCount::MIN
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        rodio::SampleRate::new(self.rate).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pluck_tracks_pitch_damps_and_stops_at_silence() {
        let gains: Arc<[_]> = Arc::from([AtomicU32::new(1f32.to_bits())]);
        let audio: Vec<_> = Pluck::new(440., gains.clone(), 48000).collect();
        assert_eq!(audio.len(), 144000);
        let crossings = audio[..48000]
            .windows(2)
            .filter(|s| s[0] <= 0. && s[1] > 0.)
            .count();
        assert!(crossings.abs_diff(440) <= 1);
        let peak = |buf: &[f32]| buf.iter().map(|v| v.abs()).fold(0f32, f32::max);
        assert!(peak(&audio[..4800]) > 0.10);
        assert!(peak(&audio[96000..]) < 0.01);
        assert_eq!(audio[0], 0.);
        assert_eq!(audio.last(), Some(&0.));
    }

    #[test]
    fn ring_out_responds_to_controls_and_releases_on_replacement() {
        let gains: Arc<[_]> = (0..48).map(|_| AtomicU32::new(1f32.to_bits())).collect();
        let mut pluck = Pluck::new(1000., gains.clone(), 32000);
        assert_eq!(pluck.waves.len(), 15);
        let attack: Vec<_> = pluck.by_ref().take(500).collect();
        assert!(attack.iter().all(|x| x.abs() <= 0.85));
        assert!(attack.iter().any(|x| x.abs() > 0.01));
        for g in gains.iter() {
            g.store(0, Relaxed);
        }
        assert!(pluck.by_ref().skip(700).take(200).all(|x| x.abs() < 1e-6));
        drop(gains);
        assert_eq!(pluck.count(), 160);
    }
}
