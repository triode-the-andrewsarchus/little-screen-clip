//! The same controlled stroke through a resting kit, independent of the
//! performance in progress. Compare levels before normalizing for listening.
use super::*;
use crate::BackgroundJobs;
use little_clip_core::jobs::task::Task;
use rodio::buffer::SamplesBuffer;
use std::sync::atomic::AtomicBool;
use surface::construction::Plates;

const MS: usize = RATE as usize / 1000;
const BLOCK: usize = 10 * MS;
const BLOCKS: usize = 80;

struct Ring {
    label: &'static str,
    id: usize,
    level: f32,
    envelope: [f32; BLOCKS],
    pitch: Option<f32>,
    audio: SamplesBuffer,
}

fn rms(values: &[f32]) -> f32 {
    (values.iter().map(|v| v * v).sum::<f32>() / values.len() as f32).sqrt()
}

fn measure(
    kit: Kit,
    play: Play,
    plates: Plates,
    cancel: &AtomicBool,
) -> Result<Vec<Ring>, &'static str> {
    let tracks =
        sound::coupled_strike(kit, plates, play, BLOCKS * BLOCK, cancel).ok_or("Cancelled")?;
    let source = rms(&tracks[play.selected][..80 * MS]);
    if source < 1e-7 {
        return Err(if play.bypass_mics {
            "No signal from the struck instrument. Check the strike strength."
        } else {
            "No signal at the striking mic. Check its level and polarity."
        });
    }
    let mut plan = meter::Plan::new(meter::Transform {
        size: 16384,
        window: SpectrumWindow::Hann,
    });
    let mut rings = Vec::new();
    for (id, mut wave) in tracks.into_iter().enumerate() {
        if id == play.selected || !kit.has(id) || percussion(id) != play.percussion {
            continue;
        }
        let peak = wave.iter().map(|x| x.abs()).fold(0., f32::max);
        let level = db(rms(&wave[110 * MS..390 * MS]) / source);
        let envelope = std::array::from_fn(|i| db(rms(&wave[i * BLOCK..(i + 1) * BLOCK]) / source));
        let pitch = if level > -96. {
            let window = wave[80 * MS..80 * MS + plan.settings.size]
                .iter()
                .map(|v| [v / peak; 2])
                .collect();
            let bins = plan.measure(&window, 1);
            spectrum::strongest_peak(&bins, RATE / plan.settings.size as f32).map(|(hz, _)| hz)
        } else {
            None
        };
        // End the solo gently even on long-lived modes.
        for (i, x) in wave.iter_mut().rev().take(BLOCK).enumerate() {
            *x *= i as f32 / BLOCK as f32;
        }
        let audio = reference::audition(&wave, peak);
        rings.push(Ring {
            label: kit.label(id),
            id,
            level,
            envelope,
            pitch,
            audio,
        });
    }
    Ok(rings)
}

#[derive(Default)]
pub(super) struct Check {
    pub(super) visible: bool,
    input: Option<Box<(Kit, Play, Plates)>>,
    ready_at: f64,
    job: Option<Task<Result<Vec<Ring>, &'static str>>>,
    current: Vec<Ring>,
    held: Option<(usize, bool, [f32; N])>,
    player: Option<(usize, rodio::Player)>,
    error: Option<String>,
}

// Ring check hears the close pair and its early arrivals, or raw voices.
// Keep all mechanical receivers, including reflected pressure, in the key.
fn same_probe(
    (old, prior, plates): &(Kit, Play, Plates),
    k: &Kit,
    play: &Play,
    next: &Plates,
) -> bool {
    Trial::new(old, prior) == Trial::new(k, play)
        && play.percussion == prior.percussion
        && old.present == k.present
        && old.coupling == k.coupling
        && placement::Bounds::new(old) == placement::Bounds::new(k)
        && !old.space.coupling_changed(&k.space)
        && k.bank(play.percussion).all(|i| {
            let mut p = old.pieces[i];
            if play.bypass_mics {
                p = p.with_mics(&k.pieces[i]);
            }
            p == k.pieces[i]
                && old.positions.0[i] == k.positions.0[i]
                && old.placement.stands[i] == k.placement.stands[i]
                && prior.grips[i] == play.grips[i]
                && plates.serial(i) == next.serial(i)
        })
}

