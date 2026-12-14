use super::*;
use egui::{Align2, FontId, Rect, Sense, pos2, vec2};
use std::num::{NonZeroU16, NonZeroU32};

fn key(ui: &mut Ui, name: &str, k: &mut u8) {
    ui.label(name);
    ui.add(DragValue::new(k).range(0..=127));
    ui.monospace(note(*k));
}
fn port(ui: &mut Ui, ports: &[String], which: &str, selected: &mut String) {
    egui::ComboBox::from_label(which)
        .width(240.)
        .selected_text(if selected.is_empty() {
            "Choose input"
        } else {
            selected.as_str()
        })
        .show_ui(ui, |ui| {
            for p in ports {
                ui.selectable_value(selected, p.clone(), p);
            }
        });
}
impl State {
    pub(super) fn setup(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in [
                (Mode::Manual, "Guided"),
                (Mode::Midi, "MIDI"),
                (Mode::Test, "Test synth"),
            ] {
                ui.selectable_value(&mut self.plan.mode, mode, label);
            }
            ui.separator();
            if self.plan.mode != Mode::Test && ui.button("Scan ports").clicked() {
                self.message = "Reading local ports…".into();
                self.progress = Arc::default();
                self.start(|_| Ok(ResultData::Ports(record::scan())));
            }
            egui::ComboBox::from_id_salt("sampler_rate")
                .selected_text(format!("{} Hz", self.plan.rate))
                .show_ui(ui, |ui| {
                    for rate in [44100, 48000, 88200, 96000] {
                        ui.selectable_value(&mut self.plan.rate, rate, format!("{rate} Hz"));
                    }
                });
            if self.plan.mode != Mode::Test {
                ui.checkbox(&mut self.plan.stereo, "Stereo");
            } else {
                ui.weak("Internal tone generator · no MIDI or audio device required");
            }
        });
        self.ports_ui(ui);
        let p = &mut self.plan;
        ui.horizontal_wrapped(|ui| {
            key(ui, "From", &mut p.low);
            key(ui, "To", &mut p.high);
            ui.add(DragValue::new(&mut p.step).prefix("Step ").range(1..=24))
                .on_hover_text("Semitones between recorded notes");
            ui.label("Velocities");
            ui.add(
                TextEdit::singleline(&mut p.layers)
                    .desired_width(146.)
                    .hint_text("40, 80, 120"),
            );
            ui.checkbox(&mut p.loops, "Find loops");
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(DragValue::new(&mut p.hold).prefix("Hold ").range(0.1..=30.).speed(0.1).suffix(" s"));
            ui.add(DragValue::new(&mut p.tail).prefix("Tail ").range(0.1..=15.).speed(0.1).suffix(" s"));
            ui.add(DragValue::new(&mut p.threshold).prefix("Trigger ").range(-85.0..= -6.).suffix(" dBFS"));
            ui.add(DragValue::new(&mut p.quiet).range(80..=3000).speed(10.).prefix("Silence ").suffix(" ms"));
            let learn = ui.checkbox(&mut self.training, "Learn noise")
                .on_hover_text("Stay quiet for two seconds before the first note. The profile is shared by this input.");
            if learn.changed() && !self.training {
                self.noise = Arc::default();
            }
            if self.training {
                ui.add(egui::Slider::new(&mut p.strength,0.0..=1.).text("Reduction"))
                    .on_hover_text("Applies to future takes. Use original bypasses reduction on a captured note.");
                if !self.noise.is_empty() && ui.button("Relearn").clicked() {
                    self.noise = Arc::default();
                }
            }
        });
        if p.mode == Mode::Manual {
            ui.weak("Play when the note turns green. Release on cue or earlier, then wait for the next note.");
        }
    }
    fn ports_ui(&mut self, ui: &mut Ui) {
        let p = &mut self.plan;
        if p.mode != Mode::Test {
            ui.horizontal_wrapped(|ui| {
                port(
                    ui,
                    &self.ports.audio,
                    if p.stereo { "Left" } else { "Mono" },
                    &mut p.left,
                );
                if p.stereo {
                    port(ui, &self.ports.audio, "Right", &mut p.right);
                }
            });
        }
        if p.mode == Mode::Midi {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_label("MIDI out")
                    .width(280.)
                    .selected_text(if p.midi_name.is_empty() {
                        "Choose destination"
                    } else {
                        &p.midi_name
                    })
                    .show_ui(ui, |ui| {
                        for (id, name) in &self.ports.midi {
                            if ui
                                .selectable_label(id == &p.midi_id, format!("{name} · {id}"))
                                .clicked()
                            {
                                p.midi_id = id.clone();
                                p.midi_name = name.clone();
                            }
                        }
                    });
                ui.add(
                    DragValue::new(&mut p.channel)
                        .prefix("Channel ")
                        .range(1..=16),
                );
            });
        }
    }
    pub(super) fn grid(&mut self, ui: &mut Ui, zones: &[Zone]) {
        let velocities = self.plan.layers().unwrap_or_default();
        let columns = zones.len() / velocities.len().max(1);
        let width = ((ui.available_width() - 70.) / columns.max(1) as f32).clamp(38., 85.);
        egui::ScrollArea::both()
            .id_salt("velocity_layers")
            .max_height(143.)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(3., 3.);
                for row in zones.chunks(columns.max(1)) {
                    ui.horizontal(|ui| {
                        ui.add_sized([53., 30.], egui::Label::new(format!("v{}", row[0].1)));
                        for &zone in row {
                            let sample = self.samples.get(&zone);
                            let color = match sample {
                                Some(s) if s.peak >= 0.9999 => AMBER,
                                Some(_) => TEAL,
                                None => ui.visuals().text_color(),
                            };
                            let b = egui::Button::new(RichText::new(note(zone.0)).color(color))
                                .fill(ui.visuals().faint_bg_color)
                                .stroke(if self.chosen == Some(zone) {
                                    egui::Stroke::new(2., TEAL)
                                } else {
                                    egui::Stroke::NONE
                                });
                            let r = ui.add_sized([width, 31.], b);
                            if r.clicked() {
                                self.player = None;
                                self.chosen = Some(zone);
                            }
                            r.on_hover_text(format!(
                                "MIDI {} · velocity {} · {}",
                                zone.0,
                                zone.1,
                                if sample.is_some() {
                                    "Recorded"
                                } else {
                                    "Missing"
                                }
                            ));
                        }
                    });
                }
            });
    }
    pub(super) fn review(&mut self, ui: &mut Ui) {
        let Some(zone) = self.chosen else { return };
        let Some(s) = self.samples.get_mut(&zone) else {
            let length = (self.plan.hold + self.plan.tail + 0.25) * self.queue_size() as f32;
            ui.weak(format!("At most {length:.1} s of planned takes  ·  {:.1} MiB stereo audio before processing",length*self.plan.rate as f32*8./1048576.));
            return;
        };
        let can_restore = self
            .backup
            .as_ref()
            .is_some_and(|s| (s.take.key, s.take.velocity) == zone);
        let before = (s.markers, s.raw);
        let mut restore = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{} · v{}   {:.1} dBFS",
                note(zone.0),
                zone.1,
                20. * s.peak.max(1e-6).log10()
            ));
            if !Arc::ptr_eq(&s.original, &s.cleaned) {
                ui.checkbox(&mut s.raw, "Use original");
            }
            if self.player.as_ref().is_some_and(|p| !p.empty()) {
                if ui.button("Stop preview").clicked() {
                    self.player = None;
                }
            } else {
                let play = ui.button("Play").clicked();
                let looped = s.markers.sustain.is_some() && ui.button("Audition loop").clicked();
                if play || looped {
                    match s.play(looped) {
                        Ok(player) => self.player = Some(player),
                        Err(e) => self.error = e,
                    }
                }
            }
            super::super::history(ui, &mut s.undo, &mut s.markers);
            if ui.button("Auto markers").clicked() {
                s.markers = Markers {
                    start: s.take.start,
                    end: s.take.end,
                    sustain: s.take.sustain,
                    crossfade: 0,
                };
            }
            restore = can_restore && ui.button("Swap last take").clicked();
        });
        s.wave(ui, &mut self.drag);
        s.markers.edit(ui, s.original.len(), s.take.rate);
        if restore && let Some(previous) = &mut self.backup {
            std::mem::swap(s, previous);
        }
        if restore || before != (s.markers, s.raw) {
            s.dirty = true;
            self.player = None;
        }
    }
    fn queue_size(&self) -> usize {
        self.plan.zones().map_or(0, |v| v.len())
    }
}
impl Markers {
    pub(super) fn clamp(&mut self) {
        self.sustain = self.sustain.and_then(|(a, b)| {
            let (a, b) = (a.max(self.start), b.min(self.end));
            (a + 1 < b).then_some((a, b))
        });
        self.crossfade = self.sustain.map_or(0, |(a, b)| {
            self.crossfade.min(a - self.start).min((b - a) / 2)
        });
    }
    fn edit(&mut self, ui: &mut Ui, length: usize, rate: u32) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Frames");
            ui.add(
                DragValue::new(&mut self.start)
                    .prefix("In ")
                    .range(0..=self.end - 2),
            );
            ui.add(
                DragValue::new(&mut self.end)
                    .prefix("Out ")
                    .range(self.start + 2..=length),
            );
            self.clamp();
            let mut on = self.sustain.is_some();
            if ui.checkbox(&mut on, "Loop").changed() {
                let third = (self.end - self.start) / 3;
                self.sustain = on.then_some((self.start + third, self.end - third));
            }
            if let Some((a, b)) = &mut self.sustain {
                ui.add(
                    DragValue::new(a)
                        .prefix("Start ")
                        .range(self.start..=*b - 2),
                );
                ui.add(DragValue::new(b).prefix("End ").range(*a + 2..=self.end));
                let max = (*a - self.start).min((*b - *a) / 2);
                let mut ms = self.crossfade as f32 * 1000. / rate as f32;
                if ui
                    .add(
                        DragValue::new(&mut ms)
                            .speed(0.1)
                            .range(0.0..=max as f32 * 1000. / rate as f32)
                            .prefix("Blend ")
                            .suffix(" ms"),
                    )
                    .changed()
                {
                    self.crossfade = (ms * rate as f32 / 1000.).round() as usize;
                }
            }
            self.clamp();
        });
    }
}
impl Sample {
    pub(super) fn snapshot(&self) -> (Take, usize) {
        let mut t = self.take.clone();
        t.audio = if self.raw {
            self.original.clone()
        } else {
            self.cleaned.clone()
        };
        t.start = self.markers.start;
        t.end = self.markers.end;
        t.sustain = self.markers.sustain;
        (t, self.markers.crossfade)
    }
    fn play(&self, looped: bool) -> Result<rodio::Player, String> {
        let (t, n) = self.snapshot();
        let t = blend(t, n);
        let mut buffer = Vec::new();
        let mut append = |a, b| {
            buffer.extend(
                t.audio[a..b]
                    .iter()
                    .flat_map(|f: &[f32; 2]| f.iter().map(|x| x * 0.4)),
            )
        };
        if let Some((a, b)) = t.sustain.filter(|_| looped) {
            append(t.start, b);
            for _ in 0..(t.rate as usize * 3 / (b - a)).clamp(2, 512) {
                append(a, b);
            }
            append(b, t.end);
        } else {
            append(t.start, t.end);
        }
        let p = clip_studios::new_shared_audio_player().ok_or("No output device available")?;
        p.append(rodio::buffer::SamplesBuffer::new(
            NonZeroU16::new(2).unwrap(),
            NonZeroU32::new(t.rate).unwrap(),
            buffer,
        ));
        Ok(p)
    }
    fn wave(&mut self, ui: &mut Ui, drag: &mut Option<usize>) {
        let (r, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 135.), Sense::click_and_drag());
        let p = ui.painter_at(r);
        let len = self.original.len();
        let x = |i: usize| r.left() + r.width() * i as f32 / len as f32;
        let rect = |a, b| Rect::from_x_y_ranges(x(a)..=x(b), r.y_range());
        p.rect_filled(r, 4., Color32::from_rgb(19, 24, 32));
        let m = &mut self.markers;
        p.rect_filled(rect(m.start, m.end), 0., Color32::from_rgb(29, 52, 65));
        let mut handles = vec![(m.start, "In"), (m.end, "Out")];
        if let Some((a, b)) = m.sustain {
            p.rect_filled(rect(a, b), 0., TEAL.gamma_multiply(0.2));
            handles.extend([(a, "Loop"), (b, "End")]);
        }
        let peaks = &self.peaks[usize::from(self.raw)];
        let columns = (r.width() as usize).max(1).min(peaks.len());
        for j in 0..columns {
            let chunk = &peaks[j * peaks.len() / columns..(j + 1) * peaks.len() / columns];
            let peak = chunk.iter().copied().fold(0., f32::max);
            let h = (peak / self.peak.max(0.01)).min(1.) * r.height() * 0.32;
            p.vline(
                r.left() + j as f32 * r.width() / columns as f32,
                r.center().y - h..=r.center().y + h,
                (1., if peak >= 0.9999 { AMBER } else { TEAL }),
            );
        }
        for &(v, name) in &handles {
            let px = x(v);
            p.vline(px, r.y_range(), (1., AMBER));
            p.text(
                pos2(
                    px.clamp(r.left() + 18., (r.right() - 18.).max(r.left() + 18.)),
                    r.top() + 3.,
                ),
                Align2::CENTER_TOP,
                name,
                FontId::monospace(12.),
                AMBER,
            );
        }
        if response.drag_started()
            && let Some(pos) = ui.input(|i| i.pointer.press_origin())
        {
            *drag = handles
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (x(a.0) - pos.x).abs().total_cmp(&(x(b.0) - pos.x).abs()))
                .map(|(i, _)| i);
        }
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let value = (((pos.x - r.left()) / r.width()).clamp(0., 1.) * len as f32) as usize;
            match *drag {
                Some(0) => m.start = value.min(m.end - 2),
                Some(1) => m.end = value.max(m.start + 2),
                Some(2) => {
                    if let Some((a, b)) = &mut m.sustain {
                        *a = value.clamp(m.start, *b - 2)
                    }
                }
                Some(3) => {
                    if let Some((a, b)) = &mut m.sustain {
                        *b = value.clamp(*a + 2, m.end)
                    }
                }
                _ => {}
            }
            m.clamp();
        }
    }
}
/// Fade the final loop samples toward the audio immediately before loop entry.
/// Both boundaries and stereo phase are preserved.
pub(super) fn blend(mut take: Take, n: usize) -> Take {
    if let Some((a, b)) = take.sustain
        && n > 0
    {
        let audio = Arc::make_mut(&mut take.audio);
        for j in 0..n {
            let t = (j + 1) as f32 / n as f32;
            let source = audio[a - n + j];
            for (out, input) in audio[b - n + j].iter_mut().zip(source) {
                *out = *out * (1. - t) + input * t;
            }
        }
    }
    take
}
