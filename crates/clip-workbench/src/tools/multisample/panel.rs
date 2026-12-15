//! The input and recording plan stay in place during a take. The right pane
//! follows the current note, from setup through capture to editing and export.
use super::*;

impl Plan {
    pub(super) fn missing_input(&self) -> Option<&'static str> {
        if self.mode == Mode::Test {
            None
        } else if self.left.trim().is_empty() || (self.stereo && self.right.trim().is_empty()) {
            Some("Scan ports and choose an audio input.")
        } else if self.mode == Mode::Midi && self.midi_id.is_empty() {
            Some("Choose the MIDI output connected to the instrument.")
        } else {
            None
        }
    }

    fn range_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (title, key) in [("From", &mut self.low), ("to", &mut self.high)] {
                ui.label(title);
                ui.add(
                    DragValue::new(key)
                        .min_size(number_size(ui, "888"))
                        .range(0..=127),
                )
                .on_hover_text("MIDI note number");
                ui.monospace(note(*key));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Every");
            ui.add(
                DragValue::new(&mut self.step)
                    .min_size(number_size(ui, "88"))
                    .range(1..=24),
            );
            ui.label(if self.step == 1 {
                "semitone"
            } else {
                "semitones"
            });
        });
        ui.horizontal(|ui| {
            ui.label("Velocities");
            ui.add(
                TextEdit::singleline(&mut self.layers)
                    .desired_width(ui.available_width())
                    .hint_text("40, 80, 120"),
            )
            .on_hover_text("One layer per velocity, from 1 to 127. Separate values with commas.");
        });
        ui.horizontal(|ui| {
            for (label, layers) in [
                ("Single", "96"),
                ("Soft / hard", "48, 112"),
                ("4 layers", "32, 64, 96, 127"),
            ] {
                if ui
                    .selectable_label(self.layers == layers, label)
                    .on_hover_text(layers)
                    .clicked()
                {
                    self.layers = layers.into();
                }
            }
        });
    }

    fn recording_ui(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                DragValue::new(&mut self.hold)
                    .min_size(number_size(ui, "Hold 88.8 s"))
                    .prefix("Hold ")
                    .range(0.1..=30.)
                    .speed(0.1)
                    .suffix(" s"),
            )
            .on_hover_text("Time before the release cue or MIDI note-off");
            ui.add(
                DragValue::new(&mut self.tail)
                    .min_size(number_size(ui, "Tail 88.8 s"))
                    .prefix("Tail ")
                    .range(0.1..=15.)
                    .speed(0.1)
                    .suffix(" s"),
            )
            .on_hover_text("Maximum recording time after release");
        });
        ui.collapsing("Onset and silence", |ui| {
            ui.horizontal(|ui| {
                ui.label("Trigger");
                ui.add(
                    DragValue::new(&mut self.threshold)
                        .min_size(number_size(ui, "−88 dBFS"))
                        .range(-85.0..=-6.)
                        .suffix(" dBFS"),
                );
            });
            ui.horizontal(|ui| {
                ui.label("End after");
                ui.add(
                    DragValue::new(&mut self.quiet)
                        .min_size(number_size(ui, "8888 ms quiet"))
                        .range(80..=3000)
                        .speed(10.)
                        .suffix(" ms quiet"),
                );
            });
        });
    }

    fn inputs(&mut self, ui: &mut Ui, ports: &record::Ports) {
        if self.mode == Mode::Test {
            return;
        }
        let stereo = self.stereo;
        for (label, input) in [("Left", &mut self.left), ("Right", &mut self.right)] {
            if !stereo && label == "Right" {
                break;
            }
            ui.horizontal(|ui| {
                ui.label(if stereo { label } else { "Input" });
                egui::ComboBox::from_id_salt(label)
                    .width(ui.available_width().max(100.))
                    .truncate()
                    .selected_text(if input.is_empty() {
                        "Choose input"
                    } else {
                        input.as_str()
                    })
                    .show_ui(ui, |ui| {
                        if ports.audio.is_empty() {
                            ui.weak("Scan ports to find inputs");
                        }
                        for p in &ports.audio {
                            ui.selectable_value(input, p.clone(), p);
                        }
                    });
            });
        }
        if self.mode == Mode::Midi {
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("midi_out")
                    .width((ui.available_width() - 90.).max(100.))
                    .truncate()
                    .selected_text(if self.midi_name.is_empty() {
                        "MIDI output"
                    } else {
                        &self.midi_name
                    })
                    .show_ui(ui, |ui| {
                        if ports.midi.is_empty() {
                            ui.weak("Scan ports to find destinations");
                        }
                        for (id, name) in &ports.midi {
                            if ui
                                .selectable_label(id == &self.midi_id, format!("{name} · {id}"))
                                .clicked()
                            {
                                self.midi_id = id.clone();
                                self.midi_name = name.clone();
                            }
                        }
                    });
                ui.add(
                    DragValue::new(&mut self.channel)
                        .min_size(number_size(ui, "Ch 88"))
                        .prefix("Ch ")
                        .range(1..=16),
                );
            });
        }
    }
}

