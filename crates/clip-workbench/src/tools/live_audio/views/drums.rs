//! Playable drum workbench and guided acoustic tuning.
mod analysis;
mod construction;
mod controls;
mod design;
mod fx;
mod library;
mod mix;
mod model;
mod motion;
mod pads;
mod pickup;
mod profiles;
mod roster;
mod sound;
mod space;
mod stage;
mod stage3d;
mod surface;
mod take;
mod tension;
mod tune;
mod voice;
use super::*;
use crate::tools::midi_monitor::input::{Filter, Worker};
use model::*;
use sound::{Action, Audio, Pattern, Play, Stroke};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Desk {
    #[default]
    Kit,
    Cymbals,
    Mixer,
    Room,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum BottomDrawer {
    #[default]
    None,
    Motion,
    Spectrum,
    Rings,
    Meters,
    Takes,
}

#[derive(Default)]
pub(in crate::tools::live_audio) struct Drums {
    kit: Kit,
    library: library::Library,
    builder: construction::Builder,
    designer: design::Editor,
    undo: [egui::util::undoer::Undoer<library::Snapshot>; 2],
    other: Option<library::Snapshot>,
    b: bool,
    play: Play,
    motion: motion::Motion,
    analysis: analysis::Comparison,
    resonances: [analysis::Resonances; 2],
    flash: [f64; N],
    page: usize,
    reject: Option<usize>,
    desk: Desk,
    drawer: BottomDrawer,
    drawer_expanded: bool,
    room: space::Editor,
    camera3d: stage3d::Camera3D,
    mix_channel: usize,
    mix_tab: usize,
    mix_hide_diagnostics: bool,
    pedal_open: Option<f32>,
    tuner: tune::Tuner,
    audio: Audio,
    takes: take::Takes,
    midi_on: bool,
    pad_view: pads::PadView,
    ports: usize,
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
        self.builder.stop();
        self.designer.stop();
        self.analysis.stop();
        self.motion.clear();
        self.pedal_open = None;
        self.play.grips = [0; N];
        self.ports = 0;
        self.tuner.stop();
        self.hold = false;
        self.error.clear();
    }
    fn select(&mut self, i: usize) {
        if self.play.percussion != percussion(i) {
            self.play.solos = 0;
        }
        if self.desk != Desk::Mixer
            || (self.mix_channel < N && self.play.percussion != percussion(i))
        {
            self.mix_channel = i;
        }
        if self.play.selected != i {
            self.play.stroke = Stroke::Surface;
        }
        self.play.selected = i;
        self.play.percussion = percussion(i);
        if self.play.percussion && Pattern::KIT.contains(&self.play.groove) {
            self.play.groove = Pattern::Repeat;
        }
        if (metal(self.kit.role(i)) || self.kit.pieces[i].build.is_some()) && self.page == 1 {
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
        self.builder.plates.voiced(kit)
    }
    fn trigger(&mut self, a: Action) {
        self.send_performance(Some(a));
    }
    fn send_performance(&mut self, action: Option<Action>) {
        self.publish_pads();
        let play = self.monitor_play();
        self.audio
            .send(self.playing_kit(), play, action, &self.builder.plates);
    }
    fn strike(&mut self) {
        if self.play.selected != HAT || self.play.stroke != Stroke::Shoulder {
            self.play.stroke = Stroke::Surface;
        }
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
            if self.kit.has(i) && pressed(key) {
                self.select(i);
                self.strike();
            }
        }
        if pressed(egui::Key::Space) {
            if self.desk == Desk::Cymbals && !self.pad_view.visible {
                self.select(self.designer.slot);
            }
            self.trigger(self.play.repeat());
        }
    }
    fn header(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            self.views(ui);
            ui.separator();
            self.roster(ui);
            self.library.controls(ui, &mut self.kit);
            ui.separator();
            self.compare_kits(ui);
            let mut state = self.library.snapshot(self.kit);
            if crate::tools::history(ui, &mut self.undo[self.b as usize], &mut state) {
                self.library.restore(state, &mut self.kit);
                self.designer.clear_selection();
            }
            ui.separator();
            if self
                .takes
                .compact_controls(ui, &mut self.audio, self.b as usize)
            {
                self.drawer = BottomDrawer::Takes;
            }
            let takes_label = if self.takes.has_any() {
                "Takes •"
            } else {
                "Takes"
            };
            let takes_open = self.desk == Desk::Kit && self.drawer == BottomDrawer::Takes;
            if ui
                .selectable_label(takes_open, takes_label)
                .on_hover_text("Open the Takes & A/B hit replay drawer")
                .clicked()
            {
                self.pad_view.visible = false;
                self.desk = Desk::Kit;
                self.drawer = if takes_open {
                    BottomDrawer::None
                } else {
                    BottomDrawer::Takes
                };
            }
            ui.separator();
            let label = if self.midi_on {
                format!("MIDI · {}", self.ports)
            } else {
                "MIDI".into()
            };
            ui.toggle_value(&mut self.midi_on, label).on_hover_text(
                "All MIDI inputs · GM percussion, CC4 pedal and poly pressure choke",
            );
            ui.toggle_value(&mut self.pad_view.visible, "Pads…");
            ui.toggle_value(&mut self.play.bypass_mics, "Raw")
                .on_hover_text("Bypass all mics: hear and record the raw instruments in mono, including sympathetic vibration. Master level, mute and output protection stay active.");
            if ui.button("Stop").on_hover_text("Stop all audio, loops, MIDI, and capture").clicked() {
                self.midi_on = false;
                self.stop();
            }
            let gaps = self.audio.gaps.load(Relaxed);
            if gaps > 0 {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Gaps · {gaps}"))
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
    fn reconcile_layout(&mut self) {
        self.play.solos = 0;
        if !self.play.groove.available(&self.kit) {
            self.play.groove = Pattern::Repeat;
        }
        if !self.kit.has(self.play.selected) {
            let id = self
                .kit
                .bank(self.play.percussion)
                .chain(self.kit.bank(!self.play.percussion))
                .next()
                .unwrap_or(SNARE);
            self.select(id);
        }
        if self.mix_channel < N && !self.kit.has(self.mix_channel) {
            self.mix_channel = self.play.selected;
        }
        self.pad_view.learning = None;
        self.pad_view.last = None;
    }

    fn pattern_choice(&mut self, ui: &mut Ui) {
        egui::ComboBox::from_id_salt("beat")
            .width(162.)
            .height(415.)
            .selected_text(self.play.groove.title())
            .show_ui(ui, |ui| {
                let mut list = |ui: &mut Ui, title: &str, patterns: &[Pattern]| {
                    ui.vertical(|ui| {
                        ui.set_width(150.);
                        ui.weak(title);
                        for &pattern in patterns {
                            if !pattern.available(&self.kit) {
                                continue;
                            }
                            ui.selectable_value(&mut self.play.groove, pattern, pattern.title())
                                .on_hover_text(pattern.description());
                        }
                    });
                };
                ui.horizontal_top(|ui| {
                    if !self.play.percussion {
                        list(ui, "Drum kit", &Pattern::KIT);
                        ui.separator();
                    }
                    list(ui, "Selected instrument", &Pattern::SOLO);
                });
            })
            .response
            .on_hover_text(self.play.groove.description());
    }

    fn open_room_mic(&mut self, dest: placement::Destination) {
        self.desk = Desk::Room;
        self.pad_view.visible = false;
        self.room.focus_mic(dest);
    }

    pub(super) fn piece_strip(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        egui::ScrollArea::horizontal()
            .id_salt("piece_strip")
            .max_width((ui.available_width() * 0.56).max(200.))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for id in self.kit.bank(self.play.percussion) {
                        let key = if id == CHINA {
                            ";"
                        } else {
                            stage::KEYS[id].name()
                        };
                        let selected = self.play.selected == id;
                        let lit = self.flash[id] > 0. && (now - self.flash[id]) < 0.20;
                        let text = format!("{key} {}", self.kit.label(id));
                        let label = if lit {
                            egui::RichText::new(text).color(trace_color(ui, GOLD))
                        } else {
                            egui::RichText::new(text)
                        };
                        if ui.selectable_label(selected, label).clicked() {
                            self.select(id);
                            self.strike();
                        }
                    }
                });
            });
    }

    pub(super) fn transport(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (aux, label, preferred) in [(false, "Kit", SNARE), (true, "Percussion", TIMP)] {
                if let Some(first) = self.kit.bank(aux).next()
                    && ui
                        .selectable_label(self.play.percussion == aux, label)
                        .clicked()
                {
                    self.select(if self.kit.has(preferred) {
                        preferred
                    } else {
                        first
                    });
                }
            }
            ui.separator();
            if self.desk == Desk::Kit {
                self.piece_strip(ui);
                ui.separator();
            }
            let playing = self.play.looping;
            ui.toggle_value(&mut self.play.looping, if playing { "Stop loop" } else { "Loop" });
            self.pattern_choice(ui);
            ui.add(
                egui::DragValue::new(&mut self.play.bpm)
                    .range(35.0..=240.)
                    .suffix(" BPM"),
            );
            if matches!(self.play.groove, Pattern::Backbeat | Pattern::Shuffle) {
                value_slider(ui, "100%", &mut self.play.feel, Play::default().feel, |v| {
                    egui::Slider::new(v, 0.0..=100.)
                        .fixed_decimals(0)
                        .suffix("%")
                        .text("Feel")
                })
                .on_hover_text("At 0% the loop is locked to the grid. Turn up for small differences in timing, accents and strike position. The same two bars repeat for kit comparisons.");
            }
            if self.play.groove == Pattern::Flam {
                ui.label("Grace gap");
                ui.add(
                    egui::DragValue::new(&mut self.play.flam_ms)
                        .range(10.0..=65.)
                        .suffix(" ms"),
                );
            }
            ui.separator();
            self.velocity_pads(ui);
        });
    }
    fn pedal_controls(&mut self, ui: &mut Ui, id: usize) {
        let piece = self.kit.pieces[id];
        if piece.stick < 4 && piece.tip != SHOULDER {
            ui.separator();
            for (stroke, label) in [(Stroke::Surface, "Tip"), (Stroke::Shoulder, "Shoulder")] {
                if ui.selectable_label(self.play.stroke == stroke, label)
                    .on_hover_text("Strike at the current position. Try Shoulder near the edge with the hats slightly open.")
                    .clicked() {
                    self.play.stroke = stroke;
                    self.trigger(self.play.repeat());
                }
            }
        } else if self.play.stroke == Stroke::Shoulder {
            self.play.stroke = Stroke::Surface;
        }
        ui.separator();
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
            ui.allocate_exact_size(egui::vec2(174., 24.), egui::Sense::click_and_drag());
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
                cell.with_min_y(cell.bottom() - (4. + 2.5 * i as f32)),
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
        let vel = ((self.play.strength * 127.0).round() as u8).max(1);
        ui.monospace(format!("Vel {vel}"));
        if let Some(i) = over {
            hit.on_hover_text(format!(
                "Play at velocity {} · Drag to play a run",
                ((i + 1) * 127 + 4) / STEPS
            ));
        }
    }
    fn snare_controls(&mut self, ui: &mut Ui, id: usize) {
        use surface::Buzz;
        let sticks = self.kit.pieces[id].brush_span().is_none();
        if !sticks && matches!(self.play.stroke, Stroke::Buzz(_)) {
            self.play.stroke = Stroke::Surface;
        }
        self.stroke_button(ui, Stroke::Rimshot, "Rimshot");
        self.stroke_button(ui, Stroke::CrossStick, "Side stick");
        if sticks {
            ui.separator();
            ui.label("Buzz")
                .on_hover_text("One press with several rebounds at the last strike position.");
            self.stroke_button(ui, Stroke::Buzz(Buzz::Short), "Short");
            self.stroke_button(ui, Stroke::Buzz(Buzz::Medium), "Medium");
            self.stroke_button(ui, Stroke::Buzz(Buzz::Long), "Long");
        }
        ui.separator();
        controls::strainer(ui, &mut self.kit.pieces[id]);
    }
    fn stroke_button(&mut self, ui: &mut Ui, stroke: Stroke, title: &str) -> egui::Response {
        let response = ui.selectable_label(self.play.stroke == stroke, title);
        if response.clicked() {
            self.play.stroke = stroke;
            self.trigger(self.play.repeat());
        }
        response
    }

    fn strike_positions(&mut self, ui: &mut Ui, piece: Piece) {
        let i = self.play.selected;
        let role = piece.role(i);
        let start = if metal(role) {
            piece.plate.bell * 0.55
        } else {
            0.1
        };
        for r in [start, 0.52, 0.94] {
            if metal(role) && r == 0. {
                continue;
            }
            let zone = stage::zone(i, r, piece);
            if ui
                .selectable_label(
                    matches!(self.play.stroke, Stroke::Surface | Stroke::Shoulder)
                        && stage::zone(i, self.play.radius[i], piece) == zone,
                    zone,
                )
                .clicked()
            {
                self.play.radius[i] = r;
                self.strike();
            }
        }
    }
    pub(super) fn perform_and_drawer_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Strike · Space").clicked() {
                self.trigger(self.play.repeat());
            }
            let i = self.play.selected;
            let role = self.kit.role(i);
            let damp = if metal(role) { "Grab" } else { "Damp" };
            if ui.button(damp).clicked() {
                self.trigger(Action::Choke(i));
            }
            let piece = self.playing_kit().pieces[i];
            if let Some(b) = piece.build
                && b.family.zones() > 1
            {
                self.regions(ui, b);
            } else {
                self.strike_positions(ui, piece);
                match role {
                    KICK if self.kit.second_kick().is_none() => {
                        self.stroke_button(ui, Stroke::SecondPedal, "Second pedal")
                            .on_hover_text("Strike the opposite side of the same head. The first beater can stay buried.");
                    }
                    SNARE => self.snare_controls(ui, i),
                    HAT => self.pedal_controls(ui, i),
                    _ => {}
                }
            }
            if self.play.grips[i] != 0 {
                ui.colored_label(
                    trace_color(ui, GOLD),
                    format!("Grip {}", self.play.grips[i]),
                );
            }
            if ui
                .checkbox(&mut self.pad_view.follow, "Follow pads")
                .on_hover_text("Auto-select the last MIDI pad played.")
                .changed()
                && self.pad_view.follow
            {
                self.midi_on = true;
            }
            ui.separator();
            for (tab, label) in [
                (BottomDrawer::Motion, "3D Motion"),
                (BottomDrawer::Spectrum, "Spectrum"),
                (BottomDrawer::Rings, "Ring Check"),
                (BottomDrawer::Meters, "Modes & Meters"),
                (
                    BottomDrawer::Takes,
                    if self.takes.has_any() {
                        "Takes •"
                    } else {
                        "Takes"
                    },
                ),
            ] {
                let active = self.drawer == tab;
                if ui.selectable_label(active, label).clicked() {
                    self.drawer = if active { BottomDrawer::None } else { tab };
                }
            }
            if self.drawer != BottomDrawer::None
                && ui
                    .button(if self.drawer_expanded {
                        "Compact ▾"
                    } else {
                        "Expand ▴"
                    })
                    .on_hover_text("Toggle drawer height")
                    .clicked()
            {
                self.drawer_expanded = !self.drawer_expanded;
            }
        });
    }
    fn scope(&self, ui: &mut Ui, h: f32) {
        ui.horizontal(|ui| {
            ui.strong("Output  ·  2 s");
            for (i, label, color) in [(0, "L", AQUA), (1, "R", GOLD)] {
                let peak = self.audio.peaks.iter().map(|s| s.sent[i]).fold(0f32, f32::max);
                ui.colored_label(
                    trace_color(ui, color),
                    if peak > 1e-4 {
                        format!("{label}  {:.1} dBFS", db(peak))
                    } else {
                        format!("{label}  —")
                    },
                );
            }
            let pre = self.audio.peaks.iter().map(|s| s.pre).fold(0f32, f32::max);
            if pre > 1. {
                ui.colored_label(ui.visuals().warn_fg_color, format!("Pre  +{:.1} dBFS", db(pre)))
                    .on_hover_text("Peak before output protection in the last two seconds. Lower the master fader for more headroom.");
            }
        });
        let (rect, _) = graph(ui, h);
        let painter = ui.painter_at(rect);
        let top = if self
            .audio
            .peaks
            .iter()
            .any(|s| s.sent[0].max(s.sent[1]) > 1.)
        {
            12.
        } else {
            0.
        };
        let y = |v: f32| {
            rect.bottom() - 10. - (rect.height() - 20.) * ((v + 60.) / (60. + top)).clamp(0., 1.)
        };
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
                        y(db(v.sent[i])),
                    )
                })
                .collect();
            painter.add(egui::Shape::line(points, (1.5, trace_color(ui, color))));
        }
    }
    fn response(&mut self, ui: &mut Ui, h: f32) {
        let i = self.play.selected;
        let comparison = self.other.as_ref().filter(|k| k.kit.has(i)).and_then(|k| {
            let p = k.kit.pieces[i];
            let plate = if let Some(d) = k.designs.get(&i).filter(|d| d.enabled) {
                Some(self.builder.lookup(i, p, d)?)
            } else {
                None
            };
            Some((p, plate))
        });
        ui.horizontal_wrapped(|ui| {
            ui.strong("Resonances");
            ui.weak("Mode strength · Hz");
            if comparison.is_some() {
                ui.colored_label(
                    trace_color(ui, GOLD),
                    if self.b { "A reference" } else { "B reference" },
                );
            }
        });
        let (rect, r) = graph(ui, h);
        if !ui.is_rect_visible(rect) {
            return;
        }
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
        let bars = |modes: &[(f32, f32)], col, offset| {
            for &(hz, amp) in modes {
                let x = at(hz) + offset;
                let h = amp.sqrt() * (rect.height() - 31.);
                let y = rect.bottom() - 23.;
                p.vline(x, y - h..=y, (3., trace_color(ui, col)));
                if r.hover_pos().is_some_and(|v| (v.x - x).abs() < 4.) {
                    r.clone().on_hover_text(format!("{hz:.1} Hz"));
                }
            }
        };
        if let Some((piece, plate)) = comparison {
            bars(
                self.resonances[usize::from(!self.b)].bars(i, piece, plate),
                GOLD,
                -3.,
            );
        }
        bars(
            self.resonances[usize::from(self.b)].bars(
                i,
                self.kit.pieces[i],
                self.builder.plates.get(i),
            ),
            AQUA,
            0.,
        );
    }
    pub(super) fn kit_view(&mut self, ui: &mut Ui, height: f32, setup: &Setup, reference: f32) {
        let total = ui.available_width();
        let inspector_w = (total * 0.32).clamp(340., 440.).min(total * 0.45);
        split_right(ui, height - 4., inspector_w, |main, inspector| {
            self.transport(main);
            let avail = main.available_height();
            if self.drawer == BottomDrawer::None {
                self.stage_3d(main, (avail - 38.).max(260.));
                self.perform_and_drawer_bar(main);
            } else {
                let stage_frac = if self.drawer_expanded { 0.36 } else { 0.56 };
                let stage_h = ((avail - 46.) * stage_frac).max(200.);
                let drawer_h = (avail - stage_h - 46.).max(210.);
                self.stage_3d(main, stage_h);
                self.perform_and_drawer_bar(main);
                egui::Frame::new()
                    .fill(plot_bg(main))
                    .corner_radius(8.0)
                    .stroke(main.visuals().widgets.noninteractive.bg_stroke)
                    .inner_margin(egui::Margin::same(8))
                    .show(main, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.set_min_height((drawer_h - 16.).max(160.));
                        let inner_h = (drawer_h - 20.).max(160.);
                        match self.drawer {
                            BottomDrawer::None => {}
                            BottomDrawer::Motion => self.motion_drawer_view(ui, inner_h),
                            BottomDrawer::Spectrum => {
                                if self.analysis.spectrum(ui, self.play, &mut self.kit) {
                                    self.trigger(self.play.repeat());
                                }
                            }
                            BottomDrawer::Rings => self.ring_check_view(ui, inner_h),
                            BottomDrawer::Meters => {
                                if ui.available_width() >= 760. {
                                    let ch = (inner_h - 28.).max(120.);
                                    ui.columns(2, |cols| {
                                        self.response(&mut cols[0], ch);
                                        self.scope(&mut cols[1], ch);
                                    });
                                } else {
                                    let ch = ((inner_h - 56.) * 0.5).max(100.);
                                    self.response(ui, ch);
                                    self.scope(ui, ch);
                                }
                            }
                            BottomDrawer::Takes => {
                                self.takes.drawer_ui(
                                    ui,
                                    &mut self.audio,
                                    self.b as usize,
                                    &mut self.play.looping,
                                );
                            }
                        }
                    });
            }
            self.inspector(inspector, setup, reference);
        });
    }
    fn receive_events(&mut self, ui: &mut Ui) {
        self.receive_recording(ui);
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
        if self.audio.poll() || self.play.looping || self.midi_on {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
    }

    pub(in crate::tools::live_audio) fn show(
        &mut self,
        ui: &mut Ui,
        setup: &Setup,
        reference: f32,
    ) {
        let area = ui.available_rect_before_wrap();
        self.receive_events(ui);
        ui.spacing_mut().interact_size.y = 26.;
        ui.spacing_mut().item_spacing = vec2(7., 5.);
        let previous = self.kit.present;
        self.header(ui);
        if self.kit.present != previous {
            self.reconcile_layout();
        }
        let priority = self.design_priority();
        self.builder.update(
            ui.ctx(),
            &self.kit,
            &self.library.designs,
            priority,
            self.desk == Desk::Cymbals && !self.pad_view.visible,
        );
        self.motion.capture(
            self.play.selected,
            self.kit.pieces[self.play.selected],
            &mut self.audio,
            &self.builder.plates,
        );
        self.analysis.collect(self.play.selected, &mut self.audio);
        let height = ui.available_height().clamp(610., 2000.);
        if self.pad_view.visible {
            self.tuner.stop();
            self.mapping_view(ui);
        } else {
            match self.desk {
                Desk::Kit => {
                    self.kit_view(ui, height, setup, reference);
                    // Advance only after the mesh, force and waveform share one sample.
                    self.motion.advance_replay(ui);
                }
                Desk::Mixer => self.mixer(ui, height),
                Desk::Cymbals => {
                    self.cymbal_design(ui);
                    self.motion.advance_replay(ui);
                }
                Desk::Room => self.room_view(ui, reference),
            }
        }
        if self.page != 1 || self.desk != Desk::Kit {
            self.tuner.stop();
        }
        self.analysis
            .overlay(ui, area, !self.pad_view.visible && self.desk == Desk::Kit);
        self.send_performance(None);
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
                self.library
                    .title_with(&other.name, &other.kit, &other.designs)
            } else {
                "Start with a copy of the current setup".into()
            };
            let can_swap = !self.takes.recording_active();
            let resp = ui
                .add_enabled(can_swap, egui::Button::new(name).selected(self.b == b))
                .on_hover_text(if can_swap {
                    title
                } else {
                    "Finish or cancel recording before switching A/B".into()
                });
            if resp.clicked() && self.b != b {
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
        self.analysis.stop();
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
        for (desk, label, tip) in [
            (Desk::Kit, "Stage", "Play, arrange, and tune the kit in 3D"),
            (
                Desk::Cymbals,
                "Craft",
                "Shape a cymbal, cut holes, paint hammer marks and explore its modes",
            ),
            (
                Desk::Mixer,
                "Mixer",
                "Mix the channels, set bleed and adjust compression",
            ),
            (
                Desk::Room,
                "Room",
                "Place microphones and trace reflection paths and standing waves",
            ),
        ] {
            if ui
                .selectable_label(self.desk == desk && !self.pad_view.visible, label)
                .on_hover_text(tip)
                .clicked()
            {
                self.pad_view.visible = false;
                self.desk = desk;
                match desk {
                    Desk::Cymbals => self.design_metal(self.play.selected),
                    Desk::Mixer => {
                        self.mix_channel = self.play.selected;
                        self.play.solo = 0;
                    }
                    _ => {}
                }
            }
        }
        if (self.play.solos != 0 || self.play.solo != 0 || self.room.solo_mic)
            && ui.button("Clear solo").clicked()
        {
            self.room.solo_mic = false;
            self.play.solos = 0;
            self.play.solo = 0;
        }
    }
}

