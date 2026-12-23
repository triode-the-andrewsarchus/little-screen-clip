//! Close-mic strips are destinations. Muting one must leave all other
//! microphones (including their spill) and the acoustic kit untouched.
use super::super::mixer::Strip;
use super::*;
use controls::slider;
use egui::ScrollArea;

#[derive(Clone, Copy)]
enum MixPreset {
    Studio,
    Bright,
    BigRoom,
    Gated,
}

impl MixPreset {
    // Recall just the desk, leaving the performance, microphone geometry,
    // polarity, pan, bleed, mutes, extra percussion and master intact.
    fn apply(self, kit: &mut Kit) {
        kit.studio_balance();
        kit.room = match self {
            Self::Studio => 0.19,
            Self::Bright => 0.30,
            Self::BigRoom => 0.28,
            Self::Gated => 0.75,
        };
        kit.ambience = match self {
            Self::Studio => Ambience::Modeled,
            Self::Bright => Ambience::Wood,
            Self::BigRoom => Ambience::Wide,
            Self::Gated => Ambience::Modeled,
        };
        for i in kit.bank(false).chain([OVERHEAD, ROOM]) {
            let role = kit.pieces.get(i).map_or(i, |p| p.role(i));
            self.configure(role, &mut kit.channels[i]);
        }
    }

    fn configure(self, role: usize, c: &mut Channel) {
        c.dynamics = Default::default();
        c.inserts = Default::default();
        c.air = 0.;
        c.bass = 0.;
        c.room = 1.;
        c.overhead = 1.;
        // Fader, low cut, low/high shelves, compressor amount and room send.
        let (trim, cut, bass, air, comp, send) = match (self, role) {
            (Self::Bright, OVERHEAD) => (3., 150., 0., 2., 0.2, 1.),
            (Self::Bright, ROOM) => (1., 220., -2., 1., 0.62, 1.),
            (Self::Bright, KICK) => (-2., 37., 0., 6., 0.42, 0.25),
            (Self::Bright, SNARE) => (2., 110., 1., 4., 0.38, 1.),
            (Self::Bright, HAT) => (4., 210., 0., -1., 0.24, 0.3),
            (Self::Bright, CRASH) => (4., 195., 0., 0., 0., 0.7),
            (Self::Gated, OVERHEAD) => (-4., 140., 0., 0., 0., 1.),
            (Self::Gated, ROOM) => {
                c.inserts = fx::Chain::gated();
                (4., 95., -2., 2., 0., 1.)
            }
            (Self::BigRoom, OVERHEAD) => (-2., 220., -2., 0., 0., 1.),
            (Self::BigRoom, ROOM) => (5., 320., -9., -8., 0.42, 1.),
            (Self::BigRoom, KICK) => (0., 35., 1., 6., 0.33, 0.42),
            (Self::BigRoom, SNARE) => {
                c.overhead = 0.48;
                (-4., 210., -5., 1., 0., 1.)
            }
            (Self::Gated, HAT..=CHINA) => {
                c.room = 0.;
                return;
            }
            (Self::BigRoom, HAT..=CHINA) => {
                c.room = 0.24;
                return;
            }
            _ => return,
        };
        c.trim = trim;
        c.low_cut = cut;
        c.bass = bass;
        c.air = air;
        if comp > 0. {
            c.dynamics.enabled = true;
            c.dynamics.amount = comp;
        }
        c.room = send;
    }
}

fn name(pieces: &[Piece; N], i: usize) -> &'static str {
    match i {
        OVERHEAD => "Overheads",
        ROOM => "Room",
        MASTER => "Master",
        _ => pieces[i].label(i),
    }
}
pub(super) fn color(i: usize) -> Color32 {
    match i {
        OVERHEAD | ROOM => BLUE,
        MASTER => GOLD,
        _ if metal(i) => GOLD,
        _ => AQUA,
    }
}
fn reduction_meter(ui: &mut Ui, db: f32, enabled: bool) {
    let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 9.), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 2., ui.visuals().extreme_bg_color);
    let amount = if enabled { db } else { 0. };
    let x = |value: f32| r.right() - r.width() * (value / 18.).clamp(0., 1.);
    p.rect_filled(
        Rect::from_min_max(pos2(x(amount), r.top()), r.max),
        2.,
        trace_color(ui, GOLD),
    );
    for mark in [3., 6., 12.] {
        p.vline(x(mark), r.y_range(), (1., ui.visuals().weak_text_color()));
    }
    res.on_hover_text(format!(
        "Gain reduction  {amount:.1} dB · ticks at 3, 6 and 12 dB"
    ));
}