impl State {
    pub(in crate::tools) fn show(&mut self, ui: &mut Ui, config: &BTreeMap<String, String>) {
        self.configure(config);
        let inspector = (ui.available_width() * 0.28).clamp(308., 382.);
        crate::tools::layout::split(ui, ui.available_height(), inspector, |setup, main| {
            let source = self.plan.source();
            setup.add_enabled_ui(!self.busy(), |ui| self.setup(ui));
            if source != self.plan.source() {
                self.noise = Arc::default();
                self.message.clear();
                self.error.clear();
            }
            match self.plan.zones() {
                Ok(zones) => self.session(main, &zones),
                Err(e) => {
                    main.heading("Note map");
                    main.colored_label(main.visuals().warn_fg_color, e);
                }
            }
        });
    }

    fn setup(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (mode, label) in [
                (Mode::Manual, "Guided"),
                (Mode::Midi, "MIDI"),
                (Mode::Test, "Test synth"),
            ] {
                ui.selectable_value(&mut self.plan.mode, mode, label);
            }
        });
        ui.horizontal_wrapped(|ui| {
            if self.plan.mode != Mode::Test {
                if ui.button("Scan ports").clicked() {
                    self.message = "Reading local ports…".into();
                    self.progress = Arc::default();
                    self.start(|_| Ok(ResultData::Ports(record::scan())));
                }
                ui.checkbox(&mut self.plan.stereo, "Stereo");
            }
            egui::ComboBox::from_id_salt("sampler_rate")
                .width(100.)
                .selected_text(format!("{:.1} kHz", self.plan.rate as f32 / 1000.))
                .show_ui(ui, |ui| {
                    for rate in [44100, 48000, 88200, 96000] {
                        ui.selectable_value(&mut self.plan.rate, rate, format!("{rate} Hz"));
                    }
                });
        });
        self.plan.inputs(ui, &self.ports);
        ui.separator();
        ui.heading("Sampling range");
        self.plan.range_ui(ui);
        ui.separator();
        ui.heading("Capture");
        self.plan.recording_ui(ui);
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.plan.loops, "Find loops");
            if ui
                .checkbox(&mut self.training, "Learn noise")
                .on_hover_text("Record two seconds of room tone before the first take.")
                .changed()
                && !self.training
            {
                self.noise = Arc::default();
            }
        });
        if self.training {
            ui.horizontal_wrapped(|ui| {
                value_slider(
                    ui,
                    "0.888",
                    egui::Slider::new(&mut self.plan.strength, 0.0..=1.).text("Reduction"),
                )
                .on_hover_text(
                    "Applies to future takes. Use original bypasses it on an existing take.",
                );
                if !self.noise.is_empty() && ui.button("Relearn").clicked() {
                    self.noise = Arc::default();
                }
            });
            if self.noise.is_empty() {
                ui.weak("Stay silent for the first two seconds.");
            }
        }
    }

    fn session(&mut self, ui: &mut Ui, zones: &[Zone]) {
        if self.chosen.is_none_or(|k| !zones.contains(&k)) {
            self.player = None;
            self.chosen = zones.first().copied();
        }
        let remaining: Vec<_> = zones
            .iter()
            .copied()
            .filter(|z| !self.samples.contains_key(z))
            .collect();
        let count = zones.len() - remaining.len();
        ui.horizontal_wrapped(|ui| {
            ui.heading("Note map");
            ui.label(format!("{count} of {} takes", zones.len()));
            if !self.samples.is_empty() {
                ui.add_enabled_ui(!self.busy(), |ui| {
                    ui.toggle_value(&mut self.export_open, "Export");
                    self.clear_button(ui);
                });
            }
        });
        let busy = self.busy();
        ui.add_enabled_ui(!busy, |ui| self.keymap(ui, zones));
        if busy {
            self.progress_ui(ui);
            return;
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.error);
        } else if !self.message.is_empty() {
            ui.label(&self.message);
        }
        if self.export_open {
            self.export_ui(ui, zones, count);
        } else if let Some(zone) = self.chosen {
            self.actions(ui, zone, remaining);
            if self.samples.contains_key(&zone) {
                self.review(ui);
            } else {
                self.cue(ui, zone, zones.len());
            }
        }
    }

    fn clear_button(&mut self, ui: &mut Ui) {
        if !self.confirm_clear {
            if ui.button("New session").clicked() {
                self.confirm_clear = true;
            }
            return;
        }
        if ui.button("Discard all takes").clicked() {
            self.player = None;
            self.samples.clear();
            self.backup = None;
            self.noise = Arc::default();
            self.message.clear();
            self.error.clear();
            self.confirm_clear = false;
            self.confirm_close = false;
            self.export_open = false;
        }
        if ui.button("Cancel").clicked() {
            self.confirm_clear = false;
        }
    }

    fn actions(&mut self, ui: &mut Ui, zone: Zone, todo: Vec<Zone>) {
        let exists = self.samples.contains_key(&zone);
        let verb = if exists { "Retake" } else { "Capture" };
        let missing = self.plan.missing_input();
        ui.horizontal_wrapped(|ui| {
            let enabled = missing.is_none();
            let label = format!("{verb} {}  ·  v{}", note(zone.0), zone.1);
            if ui
                .add_enabled(enabled, egui::Button::new(label).selected(true))
                .clicked()
            {
                self.begin(vec![zone]);
            }
            if !todo.is_empty()
                && (todo.len() > 1 || exists)
                && ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(format!("Capture missing ({})", todo.len())),
                    )
                    .clicked()
            {
                self.begin(todo);
            }
            if let Some(hint) = missing {
                ui.weak(hint);
            }
        });
    }

    fn cue(&mut self, ui: &mut Ui, zone: Zone, count: usize) {
        ui.add_space(10.);
        ui.horizontal(|ui| {
            ui.label(RichText::new(note(zone.0)).size(42.).strong());
            ui.vertical(|ui| {
                ui.strong(format!("MIDI {}   ·   Velocity {}", zone.0, zone.1));
                ui.weak(match self.plan.mode {
                    Mode::Manual => "Play on the green cue, then release when prompted.",
                    Mode::Midi => "The instrument receives a note-on and note-off for each take.",
                    Mode::Test => {
                        "A built-in tone lets you try capture and export without a device."
                    }
                });
            });
        });
        ui.add_space(8.);
        self.plan.timing(ui);
        let total = (self.plan.hold + self.plan.tail + 0.25) * count as f32;
        let mib = total * self.plan.rate as f32 * 8. / 1048576.;
        ui.weak(format!(
            "Full plan   ·   up to {total:.1} s of audio   ·   {mib:.1} MiB before processing"
        ));
    }

    fn progress_ui(&mut self, ui: &mut Ui) {
        let phase = self.progress.phase.load(Relaxed);
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            if self.writing || phase == 0 {
                ui.strong(&self.message);
            } else if let Some((k, v)) = self.chosen {
                let (label, color) = match phase {
                    1 if self.plan.mode == Mode::Manual => ("Play now", TEAL),
                    1 => ("Waiting for onset", TEAL),
                    2 => ("Hold", ui.visuals().text_color()),
                    3 => ("Release", AMBER),
                    _ => ("Analyzing", ui.visuals().weak_text_color()),
                };
                ui.label(
                    RichText::new(format!("{label}   {}  ·  v{v}", note(k)))
                        .size(30.)
                        .color(color),
                );
            }
            if !self.writing && ui.button("Stop").clicked() {
                self.stop();
            }
        });
        let secs = self.progress.elapsed.load(Relaxed) as f32 / self.plan.rate as f32;
        if secs > 0. && !self.writing {
            let peak = f32::from_bits(self.progress.peak.load(Relaxed));
            let db = 20. * peak.max(0.00001).log10();
            ui.add(
                egui::ProgressBar::new(((db + 60.) / 60.).clamp(0., 1.))
                    .fill(if peak >= 0.9999 { AMBER } else { TEAL })
                    .text(format!("{db:.1} dBFS")),
            );
            ui.monospace(format!("{secs:.1} s  ·  {} queued", self.queue.len()));
        }
    }

    fn export_ui(&mut self, ui: &mut Ui, zones: &[Zone], count: usize) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Instrument");
            ui.add(
                TextEdit::singleline(&mut self.name)
                    .hint_text("Instrument name")
                    .desired_width(190.),
            );
            egui::ComboBox::from_id_salt("sampler_format")
                .selected_text(export::FORMATS[self.format])
                .show_ui(ui, |ui| {
                    for (i, &f) in export::FORMATS.iter().enumerate() {
                        ui.selectable_value(&mut self.format, i, f);
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Save under");
            ui.add(
                TextEdit::singleline(&mut self.path)
                    .hint_text("Parent folder")
                    .desired_width(ui.available_width()),
            );
        });
        ui.horizontal_wrapped(|ui| {
            let label = format!("Save {count} {}", if count == 1 { "take" } else { "takes" });
            if ui
                .add_enabled(count > 0, egui::Button::new(label).selected(true))
                .clicked()
            {
                self.save(zones);
            }
            if ui.button("Back to notes").clicked() {
                self.export_open = false;
            }
            ui.weak("Creates a new folder with the instrument name.");
        });
        if count < self.samples.len() {
            ui.colored_label(
                AMBER,
                format!(
                    "{} takes outside this map will stay in memory and won’t be exported.",
                    self.samples.len() - count
                ),
            );
        }
        if count < zones.len() && count > 0 {
            ui.weak("Neighboring samples cover missing notes.");
        }
        if count > 0 {
            self.mapping_preview(ui, zones);
        }
    }

    fn mapping_preview(&mut self, ui: &mut Ui, zones: &[Zone]) {
        let takes: Vec<_> = zones
            .iter()
            .filter_map(|z| self.samples.get(z))
            .map(|s| s.snapshot().0)
            .collect();
        let map = match export::mappings(&takes, self.plan.low, self.plan.high) {
            Ok(map) => map,
            Err(error) => {
                ui.colored_label(ui.visuals().error_fg_color, error);
                return;
            }
        };
        ui.separator();
        let wav = self.format == 4;
        ui.strong(if wav {
            "WAV files"
        } else {
            "Exported key and velocity ranges"
        });
        egui::Grid::new("mapped_takes")
            .striped(true)
            .spacing(egui::vec2(24., 4.))
            .show(ui, |ui| {
                ui.weak("Root");
                if wav {
                    ui.weak("File");
                } else {
                    ui.weak("Key range");
                    ui.weak("Velocity");
                }
                ui.weak("Length");
                ui.weak("Sustain");
                ui.end_row();
                for region in map {
                    let t = region.take;
                    if ui
                        .button(format!("{}   v{}", note(t.key), t.velocity))
                        .on_hover_text("Edit this take")
                        .clicked()
                    {
                        self.chosen = Some((t.key, t.velocity));
                        self.player = None;
                        self.export_open = false;
                    }
                    if wav {
                        ui.monospace(region.filename());
                    } else {
                        let [lo, hi] = region.keys;
                        ui.monospace(format!("{} – {}", note(lo), note(hi)));
                        let [lo, hi] = region.velocities;
                        ui.monospace(format!("{lo} – {hi}"));
                    }
                    ui.monospace(format!("{:.3} s", (t.end - t.start) as f32 / t.rate as f32));
                    ui.monospace(t.sustain.map_or_else(
                        || "—".into(),
                        |(a, b)| format!("{:.1} ms", 1000. * (b - a) as f32 / t.rate as f32),
                    ));
                    ui.end_row();
                }
            });
    }
}

