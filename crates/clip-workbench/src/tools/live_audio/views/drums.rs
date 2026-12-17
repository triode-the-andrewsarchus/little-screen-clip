//! Playable drum workbench and guided acoustic tuning.
mod analysis;
mod controls;
mod library;
mod mix;
mod model;
mod motion;
mod pads;
mod pickup;
mod profiles;
mod sound;
mod stage;
mod surface;
mod take;
mod tension;
mod tune;
mod voice;
use super::*;
use crate::tools::midi_monitor::input::{Filter, Worker};
use model::*;
use sound::{Action, Audio, Pattern, Play, Stroke};

#[derive(Default)]
pub(in crate::tools::live_audio) struct Drums {
    kit: Kit,
    library: library::Library,
    undo: [egui::util::undoer::Undoer<library::Snapshot>; 2],
    other: Option<library::Snapshot>,
    b: bool,
    play: Play,
    motion: motion::Motion,
    analysis: analysis::Comparison,
    flash: [f64; N],
    page: usize,
    reject: Option<usize>,
    mix_mode: bool,
    top_down: bool,
    mix_channel: usize,
    pedal_open: Option<f32>,
    pedal_source: Option<(std::sync::Arc<str>, u8, bool)>,
    tuner: tune::Tuner,
    audio: Audio,
    takes: take::Takes,
    midi: Option<Worker>,
    midi_on: bool,
    pad_view: pads::PadView,
    ports: std::collections::BTreeSet<String>,
    error: String,
    hold: bool,
}
impl Drums {
    pub(in crate::tools::live_audio) fn poll(&mut self, ctx: &egui::Context) -> bool {
        let exporting = self.takes.poll(ctx);
        self.library.poll(ctx, self.b, &self.kit, &mut self.other) || exporting
    }
    pub(in crate::tools::live_audio) fn stop(&mut self) {
        self.play.looping = false;
        self.pad_view.learning = None;
        self.takes.stop(&mut self.audio.input);
        self.audio.stop();
        self.motion.clear();
        self.pedal_open = None;
        self.release_inputs(|_, _| false);
        self.midi = None;
        self.tuner.stop();
        self.hold = false;
        self.error.clear();
    }
    fn select(&mut self, i: usize) {
        if self.play.percussion != (i >= TIMP) {
            self.play.solos = 0;
        }
        if !self.mix_mode || (self.mix_channel < N && self.play.percussion != (i >= TIMP)) {
            self.mix_channel = i;
        }
        self.play.selected = i;
        self.play.stroke = Stroke::Surface;
        self.play.percussion = i >= TIMP;
        if self.play.percussion && Pattern::KIT.contains(&self.play.groove) {
            self.play.groove = Pattern::Repeat;
        }
        if metal(i) && self.page == 1 {
            self.page = 0;
        }
        if self.page != 1 {
            self.tuner.stop();
        }
    }
    fn playing_kit(&self) -> Kit {
        let mut kit = self.kit;
        let gap = &mut kit.pieces[HAT].open;
        *gap = if self.hold {
            0.
        } else {
            self.pedal_open.unwrap_or(*gap)
        };
        kit
    }
    fn trigger(&mut self, a: Action) {
        self.audio.send(self.playing_kit(), self.play, Some(a));
    }
    fn strike(&mut self) {
        self.play.stroke = Stroke::Surface;
        self.trigger(self.play.repeat());
    }
    fn keys(&mut self, ui: &Ui) {
        let enabled =
            ui.is_enabled() && !ui.ctx().text_edit_focused() && !egui::Popup::is_any_open(ui.ctx());
        let pedal = enabled && ui.input(|i| i.modifiers.shift_only() && i.focused);
        if self.hold != pedal {
            let from = self.playing_kit().pieces[HAT].open;
            self.hold = pedal;
            self.trigger(Action::Pedal { from });
        }
        if !enabled {
            return;
        }
        let pressed = |key| {
            ui.input_mut(|i| !i.modifiers.any() || i.modifiers.shift_only())
                && ui.input_mut(|i| i.consume_key(i.modifiers, key))
        };
        for (i, &key) in stage::KEYS.iter().enumerate() {
            if pressed(key) {
                self.select(i);
                self.strike();
            }
        }
        if pressed(egui::Key::Space) {
            self.trigger(self.play.repeat());
        }
    }
    fn release_inputs(&mut self, keep: impl Fn(&str, u8) -> bool) {
        if self
            .pedal_source
            .as_ref()
            .is_some_and(|(d, ch, _)| !keep(d, *ch))
        {
            self.pedal_source = None;
            self.pedal_open = None;
        }
        self.pad_view.retain_inputs(&mut self.play, keep);
    }

