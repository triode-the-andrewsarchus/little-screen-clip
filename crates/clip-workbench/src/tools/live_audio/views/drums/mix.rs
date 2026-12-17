//! Close-mic strips are destinations. Muting one must leave all other
//! microphones (including their spill) and the acoustic kit untouched.
use super::super::mixer::Strip;
use super::*;
use controls::slider;
use egui::ScrollArea;

fn name(i: usize) -> &'static str {
    match i {
        OVERHEAD => "Overheads",
        ROOM => "Room",
        MASTER => "Master",
        _ => NAMES[i],
    }
}
fn color(i: usize) -> Color32 {
    match i {
        OVERHEAD | ROOM => BLUE,
        MASTER => GOLD,
        _ if metal(i) => GOLD,
        _ => AQUA,
    }
}
fn bank(percussion: bool) -> std::ops::Range<usize> {
    if percussion { TIMP..N } else { 0..TIMP }
}
impl Drums {
    pub fn mixer(&mut self, ui: &mut Ui, height: f32) {
        self.transport(ui);
        let h = (height - 45.).max(510.);
        crate::tools::layout::split(
            ui,
            h,
            (ui.available_width() * 0.21).clamp(342., 445.),
            |left, right| {
                self.mix_inspector(left);
                self.channel_bank(right, h);
            },
        );
    }
    fn channel_bank(&mut self, ui: &mut Ui, h: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.kit.mono, "Mono");
            ui.checkbox(&mut self.kit.align, "Align first arrival");
            ui.separator();
            if ui.button("Clear mutes").clicked() {
                for c in &mut self.kit.channels {
                    c.mute = false;
                }
            }
            if ui.button("Reset faders").clicked() {
                for c in &mut self.kit.channels {
                    c.trim = 0.;
                }
            }
            ui.separator();
            ui.weak("Solo listens to the mic, including bleed.");
        });
        let bank = bank(self.play.percussion);
        let count = bank.len() + 3;
        let gap = if ui.available_width() < 120. * count as f32 {
            3.
        } else {
            6.
        };
        let width = ((ui.available_width() + gap) / count as f32 - gap).clamp(91., 202.);
        let rail = (h * 0.55 - 105.).clamp(175., 620.);
        ScrollArea::horizontal()
            .id_salt("drum_console")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.horizontal_top(|ui| {
                    for i in bank.chain(OVERHEAD..CHANNELS) {
                        ui.push_id(i, |ui| {
                            let active = self.mix_channel == i;
                            let ink = trace_color(ui, color(i));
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
        let h = (ui.available_height() - 35.).clamp(120., 350.);
        self.scope(ui, h);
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
        let mut strip = Strip::new(name(i), &mut channel.trim, &self.audio.meters[i]);
        strip.max = 12.;
        strip.show(ui, h, color(i));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 5.;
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
        let label = if i < N { "Pan" } else { "Balance" };
        ui.monospace(format!("{label} {:+.0}", channel.pan * 100.));
        if i < N && ui.button("Strike").clicked() {
            self.select(i);
            self.strike();
        }
    }
    fn mix_inspector(&mut self, ui: &mut Ui) {
        let id = self.mix_channel;
        ui.heading(name(id));
        if id < N {
            let p = &mut self.kit.pieces[id];
            let base = Kit::default().pieces[id];
            panel(ui, "Microphones", color(id), |ui| {
                slider(ui, "Top", &mut p.level, 0., 1., base.level, "");
                slider(ui, "Under", &mut p.bottom, 0., 1., base.bottom, "");
                ui.checkbox(&mut p.invert, "Reverse under polarity");
                if ui.button("Place microphones").clicked() {
                    self.mix_mode = false;
                    self.page = 2;
                    self.motion.show_mics = true;
                }
            });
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
        if id < N {
            panel(ui, "Pickup in other mics", BLUE, |ui| {
                slider(ui, "Overheads", &mut channel.overhead, 0., 1., 1., "");
                slider(ui, "Room", &mut channel.room, 0., 1., 1., "");
            });
            panel(ui, "Bleed into this mic", GOLD, |ui| {
                slider(ui, "Kit bleed", &mut self.kit.bleed, 0., 1., 0.08, "");
                ui.horizontal(|ui| {
                    if ui.button("All").clicked() {
                        channel.spill.fill(1.);
                    }
                    if ui.button("None").clicked() {
                        channel.spill.fill(0.);
                    }
                });
                for src in bank(self.play.percussion).filter(|&i| i != id) {
                    slider(ui, name(src), &mut channel.spill[src], 0., 1., 1., "");
                }
            });
        }
    }
    fn bus_controls(&mut self, ui: &mut Ui, i: usize) {
        let k = &mut self.kit;
        panel(ui, "Pickup", BLUE, |ui| {
            if i != ROOM {
                slider(ui, "Overheads", &mut k.overhead, 0., 1., 0.45, "");
                slider(ui, "Height", &mut k.height, 40., 250., 120., " cm");
                slider(ui, "Spacing", &mut k.spread, 0., 240., 90., " cm");
            }
            if i != OVERHEAD {
                slider(ui, "Room", &mut k.room, 0., 1., 0.19, "");
            }
        });
    }
}