impl Drums {
    pub fn mixer(&mut self, ui: &mut Ui, height: f32) {
        self.transport(ui);
        let h = (height - 45.).max(510.);
        split_right(
            ui,
            h,
            (ui.available_width() * 0.27).clamp(360., 440.),
            |console, inspector| {
                self.channel_bank(console, h);
                self.mix_inspector(inspector);
            },
        );
    }
    fn mix_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Mix presets", |ui| {
            ui.weak("Kit faders, EQ, FX, compression, sends and room");
            for (preset, name, detail) in [
                (MixPreset::Studio, "Studio", "Adjustable room, clean strips"),
                (
                    MixPreset::Gated,
                    "Gated room · 80s",
                    "Compressed room, short plate and hard cutoff. Try Concert six.",
                ),
                (
                    MixPreset::Bright,
                    "Bright pop",
                    "Short reflections, crisp hats and crash",
                ),
                (
                    MixPreset::BigRoom,
                    "Big backbeat",
                    "Wide snare tail, tight kick",
                ),
            ] {
                if ui.button(name).clicked() {
                    self.undo[self.b as usize].add_undo(&self.library.snapshot(self.kit));
                    preset.apply(&mut self.kit);
                    if matches!(preset, MixPreset::Gated) {
                        self.mix_channel = ROOM;
                    }
                    ui.close();
                }
                ui.weak(detail);
            }
        });
    }
    fn balance_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Balance", |ui| {
            if ui.button("Reset all faders to 0 dB").clicked() {
                for c in &mut self.kit.channels {
                    c.trim = 0.;
                }
                ui.close();
            }
            ui.separator();
            ui.weak("Kit, overhead and room faders + low cuts");
            if ui.button("Studio balance").clicked() {
                self.kit.studio_balance();
                ui.close();
            }
            if ui.button("0 dB · No low cuts").clicked() {
                for i in self.kit.bank(false).chain([OVERHEAD, ROOM]) {
                    let c = &mut self.kit.channels[i];
                    c.trim = 0.;
                    c.low_cut = 0.;
                }
                ui.close();
            }
        });
    }
    fn channel_bank(&mut self, ui: &mut Ui, h: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!self.play.bypass_mics, |ui| {
                ui.add_enabled_ui(!self.kit.mono, |ui| {
                    ui.label("Stereo width");
                    ui.spacing_mut().slider_width = 115.;
                    value_slider(ui, "100%", &mut self.kit.stereo_width, Kit::full_width(), |v| {
                        egui::Slider::new(v, 0.0..=Kit::full_width()).fixed_decimals(0).suffix("%")
                    }).on_hover_text("Try 30% for a tight kit in a full band. Double-click to restore the original microphone spread.");
                });
                ui.checkbox(&mut self.kit.mono, "Mono")
                    .on_hover_text("Fold the master to mono. Uncheck to restore the stereo width.");
                ui.separator();
                ui.checkbox(&mut self.kit.align, "Align first arrival");
            });
            ui.separator();
            if ui.button("Clear mutes").clicked() {
                for c in &mut self.kit.channels {
                    c.mute = false;
                }
            }
            self.mix_menu(ui);
            self.balance_menu(ui);
            ui.separator();
            ui.checkbox(&mut self.play.protect_output, "Protect output")
                .on_hover_text("Soften peaks above −1.4 dBFS on both the mix and raw instruments. Turn off for linear floating-point takes. Levels above 0 dBFS may clip at the playback device.");
            ui.separator();
            let diag_open = !self.mix_hide_diagnostics;
            if ui
                .selectable_label(
                    diag_open,
                    if diag_open {
                        "Diagnostics ▾"
                    } else {
                        "Diagnostics ▸"
                    },
                )
                .on_hover_text("Show or hide phase pair, overhead image and L/R output scope below the console")
                .clicked()
            {
                self.mix_hide_diagnostics = diag_open;
            }
            if self.play.bypass_mics {
                ui.colored_label(
                    trace_color(ui, GOLD),
                    "Raw instruments · Master level and mute are active",
                );
            } else {
                ui.weak("Solo listens to the mic, including bleed.");
            }
        });
        let bank = self.kit.bank(self.play.percussion);
        let count = bank.clone().count() + 3;
        let gap = if ui.available_width() < 120. * count as f32 {
            4.
        } else {
            6.
        };
        let width = ((ui.available_width() + gap) / count as f32 - gap)
            .floor()
            .clamp(94., 202.);
        let rail = if self.mix_hide_diagnostics {
            (h - 140.).clamp(200., 620.)
        } else {
            (h * 0.55 - 105.).clamp(175., 620.)
        };
        ScrollArea::horizontal()
            .id_salt("drum_console")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.horizontal_top(|ui| {
                    for i in bank.chain(OVERHEAD..CHANNELS) {
                        ui.push_id(i, |ui| {
                            let active = self.mix_channel == i;
                            let ink = trace_color(
                                ui,
                                color(self.kit.pieces.get(i).map_or(i, |p| p.role(i))),
                            );
                            let bg = if active {
                                plot_bg(ui).lerp_to_gamma(ink, 0.09)
                            } else {
                                plot_bg(ui)
                            };
                            egui::Frame::new()
                                .fill(bg)
                                .inner_margin(gap)
                                .corner_radius(6.)
                                .show(ui, |ui| {
                                    ui.allocate_ui_with_layout(
                                        vec2(width - gap * 2., 0.),
                                        egui::Layout::top_down(egui::Align::Center),
                                        |ui| {
                                            self.strip(ui, i, rail, active);
                                        },
                                    );
                                });
                        });
                    }
                });
            });
        if !self.mix_hide_diagnostics {
            let dh = (ui.available_height() - 35.).clamp(120., 350.);
            if self.mix_channel <= OVERHEAD {
                ui.columns(2, |cols| {
                    let id = self.mix_channel;
                    if id == OVERHEAD {
                        self.overhead_image(&mut cols[0], dh);
                    } else {
                        self.analysis
                            .pair_view(&mut cols[0], dh, id, &mut self.kit.pieces[id]);
                    }
                    self.scope(&mut cols[1], dh);
                });
            } else {
                self.scope(ui, dh);
            }
        }
    }
    fn strip(&mut self, ui: &mut Ui, i: usize, h: f32, active: bool) {
        if ui
            .selectable_label(active, if i < N { "Edit mic" } else { "Edit bus" })
            .clicked()
        {
            if i < N {
                self.select(i);
            }
            self.mix_channel = i;
        }
        let channel = &mut self.kit.channels[i];
        let mut strip = Strip::new(
            name(&self.kit.pieces, i),
            &mut channel.trim,
            &self.audio.meters[i],
        );
        strip.max = 12.;
        strip.show(
            ui,
            h,
            color(self.kit.pieces.get(i).map_or(i, |p| p.role(i))),
        );
        ui.toggle_value(&mut channel.dynamics.enabled, "Comp")
            .on_hover_text(
                "Stereo compression after EQ, before the fader. Select this channel for settings.",
            );
        reduction_meter(ui, self.audio.reductions[i], channel.dynamics.enabled);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = if ui.available_width() < 82. { 3. } else { 5. };
            ui.toggle_value(&mut channel.mute, "M")
                .on_hover_text("Mute");
            if i != MASTER {
                let mask = 1 << i;
                if ui
                    .selectable_label(self.play.solos & mask != 0, "S")
                    .on_hover_text("Solo this channel")
                    .clicked()
                {
                    self.play.solos ^= mask;
                }
            }
            ui.toggle_value(&mut channel.invert, "Ø")
                .on_hover_text("Invert polarity");
        });
        ui.spacing_mut().slider_width = ui.available_width() - 10.;
        let pan = ui.add(
            egui::Slider::new(&mut channel.pan, -1.0..=1.)
                .show_value(false)
                .trailing_fill(false),
        );
        if clip_ui::sliders::slider_double_clicked(ui, &pan) {
            channel.pan = 0.;
        }
        let label = if i < N {
            "Pan"
        } else if ui.available_width() < 105. {
            "Bal"
        } else {
            "Balance"
        };
        ui.monospace(format!("{label} {:+.0}", channel.pan * 100.));
        if i < N && ui.button("Strike").clicked() {
            if self.mix_channel < N {
                self.mix_channel = i;
            }
            self.select(i);
            self.strike();
        }
    }
    fn mix_inspector(&mut self, ui: &mut Ui) {
        let id = self.mix_channel;
        if id >= N && self.mix_tab == 2 {
            self.mix_tab = 0;
        }
        ui.horizontal_wrapped(|ui| {
            ui.heading(name(&self.kit.pieces, id));
            ui.separator();
            ui.selectable_value(&mut self.mix_tab, 0, "Channel");
            let fx_count = self.kit.channels[id].inserts.active_count();
            let fx_label = if fx_count > 0 {
                format!("FX ({fx_count})")
            } else {
                "FX".to_string()
            };
            ui.selectable_value(&mut self.mix_tab, 1, fx_label);
            if id < N {
                ui.selectable_value(&mut self.mix_tab, 2, "Routing");
            }
        });
        ui.separator();
        match self.mix_tab {
            1 => {
                self.kit.channels[id].inserts.edit(ui, id);
            }
            2 if id < N => self.mix_routing_tab(ui, id),
            _ => self.mix_channel_tab(ui, id),
        }
    }

    fn mix_channel_tab(&mut self, ui: &mut Ui, id: usize) {
        if id < N {
            let geometry = placement::Geometry::new(&self.kit);
            let p = &mut self.kit.pieces[id];
            let base = Kit::default().pieces[p.role(id)];
            let mut place = false;
            panel(ui, "Input & Mics", color(p.role(id)), |ui| {
                if p.role(id) == KICK {
                    pickup::kick_pair(ui, id, p, &geometry);
                }
                let [front, rear] = p.mic_names(id);
                slider(ui, front, &mut p.level, 0., 1., base.level, "");
                slider(ui, rear, &mut p.bottom, 0., 1., base.bottom, "");
                ui.checkbox(
                    &mut p.invert,
                    format!("Reverse {} polarity", rear.to_lowercase()),
                );
                place = ui
                    .button("Place in Room 3D →")
                    .on_hover_text("Inspect and position this mic inside the 3D Room studio")
                    .clicked();
            });
            if place {
                self.select(id);
                self.open_room_mic(placement::Destination::Close(id, false));
                return;
            }
        } else {
            self.bus_controls(ui, id);
        }
        let channel = &mut self.kit.channels[id];
        panel(ui, "Tone", AQUA, |ui| {
            slider(ui, "Low cut", &mut channel.low_cut, 0., 360., 0., " Hz");
            slider(ui, "150 Hz", &mut channel.bass, -12., 12., 0., " dB");
            slider(ui, "6 kHz", &mut channel.air, -12., 12., 0., " dB");
            if ui.button("Flat").clicked() {
                channel.low_cut = 0.;
                channel.bass = 0.;
                channel.air = 0.;
            }
        });
        let comp_sum = if channel.dynamics.enabled {
            format!("Active · -{:.1} dB GR", self.audio.reductions[id])
        } else {
            "Bypassed".to_string()
        };
        let gr = self.audio.reductions[id];
        controls::section(
            ui,
            ("mix-comp", id),
            "Compressor",
            &comp_sum,
            GOLD,
            channel.dynamics.enabled,
            |ui| {
                let c = &mut channel.dynamics;
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut c.enabled, "Enabled")
                        .on_hover_text("Bypass or engage compression for this channel");
                    ui.monospace(format!(
                        "Reduction  {:.1} dB",
                        if c.enabled { gr } else { 0. }
                    ));
                });
                reduction_meter(ui, gr, c.enabled);
                if c.enabled {
                    super::super::dynamics::settings_panel(ui, c, false);
                }
            },
        );
    }

    fn mix_routing_tab(&mut self, ui: &mut Ui, id: usize) {
        let sources = self.kit.bank(self.play.percussion);
        let names: [_; N] = std::array::from_fn(|i| name(&self.kit.pieces, i));
        let channel = &mut self.kit.channels[id];
        panel(ui, "Bus Sends", BLUE, |ui| {
            slider(ui, "Overheads", &mut channel.overhead, 0., 1., 1., "");
            slider(ui, "Room", &mut channel.room, 0., 1., 1., "");
        });
        panel(ui, "Global Kit Bleed", GOLD, |ui| {
            slider(
                ui,
                "Kit bleed",
                &mut self.kit.bleed,
                0.,
                1.,
                Kit::MIC_BLEED,
                "",
            );
            ui.weak("Applies to all close mics across the kit.");
        });
        panel(ui, "Spill into this mic", AQUA, |ui| {
            ui.horizontal(|ui| {
                if ui.button("All").clicked() {
                    self.kit.channels[id].spill.fill(1.);
                }
                if ui.button("None").clicked() {
                    self.kit.channels[id].spill.fill(0.);
                }
            });
            for src in sources.filter(|&i| i != id) {
                slider(
                    ui,
                    names[src],
                    &mut self.kit.channels[id].spill[src],
                    0.,
                    1.,
                    1.,
                    "",
                );
            }
        });
    }

    fn bus_controls(&mut self, ui: &mut Ui, i: usize) {
        if i == ROOM {
            self.room_panel(ui);
            return;
        }
        if i == MASTER {
            panel(ui, "Master Bus", GOLD, |ui| {
                slider(ui, "Overheads", &mut self.kit.overhead, 0., 1., 0.45, "");
                slider(ui, "Room", &mut self.kit.room, 0., 1., 0.19, "");
                ui.add_enabled_ui(!self.play.bypass_mics && !self.kit.mono, |ui| {
                    ui.label("Stereo width");
                    value_slider(
                        ui,
                        "100%",
                        &mut self.kit.stereo_width,
                        Kit::full_width(),
                        |v| {
                            egui::Slider::new(v, 0.0..=Kit::full_width())
                                .fixed_decimals(0)
                                .suffix("%")
                        },
                    );
                });
                ui.checkbox(&mut self.kit.mono, "Mono");
                ui.checkbox(&mut self.play.protect_output, "Protect output");
            });
            return;
        }
        let mut jump_oh = false;
        panel(ui, "Overheads Pair", BLUE, |ui| {
            slider(ui, "Overheads", &mut self.kit.overhead, 0., 1., 0.45, "");
            controls::overheads(ui, &mut self.kit, self.play.selected);
            jump_oh = ui
                .button("Place in Room 3D →")
                .on_hover_text("Inspect overhead placement and reflections in 3D Room")
                .clicked();
        });
        if jump_oh {
            self.open_room_mic(placement::Destination::Overhead(0));
        }
    }
}

