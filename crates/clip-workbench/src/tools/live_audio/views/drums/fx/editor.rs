use super::super::controls::slider;
use super::*;
use egui::Ui;
impl Chain {
    pub fn edit(&mut self, ui: &mut Ui, id: usize) {
        ui.push_id(("drum-inserts", id), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.toggle_value(&mut self.bypass, "Bypass FX");
                ui.menu_button("Chains", |ui| {
                    for (name, slots) in [
                        ("Gated room", Self::gated().slots),
                        (
                            "Tape slapback",
                            [Tape.insert(), Dub.insert(), Empty.insert(), Empty.insert()],
                        ),
                        (
                            "Shimmering mallets",
                            [
                                Chorus.insert(),
                                Hall.insert(),
                                Empty.insert(),
                                Empty.insert(),
                            ],
                        ),
                        (
                            "Parallel crunch",
                            [
                                Bands.insert(),
                                Valve.insert(),
                                Limit.insert(),
                                Empty.insert(),
                            ],
                        ),
                        ("Clear inserts", [Insert::default(); SLOTS]),
                    ] {
                        if ui.button(name).clicked() {
                            self.slots = slots;
                            self.bypass = false;
                            ui.close();
                        }
                    }
                });
            });
            let key = ui.scope_id().with("open");
            let mut focus = ui.data(|d| d.get_temp::<usize>(key)).unwrap_or(0);
            for i in 0..SLOTS {
                let slot = &mut self.slots[i];
                let mut dest = i;
                ui.push_id(i, |ui| {
                    ui.horizontal(|ui| {
                        if slot.effect != Empty {
                            let mut enabled = !slot.bypass;
                            if ui
                                .checkbox(&mut enabled, "")
                                .on_hover_text("Enable insert")
                                .changed()
                            {
                                slot.bypass = !enabled;
                            }
                            if ui
                                .selectable_label(focus == i, slot.effect.name())
                                .clicked()
                            {
                                focus = i;
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("×").on_hover_text("Remove").clicked() {
                                        *slot = Insert::default();
                                    }
                                    if ui
                                        .add_enabled(i + 1 < SLOTS, egui::Button::new("↓"))
                                        .on_hover_text("Move later")
                                        .clicked()
                                    {
                                        dest += 1;
                                    }
                                    if ui
                                        .add_enabled(i > 0, egui::Button::new("↑"))
                                        .on_hover_text("Move earlier")
                                        .clicked()
                                    {
                                        dest -= 1;
                                    }
                                },
                            );
                        } else if choose(ui, slot, "+ Insert") {
                            focus = i;
                        }
                    });
                });
                if dest != i {
                    self.slots.swap(i, dest);
                    focus = dest;
                    break;
                }
                if self.slots[i..].iter().all(|s| s.effect == Empty) {
                    break;
                }
            }
            self.slots.sort_by_key(|s| s.effect == Empty);
            let count = self.slots.iter().filter(|s| s.effect != Empty).count();
            if count == 0 {
                return;
            }
            focus = focus.min(count - 1);
            ui.data_mut(|d| d.insert_temp(key, focus));
            let slot = &mut self.slots[focus];
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(slot.effect.name());
                choose(ui, slot, "Replace");
                if ui.button("Reset").clicked() {
                    *slot = slot.effect.insert();
                }
            });
            if matches!(slot.effect, Gate | Trigger) {
                ui.weak("Keyed from the input to the FX chain");
            }
            for (v, &Knob(label, min, max, init, unit)) in
                slot.values.iter_mut().zip(slot.effect.knobs())
            {
                slider(ui, label, v, min, max, init, unit);
            }
            let mut mix = slot.mix * 100.;
            if super::super::controls::guided(
                ui,
                "Mix",
                &mut mix,
                0.0..=100.,
                slot.effect.insert().mix * 100.,
                " %",
                None,
            )
            .changed()
            {
                slot.mix = mix / 100.;
            }
        });
    }
}
fn choose(ui: &mut Ui, slot: &mut Insert, label: &str) -> bool {
    let mut picked = false;
    ui.menu_button(label, |ui| {
        for &(group, list) in GROUPS {
            ui.menu_button(group, |ui| {
                for &effect in list {
                    if ui.button(effect.name()).clicked() {
                        *slot = effect.insert();
                        picked = true;
                        ui.close();
                    }
                }
            });
        }
    });
    picked
}