pub(super) fn split_right(
    ui: &mut Ui,
    height: f32,
    inspector_w: f32,
    contents: impl FnOnce(&mut Ui, &mut Ui),
) {
    let total = ui.available_width();
    let gap = 18.;
    let right_w = inspector_w.min(total * 0.45);
    let left_w = (total - right_w - gap).max(200.);
    let (area, _) = ui.allocate_exact_size(vec2(total, height.max(150.)), egui::Sense::hover());
    let pane = |ui: &mut Ui, id: &str, rect: egui::Rect| {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect));
        child.set_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
        child
    };
    let mut left = pane(ui, "main_pane", area.with_max_x(area.left() + left_w));
    let mut right = pane(
        ui,
        "inspector_pane",
        area.with_min_x(area.left() + left_w + gap),
    );
    ui.painter().vline(
        area.left() + left_w + gap * 0.5,
        area.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    let scroll = || {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
    };
    scroll().show(&mut left, |main| {
        main.set_min_width(main.available_width());
        scroll().show(&mut right, |insp| {
            insp.set_min_width(insp.available_width());
            contents(main, insp);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_renders_all_desks_drawers_and_inspectors_without_kit_mutation() {
        let mut d = Drums::default();
        let saved = d.kit;
        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);
        let setup = Setup::default();

        let render = |d: &mut Drums, size: [f32; 2]| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(size[0], size[1]),
                    )),
                    ..Default::default()
                },
                |ui| d.show(ui, &setup, 440.),
            );
            out.textures_delta.clear();
        };

        for size in [[1150., 740.], [1680., 980.]] {
            d.pad_view.visible = false;
            d.desk = Desk::Kit;
            d.select(SNARE);
            for mode in [stage3d::StageMode::Play, stage3d::StageMode::Arrange] {
                d.camera3d.mode = mode;
                for drawer in [
                    BottomDrawer::None,
                    BottomDrawer::Motion,
                    BottomDrawer::Spectrum,
                    BottomDrawer::Rings,
                    BottomDrawer::Meters,
                    BottomDrawer::Takes,
                ] {
                    d.drawer = drawer;
                    for page in [0, 1, 2] {
                        d.page = page;
                        render(&mut d, size);
                        assert!(saved == d.kit, "Kit mutated on Stage");
                    }
                }
            }

            d.drawer = BottomDrawer::None;
            d.desk = Desk::Cymbals;
            d.design_metal(CRASH);
            for view in [
                design::CraftView::Metal,
                design::CraftView::DualModes,
                design::CraftView::Motion3D,
            ] {
                d.designer.view = view;
                render(&mut d, size);
                assert!(saved == d.kit, "Kit mutated on Craft");
            }

            d.desk = Desk::Mixer;
            for ch in [SNARE, OVERHEAD, ROOM, MASTER] {
                d.mix_channel = ch;
                for tab in 0..3 {
                    d.mix_tab = tab;
                    render(&mut d, size);
                    assert!(saved == d.kit, "Kit mutated on Mixer");
                }
            }

            d.desk = Desk::Room;
            for tab in [
                space::Tab::Place,
                space::Tab::Paths,
                space::Tab::Modes,
                space::Tab::Room,
            ] {
                d.room.tab = tab;
                render(&mut d, size);
                assert!(saved == d.kit, "Kit mutated on Room");
            }

            d.pad_view.visible = true;
            render(&mut d, size);
            assert!(saved == d.kit, "Kit mutated on Pad mapping");
            d.pad_view.visible = false;
        }
    }
}