impl Plan {
    // Mirror the onset and release settings without inventing an audio waveform.
    fn timing(&mut self, ui: &mut Ui) {
        use egui::{Align2, FontId, Sense, pos2, vec2};
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 60.), Sense::hover());
        let p = ui.painter();
        let duration = self.hold + self.tail;
        let mid = egui::lerp(r.x_range(), self.hold / duration);
        for (area, color, label) in [
            (
                r.with_max_x(mid),
                TEAL,
                format!("Hold   {:.1} s", self.hold),
            ),
            (
                r.with_min_x(mid),
                AMBER,
                format!("Release   ≤ {:.1} s", self.tail),
            ),
        ] {
            p.rect_filled(area, 4., color.gamma_multiply(0.14));
            p.hline(area.x_range(), area.bottom(), (2., color));
            if area.width() > 135. {
                p.text(
                    area.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(16.),
                    ui.visuals().text_color(),
                );
            }
        }
        let color = ui.visuals().text_color();
        p.vline(mid, r.y_range(), (1.5, color));
        p.circle_filled(pos2(mid, r.center().y), 5., color);
        let handle = egui::Rect::from_center_size(pos2(mid, r.center().y), vec2(20., r.height()));
        let response = ui
            .interact(
                handle,
                ui.scope_id().with("release_boundary"),
                Sense::drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal)
            .on_hover_text("Drag to change the release cue while keeping the total time");
        if response.dragged()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let target = egui::remap_clamp(pos.x, r.x_range(), 0.0..=duration);
            let lower = (duration - 15.).max(0.1);
            let upper = (duration - 0.1).min(30.).max(lower);
            self.hold = ((target * 10.).round() / 10.).clamp(lower, upper);
            self.tail = (duration - self.hold).clamp(0.1, 15.);
        }
    }
}
