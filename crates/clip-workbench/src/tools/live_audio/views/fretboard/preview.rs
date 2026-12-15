//! Plucked strings on the shared desktop output. Signed partials are
//! shared with the plot and can change while the note rings.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
};

#[derive(Default)]
pub(super) struct Preview {
    pub(super) on_click: bool,
    playing: Option<Playing>,
    pub(super) unavailable: bool,
}

struct Playing {
    gains: Arc<[AtomicU32]>,
    selection: Vec<(Position, StringModel)>,
    rig: pickup::Rig,
}

impl Preview {
    pub fn stop(&mut self) {
        // The oscillator fades out when the UI releases its gains.
        self.playing = None;
    }

    pub fn controls(&mut self, ui: &mut Ui, clicked: bool, count: usize) -> bool {
        let label = if count == 1 {
            "Pluck  ·  Space".to_owned()
        } else {
            format!("Pluck {count} strings  ·  Space")
        };
        let pluck = ui
            .button(label)
            .on_hover_text("Shift-click to build a chord. Space plays the selection through the desktop output.")
            .clicked();
        ui.checkbox(&mut self.on_click, "Play on click");
        if let Some(note) = &self.playing {
            if Arc::strong_count(&note.gains) == 1 || ui.button("Stop").clicked() {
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

    pub fn update(
        &mut self,
        trigger: bool,
        board: &Board,
        instrument: &Instrument,
        reference: f32,
        output: &audition::Audition,
    ) {
        self.play(
            trigger,
            board.notes(instrument.neck.layout),
            instrument,
            reference,
            1.,
            output,
        );
    }

    pub fn play(
        &mut self,
        trigger: bool,
        positions: impl Iterator<Item = Position>,
        instrument: &Instrument,
        reference: f32,
        strength: f32,
        output: &audition::Audition,
    ) {
        if !trigger && self.playing.is_none() {
            return;
        }
        let neck = &instrument.neck;
        let mut settings = instrument.pickups.clone();
        settings.force *= strength;
        let rig = &settings;
        let selection: Vec<_> = positions
            .map(|pos| (pos, StringModel::new(neck, pos, reference)))
            .collect();
        if trigger {
            self.stop();
            let rate = output.rate();
            let modes = attack(&selection, rig, || rand::random_range(-1.5..=1.5));
            let gains: Arc<[_]> = modes
                .iter()
                .map(|m| AtomicU32::new(m.level.to_bits()))
                .collect();
            self.unavailable = !output.play(Pluck::new(
                &modes,
                gains.clone(),
                rate,
                selection.len(),
                neck.layout.bass,
            ));
            if self.unavailable {
                return;
            }
            self.playing = Some(Playing {
                gains,
                selection,
                rig: rig.clone(),
            });
        } else if let Some(note) = &mut self.playing {
            if note.selection != selection {
                self.stop();
            } else if note.rig != *rig {
                let modes = selection
                    .iter()
                    .flat_map(|(_, string)| rig.partials(*string));
                for (gain, mode) in note.gains.iter().zip(modes) {
                    gain.store(mode.level.to_bits(), Relaxed);
                }
                note.rig = rig.clone();
            }
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.stop();
    }
}

// Draw once per physical string. Keep all of its modes in the same tuning
// while the note rings, even if the pickup mix changes during playback.
fn attack(
    selection: &[(Position, StringModel)],
    rig: &pickup::Rig,
    mut cents: impl FnMut() -> f32,
) -> Vec<Mode> {
    let mut modes = Vec::new();
    for (_, string) in selection {
        let ratio = 2f32.powf(cents() / 1200.);
        modes.extend(rig.partials(*string).map(|mut mode| {
            mode.hz *= ratio;
            mode
        }));
    }
    modes
}

struct Partial {
    index: usize,
    phase: (f32, f32),
    step: (f32, f32),
    level: f32,
    angle: f32,
    decay: f32,
    glide: f32,
}
pub(super) struct Pluck {
    waves: Vec<Partial>,
    gains: Arc<[AtomicU32]>,
    rate: u32,
    remaining: u32,
    release: u32,
    tail: u32,
    mix: f32,
    glide: f32,
    energy_loss: f32,
    transient: f32,
    transient_loss: f32,
}

impl Pluck {
    fn new(modes: &[Mode], gains: Arc<[AtomicU32]>, rate: u32, strings: usize, bass: bool) -> Self {
        let waves = modes
            .iter()
            .enumerate()
            .filter(|(_, m)| m.hz * (1. + m.glide) < rate as f32 * 0.49)
            .map(|(index, m)| Partial {
                index,
                phase: m.phase.sin_cos(),
                step: (0., 1.),
                angle: std::f32::consts::TAU * m.hz / rate as f32,
                decay: (-m.decay / rate as f32).exp(),
                glide: m.glide,
                level: 0.,
            })
            .collect();
        // Leave room for the longer sustain of the bass. The final fade
        // is separate from the short release on stop or a new attack.
        let slowest = modes.iter().map(|m| m.decay).fold(1.7, f32::min);
        let seconds = (5. / slowest).clamp(3., 10.);
        let mut pluck = Self {
            waves,
            gains,
            rate,
            remaining: (rate as f32 * seconds) as u32,
            tail: rate / 4,
            release: (rate / 200).max(1),
            mix: 0.12 / (strings as f32).sqrt(),
            glide: 1.,
            // Dry guitar attacks have a short excess of energy over the
            // ringing modes. Apply it once to the mix, before limiting.
            transient: if bass { 0. } else { 0.07 },
            transient_loss: (-1. / (0.040 * rate as f32)).exp(),
            energy_loss: (-2. * slowest * 128. / rate as f32).exp(),
        };
        pluck.retune();
        pluck
    }

    // Update pitch at control rate without resetting oscillator phase.
    // Average excess tension falls with the energy of the ringing string.
    fn retune(&mut self) {
        for part in &mut self.waves {
            let (sin, cos) = (part.angle * (1. + part.glide * self.glide)).sin_cos();
            part.step = (sin * part.decay, cos * part.decay);
        }
        self.glide *= self.energy_loss;
    }
}

impl Iterator for Pluck {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.remaining.is_multiple_of(128) && self.glide > 0.0001 {
            self.retune();
        }
        if Arc::strong_count(&self.gains) == 1 {
            self.release = self.release.checked_sub(1)?;
        }
        self.remaining = self.remaining.checked_sub(1)?;
        let mut sample = 0.;
        let smooth = 1. / (self.rate as f32 * 0.001);
        for part in &mut self.waves {
            let gain = &self.gains[part.index];
            part.level += (f32::from_bits(gain.load(Relaxed)) - part.level) * smooth;
            let (s, c) = part.phase;
            let (ds, dc) = part.step;
            sample += s * part.level;
            part.phase = (s * dc + c * ds, c * dc - s * ds);
        }
        if self.transient > 1e-6 {
            sample *= 1. + self.transient;
            self.transient *= self.transient_loss;
        }
        let fade = self.remaining.min(self.tail) as f32 / self.tail as f32;
        let release = self.release as f32 / (self.rate / 200).max(1) as f32;
        Some((sample * self.mix).clamp(-0.85, 0.85) * fade * release)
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

// Exercise the actual dry preview path for offline comparisons, keeping
// the random tuning offset fixed between renders and out of the metrics.
#[cfg(test)]
pub(super) fn reference_note(instrument: &Instrument, pos: Position) -> Vec<f32> {
    let selection = [(pos, StringModel::new(&instrument.neck, pos, 440.))];
    let modes = attack(&selection, &instrument.pickups, || 0.);
    let gains: Arc<[_]> = modes
        .iter()
        .map(|m| AtomicU32::new(m.level.to_bits()))
        .collect();
    Pluck::new(&modes, gains.clone(), 48000, 1, instrument.neck.layout.bass)
        .take(48000 * 3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32) -> Mode {
        Mode {
            hz,
            phase: 0.,
            level: 1.,
            decay: 1.7,
            glide: 0.,
        }
    }

    #[test]
    fn pluck_tracks_pitch_damps_and_stops_at_silence() {
        let gains: Arc<[_]> = Arc::from([AtomicU32::new(1f32.to_bits())]);
        let audio: Vec<_> = Pluck::new(&[sine(440.)], gains.clone(), 48000, 1, false).collect();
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
        let modes: Vec<_> = (1..=48).map(|n| sine(n as f32 * 1000.)).collect();
        let mut pluck = Pluck::new(&modes, gains.clone(), 32000, 1, false);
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

    #[test]
    fn course_members_share_a_fret_but_detune_independently() {
        for (bass, count, partners) in [(false, 12, 2), (true, 8, 2), (true, 12, 3)] {
            let layout = Layout { bass, count };
            let neck = Neck::new(layout);
            let mut board = Board::default();
            let pick = |wire, fret| Position { wire, fret };
            board.select(pick(1, 4), false, layout);
            board.select(pick(partners, 3), true, layout);
            let selected: Vec<_> = board
                .notes(layout)
                .map(|p| (p, StringModel::new(&neck, p, 440.)))
                .collect();
            assert_eq!(selected.len(), partners * 2);
            let rig = pickup::Rig::default();
            let mut draws = 0;
            let modes = attack(&selected, &rig, || {
                draws += 1;
                if draws % 2 == 1 { 1.5 } else { -1.5 }
            });
            assert_eq!(draws, selected.len());
            let mut it = modes.iter();
            for (i, (pos, string)) in selected.iter().enumerate() {
                assert_eq!(pos.fret, if i < partners { 3 } else { 4 });
                for reference in rig.partials(*string) {
                    let actual = it.next().unwrap();
                    let cents = 1200. * (actual.hz / reference.hz).log2();
                    let expected = if i % 2 == 0 { 1.5 } else { -1.5 };
                    assert!((cents - expected).abs() < 0.001);
                }
            }
            assert!(it.next().is_none());
            board.link_courses = false;
            board.select(pick(1, 4), false, layout);
            assert_eq!(board.notes(layout).count(), 1);
        }
    }
}