impl Drums {
    fn room_panel(&mut self, ui: &mut Ui) {
        let mut open_room = false;
        panel(ui, "Room Mics", BLUE, |ui| {
            let source = &mut self.kit.ambience;
            egui::ComboBox::from_id_salt("drum-space")
                .width(ui.available_width())
                .selected_text(source.label())
                .show_ui(ui, |ui| {
                    for (space, name) in Ambience::ALL {
                        ui.selectable_value(source, space, name);
                    }
                });
            let note = match source {
                Ambience::Modeled => "Move the microphones and change the room dimensions.",
                Ambience::Wood => "Open air · short reflections among trees",
                Ambience::Wide => "Wide stereo pair · church floor",
                Ambience::Balcony => "Distant balcony pair · longer reflections",
            };
            ui.weak(note).on_hover_text("Recorded spaces use a fixed stereo pair from OpenAIR, University of York. Each instrument sends to the same position.");
            slider(ui, "Room level", &mut self.kit.room, 0., 1., 0.19, "");
            open_room = ui.button("Open Room 3D Studio →").clicked();
        });
        if open_room {
            self.open_room_mic(placement::Destination::Room(0));
            return;
        }
        if self.kit.ambience != Ambience::Modeled {
            return;
        }
        let ids: Vec<usize> = self.kit.bank(self.play.percussion).collect();
        let geometry = placement::Geometry::new(&self.kit);
        let summary = format!(
            "{:.1}×{:.1}×{:.1} m",
            self.kit.space.width, self.kit.space.depth, self.kit.space.ceiling
        );
        controls::section(
            ui,
            "mix-quick-room",
            "Quick Room Setup",
            &summary,
            BLUE,
            false,
            |ui| {
                space::preset(ui, &mut self.kit.space);
                space::quality(ui, &mut self.kit.space);
                if space::mount(ui, &mut self.kit, placement::Pair::Room) {
                    space::pair_positions(
                        ui,
                        &mut self.kit,
                        self.play.selected,
                        placement::Pair::Room,
                    );
                } else {
                    let s = &mut self.kit.space;
                    room_plan(
                        &self.kit.pieces,
                        ui,
                        s,
                        self.play.selected,
                        &geometry,
                        ids.into_iter(),
                        self.kit.placement.room_yaw,
                    );
                    space::room_bar(ui, s);
                }
                let s = &mut self.kit.space;
                space::dimensions(ui, s);
                space::decay(ui, s);
                space::surfaces(ui, s);
            },
        );
    }
}