    fn midi(&mut self, ui: &Ui) {
        if !self.midi_on {
            self.pad_view.follow = false;
            self.pad_view.learning = None;
            self.release_inputs(|_, _| false);
            self.midi = None;
            return;
        }
        if self.midi.is_none() {
            match Worker::instrument(ui.ctx(), Filter::Drums) {
                Ok(w) => self.midi = Some(w),
                Err(e) => {
                    self.error = e;
                    self.midi_on = false;
                    return;
                }
            }
        }
        let Some(w) = &self.midi else { return };
        if w.dropped.swap(0, Relaxed) > 0 {
            // A lost zero-pressure message would leave an edge clamped.
            self.midi = None;
            self.release_inputs(|_, _| false);
            self.error = "MIDI overflow · reconnecting".into();
            ui.ctx().request_repaint();
            return;
        }
        let inventory = w.ports.try_iter().last();
        let events: Vec<_> = w.events.try_iter().take(128).collect();
        if let Some(ports) = inventory {
            self.error = ports.errors.join(" · ");
            self.release_inputs(|d, _| ports.active.contains(d));
            self.ports = ports.active;
        }
        if events.len() == 128 {
            ui.ctx().request_repaint();
        }
        for event in events {
            if self.ports.contains(event.device.as_ref()) {
                self.handle_packet(event);
            }
        }
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            self.views(ui);
            ui.separator();
            self.library.controls(ui, &mut self.kit);
            ui.separator();
            self.compare_kits(ui);
            let mut state = self.library.snapshot(self.kit);
            if crate::tools::history(ui, &mut self.undo[self.b as usize], &mut state) {
                self.library.restore(state, &mut self.kit);
            }
            ui.separator();
            let label = if self.midi_on {
                format!("MIDI · {}", self.ports.len())
            } else {
                "MIDI off".into()
            };
            ui.toggle_value(&mut self.midi_on, label).on_hover_text(
                "All MIDI inputs · GM percussion, CC4 pedal and poly pressure choke",
            );
            ui.toggle_value(&mut self.pad_view.visible, "Pad mapping");
            if ui.button("Stop all").clicked() {
                self.midi_on = false;
                self.stop();
            }
            ui.separator();
            self.takes
                .controls(ui, &mut self.audio, self.b as usize, &mut self.play.looping);
            let gaps = self.audio.gaps.load(Relaxed);
            if gaps > 0 {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Playback gaps · {gaps}"))
                    .on_hover_text("The renderer fell behind the audio device. Recorded takes use the uninterrupted render.");
            }
        });
        self.takes.status(ui);
        if !self.pad_view.visible || !self.midi_on {
            self.pad_view.learning = None;
        }
        self.library.save(ui, self.kit, self.b);
        if let Some(e) = self.audio.error {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        if !self.error.is_empty() {
            ui.colored_label(ui.visuals().warn_fg_color, &self.error);
        }
        ui.separator();
    }
    fn transport(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(!self.play.percussion, "Drum kit")
                .clicked()
            {
                self.select(SNARE);
            }
            if ui
                .selectable_label(self.play.percussion, "Percussion")
                .clicked()
            {
                self.select(TIMP);
            }
            ui.separator();
            if !self.motion.focused && !self.mix_mode {
                ui.selectable_value(&mut self.top_down, false, "Angled");
                ui.selectable_value(&mut self.top_down, true, "Top");
                ui.separator();
            }
            if self.motion.focused && !self.mix_mode {
                if ui.checkbox(&mut self.pad_view.follow, "Follow pads")
                    .on_hover_text("Focus on the last MIDI pad played. Keep this off to watch one instrument while playing the kit.")
                    .changed() && self.pad_view.follow {
                    self.midi_on = true;
                }
                ui.separator();
            }
            let playing = self.play.looping;
            ui.toggle_value(
                &mut self.play.looping,
                if playing { "Stop loop" } else { "Play loop" },
            );
            egui::ComboBox::from_id_salt("beat")
                .width(162.)
                .selected_text(self.play.groove.title())
                .show_ui(ui, |ui| {
                    if !self.play.percussion {
                        for groove in Pattern::KIT {
                            ui.selectable_value(&mut self.play.groove, groove, groove.title());
                        }
                        ui.separator();
                    }
                    ui.weak("Selected instrument");
                    for groove in Pattern::SOLO {
                        ui.selectable_value(&mut self.play.groove, groove, groove.title())
                            .on_hover_text(groove.description());
                    }
                });
            ui.add(
                egui::DragValue::new(&mut self.play.bpm)
                    .range(35.0..=240.)
                    .suffix(" BPM"),
            );
            if self.play.groove == Pattern::Flam {
                ui.label("Grace gap");
                ui.add(
                    egui::DragValue::new(&mut self.play.flam_ms)
                        .range(10.0..=65.)
                        .suffix(" ms"),
                );
            }
        });
    }
    fn pedal_controls(&mut self, ui: &mut Ui) {
        if ui
            .selectable_label(self.play.stroke == Stroke::Pedal, "Foot chick")
            .clicked()
        {
            self.pedal_open = Some(0.);
            self.play.stroke = Stroke::Pedal;
            self.trigger(self.play.repeat());
        }
        if let Some(from) = self.pedal_open
            && ui.button("Release pedal").clicked()
        {
            self.pedal_open = None;
            self.play.stroke = Stroke::Surface;
            if !self.hold {
                self.trigger(Action::Pedal { from });
            }
        }
    }
    fn velocity_pads(&mut self, ui: &mut Ui) {
        const STEPS: usize = 8;
        let (rect, hit) =
            ui.allocate_exact_size(egui::vec2(202., 27.), egui::Sense::click_and_drag());
        let width = rect.width() / STEPS as f32;
        let slot = |p: egui::Pos2| (((p.x - rect.left()) / width).floor() as usize).min(STEPS - 1);
        let over = hit.hover_pos().map(slot);
        let selected = ((self.play.strength * STEPS as f32).round() as usize).saturating_sub(1);
        for i in 0..STEPS {
            let x = rect.left() + i as f32 * width;
            let cell = egui::Rect::from_min_size(
                pos2(x, rect.top()),
                egui::vec2(width - 2., rect.height()),
            );
            let paint = ui.painter();
            paint.rect_filled(cell, 3., ui.visuals().faint_bg_color);
            let fill = if over == Some(i) {
                GOLD
            } else if i == selected {
                AQUA
            } else {
                ui.visuals().weak_text_color()
            };
            paint.rect_filled(
                cell.with_min_y(cell.bottom() - (5. + 3. * i as f32)),
                2.,
                trace_color(ui, fill),
            );
        }
        if let Some(p) = hit.interact_pointer_pos() {
            let i = slot(p);
            if hit.clicked() || hit.drag_started() || (hit.dragged() && selected != i) {
                self.play.strength = (i + 1) as f32 / STEPS as f32;
                self.trigger(self.play.repeat());
            }
        }
        if let Some(i) = over {
            hit.on_hover_text(format!(
                "Play at velocity {} · Drag to play a run",
                ((i + 1) * 127 + 4) / STEPS
            ));
        }
    }
    fn snare_controls(&mut self, ui: &mut Ui) {
        use surface::Buzz;
        let sticks = self.kit.pieces[SNARE].brush_span().is_none();
        if !sticks && matches!(self.play.stroke, Stroke::Buzz(_)) {
            self.play.stroke = Stroke::Surface;
        }
        let mut stroke_button = |ui: &mut Ui, stroke, title: &str| {
            if ui
                .selectable_label(self.play.stroke == stroke, title)
                .clicked()
            {
                self.play.stroke = stroke;
                self.trigger(self.play.repeat());
            }
        };
        stroke_button(ui, Stroke::Rimshot, "Rimshot");
        stroke_button(ui, Stroke::CrossStick, "Side stick");
        if sticks {
            ui.separator();
            ui.label("Buzz")
                .on_hover_text("One press with several rebounds at the last strike position.");
            stroke_button(ui, Stroke::Buzz(Buzz::Short), "Short");
            stroke_button(ui, Stroke::Buzz(Buzz::Medium), "Medium");
            stroke_button(ui, Stroke::Buzz(Buzz::Long), "Long");
        }
        ui.separator();
        controls::strainer(ui, &mut self.kit.pieces[SNARE]);
    }
    fn perform(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Strike  ·  Space").clicked() {
                self.trigger(self.play.repeat());
            }
            let i = self.play.selected;
            let damp = if metal(i) { "Grab" } else { "Damp" };
            if ui.button(damp).clicked() {
                self.trigger(Action::Choke(i));
            }
            let piece = self.kit.pieces[i];
            let start = if metal(i) {
                piece.plate.bell * 0.55
            } else {
                0.1
            };
            for r in [start, 0.52, 0.94] {
                if metal(i) && r == 0. {
                    continue;
                }
                let zone = stage::zone(i, r, piece);
                if ui
                    .selectable_label(
                        self.play.stroke == Stroke::Surface
                            && stage::zone(i, self.play.radius[i], piece) == zone,
                        zone,
                    )
                    .clicked()
                {
                    self.play.radius[i] = r;
                    self.strike();
                }
            }
            if i == SNARE {
                self.snare_controls(ui);
            }
            if i == HAT {
                self.pedal_controls(ui);
            }
            if self.play.grips[i] != 0 {
                ui.colored_label(
                    trace_color(ui, GOLD),
                    format!("Grip {}", self.play.grips[i]),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width()*0.21).clamp(75.,220.);
            value_slider(ui,"0.00",&mut self.play.strength,0.76,|v|{
                egui::Slider::new(v,0.05..=1.).clamping(egui::SliderClamping::Edits).fixed_decimals(2).text("Velocity")
            });
            self.velocity_pads(ui);
            ui.separator();
            let response = value_slider(ui,"0.00",&mut self.kit.coupling,0.38,|v|{
                egui::Slider::new(v,0.0..=1.).clamping(egui::SliderClamping::Edits).fixed_decimals(2).text("Sympathy")
            });
            response.on_hover_text("How strongly the vibrating instruments excite each other. Independent of microphone bleed.");
        });
    }
    fn scope(&self, ui: &mut Ui, h: f32) {
        ui.horizontal(|ui| {
            ui.strong("Output  ·  2 s");
            for (i, label, color) in [(0, "L", AQUA), (1, "R", GOLD)] {
                let peak = self.audio.peaks.iter().map(|s| s[i]).fold(0f32, f32::max);
                ui.colored_label(
                    trace_color(ui, color),
                    if peak > 1e-4 {
                        format!("{label}  {:.1} dBFS", db(peak))
                    } else {
                        format!("{label}  —")
                    },
                );
            }
        });
        let (rect, _) = graph(ui, h);
        let painter = ui.painter_at(rect);
        let y = |v: f32| rect.bottom() - 10. - (rect.height() - 20.) * (1. + v / 60.).clamp(0., 1.);
        for level in [0., -20., -40., -60.] {
            painter.hline(rect.x_range(), y(level), (1., plot_grid(ui)));
            painter.text(
                pos2(rect.left() + 5., y(level)),
                Align2::LEFT_CENTER,
                format!("{level}"),
                FontId::monospace(12.),
                ui.visuals().text_color(),
            );
        }
        for (i, color) in [AQUA, GOLD].into_iter().enumerate() {
            let points = self
                .audio
                .peaks
                .iter()
                .rev()
                .enumerate()
                .map(|(n, v)| {
                    pos2(
                        rect.right() - n as f32 * (rect.width() - 38.) / 500.,
                        y(db(v[i])),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(points, (1.5, trace_color(ui, color))));
        }
    }
    fn response(&self, ui: &mut Ui, h: f32) {
        let i = self.play.selected;
        let voice = voice::Voice::new(i, self.kit.pieces[i]);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Resonances");
            ui.weak("Mode strength · Hz");
            if self.other.is_some() {
                ui.colored_label(
                    trace_color(ui, GOLD),
                    if self.b { "A reference" } else { "B reference" },
                );
            }
        });
        let (rect, r) = graph(ui, h);
        let p = ui.painter_at(rect);
        let at = |hz: f32| {
            rect.left() + 20. + (hz / 30.).log2() / (20000_f32 / 30.).log2() * (rect.width() - 40.)
        };
        for f in [40., 100., 250., 500., 1000., 2500., 5000., 10000.] {
            let x = at(f);
            p.vline(x, rect.y_range(), (1., plot_grid(ui)));
            p.text(
                pos2(x, rect.bottom() - 4.),
                Align2::CENTER_BOTTOM,
                format!("{f}"),
                FontId::monospace(12.),
                ui.visuals().weak_text_color(),
            );
        }
        let bars = |voice: &voice::Voice, col, offset| {
            for (hz, amp) in voice.modes() {
                let x = at(hz) + offset;
                let h = amp.sqrt() * (rect.height() - 31.);
                let y = rect.bottom() - 23.;
                p.vline(x, y - h..=y, (3., trace_color(ui, col)));
                if r.hover_pos().is_some_and(|v| (v.x - x).abs() < 4.) {
                    r.clone().on_hover_text(format!("{hz:.1} Hz"));
                }
            }
        };
        if let Some(k) = &self.other {
            bars(&voice::Voice::new(i, k.kit.pieces[i]), GOLD, -3.);
        }
        bars(&voice, AQUA, 0.);
    }
    fn kit_view(&mut self, ui: &mut Ui, height: f32, setup: &Setup, reference: f32) {
        let width = (ui.available_width() * 0.38).clamp(410., 610.);
        crate::tools::layout::split(ui, height - 4., width, |left, right| {
            self.transport(right);
            if self.motion.focused {
                self.focus_view(right);
                self.inspector(left, setup, reference);
                return;
            }
            let available = right.available_height();
            let h = (available * 0.64)
                .min(right.available_width() * 0.72)
                .max(290.);
            self.surfaces(right, h);
            self.perform(right);
            let remaining = right.available_height();
            if right.available_width() >= 910. {
                let h = (remaining - 44.).clamp(110., 320.);
                right.columns(2, |cols| {
                    self.response(&mut cols[0], h);
                    self.scope(&mut cols[1], h);
                });
            } else {
                let h = ((remaining - 80.) * 0.5).clamp(105., 320.);
                self.response(right, h);
                self.scope(right, h);
            }
            self.inspector(left, setup, reference);
        });
    }
    pub(in crate::tools::live_audio) fn show(
        &mut self,
        ui: &mut Ui,
        setup: &Setup,
        reference: f32,
    ) {
        self.poll(ui.ctx());
        self.keys(ui);
        self.midi(ui);
        let now = ui.input(|i| i.time);
        let lights = self.audio.lights.swap(0, Relaxed);
        for (i, t) in self.flash.iter_mut().enumerate() {
            if lights & (1 << i) != 0 {
                *t = now;
            }
        }
        self.takes.update(&mut self.audio.input);
        if self.audio.poll() || self.play.looping {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
        ui.spacing_mut().interact_size.y = 26.;
        ui.spacing_mut().item_spacing = vec2(7., 5.);
        self.header(ui);
        self.motion.capture(self.play.selected, &mut self.audio);
        self.analysis.collect(self.play.selected, &mut self.audio);
        let height = ui.available_height().clamp(610., 2000.);
        if self.pad_view.visible {
            self.tuner.stop();
            self.mapping_view(ui);
        } else if self.mix_mode {
            self.mixer(ui, height);
        } else {
            self.kit_view(ui, height, setup, reference);
        }
        if self.page != 1 {
            self.tuner.stop();
        }
        self.audio.send(self.playing_kit(), self.play, None);
        if self.audio.pending() {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
    }
}
impl Drums {
    fn compare_kits(&mut self, ui: &mut Ui) {
        if ui
            .button(if self.b {
                "Copy B → A"
            } else {
                "Copy A → B"
            })
            .on_hover_text(
                "Replace the other setup. Switch to it and undo to restore its previous settings.",
            )
            .clicked()
        {
            self.copy_setup();
        }
        for (b, name) in [(false, "A"), (true, "B")] {
            let title = if self.b == b {
                self.library.title(&self.library.selected, &self.kit)
            } else if let Some(other) = &self.other {
                self.library.title(&other.name, &other.kit)
            } else {
                "Start with a copy of the current setup".into()
            };
            if ui
                .selectable_label(self.b == b, name)
                .on_hover_text(title)
                .clicked()
                && self.b != b
            {
                self.swap_setup();
            }
        }
    }
    fn copy_setup(&mut self) {
        let undo = &mut self.undo[(!self.b) as usize];
        if let Some(old) = &self.other {
            undo.add_undo(old);
        }
        let copy = self.library.snapshot(self.kit);
        undo.add_undo(&copy);
        self.other = Some(copy);
    }
    fn swap_setup(&mut self) {
        let here = self.library.snapshot(self.kit);
        self.undo[self.b as usize].add_undo(&here);
        if let Some(next) = self.other.replace(here) {
            self.library.restore(next, &mut self.kit);
        } else {
            self.library.editing = false;
        }
        self.b = !self.b;
    }
}

impl Drums {
    fn views(&mut self, ui: &mut Ui) {
        for (focus, label) in [(false, "Kit"), (true, "Focus")] {
            if ui
                .selectable_label(
                    !self.pad_view.visible && !self.mix_mode && self.motion.focused == focus,
                    label,
                )
                .clicked()
            {
                self.pad_view.visible = false;
                self.mix_mode = false;
                self.motion.focused = focus;
            }
        }
        if ui
            .selectable_label(!self.pad_view.visible && self.mix_mode, "Mixer")
            .clicked()
        {
            self.pad_view.visible = false;
            self.mix_mode = true;
            self.mix_channel = self.play.selected;
            self.play.solo = 0;
            self.tuner.stop();
        }
        if (self.play.solos != 0 || self.play.solo != 0) && ui.button("Clear solo").clicked() {
            self.play.solos = 0;
            self.play.solo = 0;
        }
    }
}