impl Check {
    pub(super) fn cancel(&mut self) {
        self.input = None;
        self.job = None;
        self.player = None;
        self.current.clear();
        self.error = None;
    }

    fn update(&mut self, ui: &Ui, kit: Kit, play: Play, plates: Plates) {
        let now = ui.input(|i| i.time);
        if !self
            .input
            .as_deref()
            .is_some_and(|old| same_probe(old, &kit, &play, &plates))
        {
            if self
                .held
                .is_some_and(|(source, raw, _)| source != play.selected || raw != play.bypass_mics)
            {
                self.held = None;
            }
            self.cancel();
            self.input = Some(Box::new((kit, play, plates.clone())));
            self.ready_at = now + 0.14;
        }
        if !self.current.is_empty() || self.error.is_some() {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(25));
        if let Some(job) = &self.job {
            if let Some(result) = job.poll() {
                self.job = None;
                match result {
                    Ok(Ok(rows)) => self.current = rows,
                    Ok(Err(message)) => self.error = Some(message.into()),
                    Err(err) => self.error = Some(err.to_string()),
                }
            }
        } else if now >= self.ready_at {
            self.job = Some(Task::start_unbounded(
                BackgroundJobs::global(),
                move |cancel| measure(kit, play, plates, cancel),
            ));
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, kit: Kit, play: Play, plates: Plates) {
        let top = ui.cursor().top();
        self.update(ui, kit, play, plates);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} strike", kit.label(play.selected)));
            ui.weak(if play.bypass_mics {
                "Raw instruments"
            } else {
                "Direct mics · no bleed"
            });
            if self.held.is_none() {
                if ui
                    .add_enabled(!self.current.is_empty(), egui::Button::new("Hold levels"))
                    .on_hover_text("Remember these levels while adjusting the kit")
                    .clicked()
                {
                    let mut levels = [-120.; N];
                    for ring in &self.current {
                        levels[ring.id] = ring.level;
                    }
                    self.held = Some((play.selected, play.bypass_mics, levels));
                }
            } else if ui.button("Clear comparison").clicked() {
                self.held = None;
            }
        });
        if let Some(message) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, message);
        }
        if self.current.is_empty() {
            if self.error.is_none() {
                ui.weak("Checking one hit from rest…");
            }
            return;
        }
        if self.player.as_ref().is_some_and(|(_, p)| p.empty()) {
            self.player = None;
        }
        if self.player.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        }
        ui.weak(if kit.coupling == 0. {
            "Sympathy is off. Raise it below to excite the other pieces."
        } else {
            "0–800 ms · Click a row to hear it alone, level matched."
        });
        let remaining = (height - (ui.cursor().top() - top)).max(32.);
        self.rows(ui, remaining);
    }

    fn rows(&mut self, ui: &mut Ui, remaining: f32) {
        let held = |ring: &Ring| self.held.map(|(_, _, levels)| levels[ring.id]);
        let audible =
            |ring: &&Ring| ring.level > -96. || held(ring).is_some_and(|level| level > -96.);
        let count = self.current.iter().filter(audible).count();
        let quiet = self.current.len() - count;
        let footer = if quiet == 0 { 0. } else { 28. };
        let space = (remaining - footer).max(30.);
        let row_height =
            (space / count.max(1) as f32 - ui.spacing().item_spacing.y).clamp(29., 100.);
        egui::ScrollArea::vertical()
            .id_salt("ring-check")
            .auto_shrink([false, true])
            .max_height(space)
            .show(ui, |ui| {
                for ring in self.current.iter().filter(audible) {
                    let playing = self.player.as_ref().is_some_and(|(id, _)| *id == ring.id);
                    if ring.row(ui, row_height, held(ring), playing) {
                        self.player = None;
                        if !playing {
                            let Some(player) = clip_studios::new_shared_audio_player() else {
                                self.error = Some("No desktop audio output".into());
                                return;
                            };
                            player.append(ring.audio.clone());
                            self.player = Some((ring.id, player));
                        }
                    }
                }
            });
        if quiet > 0 {
            let names = self
                .current
                .iter()
                .filter(|r| !audible(r))
                .map(|r| r.label)
                .collect::<Vec<_>>();
            ui.weak(format!("{quiet} below −96 dB"))
                .on_hover_text(names.join(" · "));
        }
    }
}