fn room_plan(
    pieces: &[Piece; N],
    ui: &mut Ui,
    s: &mut Room,
    selected: usize,
    geometry: &placement::Geometry,
    ids: impl Iterator<Item = usize>,
    yaw: f32,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 209.), Sense::hover());
    let p = ui.painter_at(rect);
    let scale = ((rect.width() - 12.) / s.width).min((rect.height() - 14.) / s.depth);
    let walls = Rect::from_center_size(rect.center(), vec2(s.width, s.depth) * scale);
    p.rect_filled(walls.expand(2.), 3., ui.visuals().weak_text_color());
    p.rect_filled(walls, 1., plot_bg(ui));
    let pos = |v: placement::Point| walls.left_bottom() + vec2(v.x, -v.y) * scale;
    if yaw == 0. {
        let hit = ui.interact(
            walls,
            ui.scope_id().with("room-pair"),
            Sense::click_and_drag(),
        );
        if let Some(pt) = hit.interact_pointer_pos() {
            let offset = (pt - walls.min) / scale;
            s.distance = (s.depth - offset.y - geometry.bounds.origin.y).clamp(0.9, s.depth - 1.7);
            s.spacing = (2.
                * (offset.x - 0.5 * (geometry.room[0].position.x + geometry.room[1].position.x)))
                .abs()
                .min(s.width - 0.5);
        }
        hit.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(
            "Drag either room mic to set distance and spacing. The other mic mirrors it.",
        );
    } else {
        ui.weak(format!(
            "2D drag locked while Room yaw = {yaw:.0}° (reset or edit in Room 3D)"
        ));
    }
    for i in ids {
        let point = pos(geometry.instruments[i].anchor);
        let radius = (geometry.instruments[i].radius * scale).max(2.);
        p.circle_filled(
            point,
            radius,
            trace_color(ui, color(geometry.instruments[i].role)).gamma_multiply(0.67),
        );
        if i == selected {
            p.circle_stroke(point, radius + 1., (1., ui.visuals().text_color()));
        }
    }
    let source = geometry.instruments[selected].anchor;
    let pair = geometry.room.map(|c| c.position);
    let ms = [0, 1].map(|side| {
        let mic = pair[side];
        let tip = pos(mic);
        p.line_segment(
            [pos(source), tip],
            (1., trace_color(ui, AQUA).gamma_multiply(0.55)),
        );
        p.circle_filled(tip, 7., trace_color(ui, AQUA));
        p.circle_stroke(tip, 7., (1., plot_bg(ui)));
        if (pair[0] - pair[1]).norm() * scale > 14. {
            p.text(
                tip,
                egui::Align2::CENTER_CENTER,
                ["L", "R"][side],
                egui::FontId::monospace(11.),
                plot_bg(ui),
            );
        }
        placement::milliseconds((mic - source).norm())
    });
    ui.weak(format!(
        "{} → L {:.1} ms   R {:.1} ms",
        name(pieces, selected),
        ms[0],
        ms[1]
    ));
}

impl Drums {
    fn overhead_image(&mut self, ui: &mut Ui, h: f32) {
        ui.horizontal(|ui| {
            ui.strong("Overhead image");
            ui.weak("Click a row to strike");
        });
        let (rect, _) = graph(ui, h);
        let p = ui.painter_at(rect);
        let ids = self.kit.bank(self.play.percussion);
        let row = rect.height() / (ids.clone().count() + 1) as f32;
        let width = (rect.width() - 100.) * 0.5;
        let x = rect.left() + 98.;
        let half = (width - 92.) * 0.5;
        // The microphones cannot differ in path length by more than
        // their separation. Keep near-coincident delays visible.
        let geometry = placement::Geometry::new(&self.kit);
        let [left, right] = geometry.overhead.map(|c| c.position);
        let limit_ms = placement::milliseconds((left - right).norm()).max(0.1);
        let font = FontId::proportional(row.clamp(10., 14.));
        let label = ui.visuals().text_color();
        for (column, title) in ["Earlier mic", "Stronger mic"].into_iter().enumerate() {
            let center = pos2(
                x + width * column as f32 + 8. + half,
                rect.top() + row * 0.5,
            );
            p.text(center, Align2::CENTER_CENTER, title, font.clone(), label);
            for (side, name, ink) in [(-1., "L", AQUA), (1., "R", GOLD)] {
                p.text(
                    center + vec2(side * half, 0.),
                    Align2::CENTER_CENTER,
                    name,
                    font.clone(),
                    trace_color(ui, ink),
                );
            }
        }
        for (n, id) in ids.enumerate() {
            let top = rect.top() + (n + 1) as f32 * row;
            let area = egui::Rect::from_min_size(pos2(rect.left(), top), vec2(rect.width(), row));
            let response = ui
                .interact(area, ui.scope_id().with(("overhead-source", id)), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Direct arrivals and geometric level difference before mixing. Ø indicates opposite capsule polarities.");
            if response.clicked() {
                self.select(id);
                self.strike();
            }
            if response.hovered() || self.play.selected == id {
                p.rect_filled(area, 3., ui.visuals().faint_bg_color);
            }
            let [l, r] = geometry.overhead_paths(id);
            let lag = placement::milliseconds(l.distance - r.distance);
            let difference = db(r.gain(1.)) - db(l.gain(1.));
            let y = area.center().y;
            let phase = if l.response * r.response < 0. {
                " Ø"
            } else {
                ""
            };
            p.text(
                pos2(rect.left() + 7., y),
                Align2::LEFT_CENTER,
                format!("{}{phase}", name(&self.kit.pieces, id)),
                font.clone(),
                label,
            );
            for (origin, value, limit, text) in [
                (x, lag, limit_ms, format!("{:.2} ms", lag.abs())),
                (
                    x + width,
                    difference,
                    18.,
                    format!("{:.1} dB", difference.abs()),
                ),
            ] {
                let mid = origin + 8. + half;
                let point = mid + half * (value / limit).clamp(-1., 1.);
                let ink = trace_color(ui, if value < 0. { AQUA } else { GOLD });
                p.hline(mid - half..=mid + half, y, (1., plot_grid(ui)));
                p.vline(mid, y - 5.0..=y + 5., (1., plot_grid(ui)));
                p.line_segment([pos2(mid, y), pos2(point, y)], (3., ink));
                p.circle_filled(
                    pos2(point, y),
                    3.,
                    if value.abs() < 0.005 { label } else { ink },
                );
                p.text(
                    pos2(origin + width - 12., y),
                    Align2::RIGHT_CENTER,
                    text,
                    FontId::monospace(row.clamp(10., 12.)),
                    label,
                );
            }
        }
    }
}

#[test]
fn mix_recalls_are_repeatable_and_keep_the_players_mic_setup() {
    let mut k = Kit::preset(1);
    k.channels[MASTER].trim = -6.;
    k.channels[TAIKO].dynamics.enabled = true;
    k.channels[OVERHEAD].mute = true;
    k.channels[KICK].spill[SNARE] = 0.3;
    k.channels[SNARE].pan = 0.2;
    k.channels[SNARE].invert = true;
    let original = k;
    MixPreset::BigRoom.apply(&mut k);
    let wide = k;
    assert!(wide.valid() && wide != original);
    MixPreset::Bright.apply(&mut k);
    assert!(k.valid() && k != wide);
    MixPreset::BigRoom.apply(&mut k);
    assert!(k == wide);
    MixPreset::Studio.apply(&mut k);
    assert!(k == original);
}