impl Ring {
    fn row(&self, ui: &mut Ui, h: f32, held: Option<f32>, playing: bool) -> bool {
        let active = self.level > -96.;
        let (rect, res) = ui.allocate_exact_size(
            vec2(ui.available_width(), h),
            if active {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let p = ui.painter_at(rect);
        let color = trace_color(ui, if playing { GOLD } else { AQUA });
        let text = if active {
            ui.visuals().text_color()
        } else {
            ui.visuals().weak_text_color()
        };
        p.rect_filled(
            rect,
            4.,
            if active && res.hovered() {
                ui.visuals().widgets.hovered.bg_fill
            } else {
                ui.visuals().faint_bg_color
            },
        );
        let label = |x, align, s: String, ink| {
            p.text(
                pos2(x, rect.center().y),
                align,
                s,
                egui::FontId::proportional(14.),
                ink,
            )
        };
        label(
            rect.left() + 8.,
            egui::Align2::LEFT_CENTER,
            self.label.into(),
            if playing { color } else { text },
        );
        if playing {
            p.rect_filled(
                egui::Rect::from_center_size(
                    pos2(rect.left() + 81., rect.center().y),
                    vec2(8., 8.),
                ),
                1.,
                color,
            );
        }
        let right = rect.right() - 9.;
        let end = right - if held.is_some() { 75. } else { 0. };
        label(
            end,
            egui::Align2::RIGHT_CENTER,
            if active {
                format!("{:.1} dB", self.level)
            } else {
                "—".into()
            },
            text,
        );
        if let Some(prev) = held {
            let change = match (prev > -96., active) {
                (true, true) => format!("{:+.1}", self.level - prev),
                (true, false) => "Quiet".into(),
                (false, true) => "New".into(),
                _ => "—".into(),
            };
            label(
                right,
                egui::Align2::RIGHT_CENTER,
                change,
                trace_color(ui, GOLD),
            );
        }
        if let Some(hz) = self.pitch {
            label(
                end - 78.,
                egui::Align2::RIGHT_CENTER,
                format!("{hz:.0} Hz"),
                ui.visuals().weak_text_color(),
            );
        }
        let start = rect.left() + 94.;
        let step = (end - 158. - start).max(1.) / BLOCKS as f32;
        let bottom = rect.bottom() - 5.;
        for (i, v) in self.envelope.iter().enumerate() {
            let x = start + step * i as f32;
            let y = egui::remap_clamp(*v, -96.0..=0., bottom..=rect.top() + 5.);
            if y < bottom {
                let stroke = if (11..39).contains(&i) {
                    color
                } else {
                    color.gamma_multiply(0.6)
                };
                p.vline(x, y..=bottom, (step * 0.8, stroke));
            }
        }
        res.on_hover_cursor(if active { egui::CursorIcon::PointingHand } else {egui::CursorIcon::Default}).on_hover_text("Relative to the struck drum’s first 80 ms. The highlighted 110–390 ms determines the level. Gold shows the change in dB since Hold. — means below −96 dB.").clicked() && active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitoring_changes_do_not_restart_a_controlled_strike_or_change_its_result() {
        let plates = Plates::default();
        let k = Kit::default();
        let p = Play::default();
        let original = (k, p, plates.clone());
        let mut next = k;
        let mut play = p;
        play.bpm += 20.;
        play.groove = sound::Pattern::Shuffle;
        play.looping = true;
        play.protect_output = false;
        play.solo = 4;
        next.bleed = 0.88;
        next.space.spacing += 0.3;
        next.space.treatment.modes = false;
        next.channels[KICK].trim += 2.;
        next.pieces[TIMP].move_top(74.);
        let same = |kit: &Kit, play: &Play| same_probe(&original, kit, play, &plates);
        assert!(same(&next, &play));
        let a = measure(k, p, plates.clone(), &AtomicBool::new(false)).unwrap();
        let b = measure(next, play, plates.clone(), &AtomicBool::new(false)).unwrap();
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.envelope, b.envelope);
        }
        assert!(Trial::new(&k, &p) == Trial::new(&next, &play));
        assert!(!same(
            &next,
            &Play {
                strength: 0.2,
                ..play
            }
        ));
        next.placement.stands[SNARE].height = Some(0.8);
        assert!(Trial::new(&k, &p) != Trial::new(&next, &play));
        assert!(!same(&next, &play));
        next = k;
        next.pieces[KICK].move_top(57.);
        assert!(!same(&next, &play));
        play.bypass_mics = true;
        let raw = (k, play, plates.clone());
        assert!(same_probe(&raw, &next, &play, &plates));
        next.space.treatment.reflected_coupling = true;
        assert!(!same_probe(&raw, &next, &play, &plates));
        next = k;
        next.pieces[SNARE].offsets[0][1] = 32;
        assert!(!same_probe(&raw, &next, &play, &plates));
    }

    #[test]
    fn raw_receivers_and_tuning_trials_work_with_silent_capsules() {
        let mut kit = Kit::default();
        let mut play = Play {
            selected: KICK,
            bypass_mics: true,
            ..Play::default()
        };
        let cancel = AtomicBool::new(false);
        let trial = sound::trial_strike(&kit, play, None);
        let reference = measure(kit, play, Plates::default(), &cancel).unwrap();
        for piece in &mut kit.pieces {
            piece.level = 0.;
            piece.bottom = 0.;
        }
        assert_eq!(trial, sound::trial_strike(&kit, play, None));
        assert!(trial.iter().any(|v| v.abs() > 0.001));
        let raw = measure(kit, play, Plates::default(), &cancel).unwrap();
        assert!(raw.iter().any(|r| r.level > -90.));
        for (a, b) in raw.iter().zip(reference) {
            assert_eq!(a.envelope, b.envelope);
        }
        play.bypass_mics = false;
        assert!(measure(kit, play, Plates::default(), &cancel).is_err());
        assert!(
            sound::trial_strike(&kit, play, None)
                .iter()
                .all(|v| *v == 0.)
        );
    }

    #[test]
    fn the_probe_keeps_bleed_and_the_running_pattern_out_of_the_receivers() {
        let mut kit = Kit {
            coupling: 0.,
            bleed: 1.,
            room: 1.,
            ..Kit::default()
        };
        let play = Play {
            selected: KICK,
            looping: true,
            ..Play::default()
        };
        let cancel = AtomicBool::new(false);
        let silent = measure(kit, play, Plates::default(), &cancel).unwrap();
        assert_eq!(silent.len(), TIMP - 1);
        assert!(silent.iter().all(|r| r.level < -96. && r.pitch.is_none()));
        kit.coupling = 0.38;
        let rings = measure(kit, play, Plates::default(), &cancel).unwrap();
        let floor = rings.iter().find(|r| r.id == 4).unwrap();
        assert!((-85. ..-15.).contains(&floor.level));
        assert!(floor.pitch.is_some());
        assert!(
            floor
                .audio
                .clone()
                .all(|sample| sample.is_finite() && sample.abs() <= 0.251)
        );
        assert!(measure(kit, play, Plates::default(), &AtomicBool::new(true)).is_err());
    }
}
