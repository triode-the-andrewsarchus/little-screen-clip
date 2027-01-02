//! One vertical chain per track. Navigation scrolls to a stable slot id.
//! Reordering is a separate operation and cannot cross the instrument sum.
mod controls;
mod editor;
mod input;
mod load;
mod windows;
use super::{Ink, Studio, files::Purpose};
use crate::icons::Icon;
use clip_timeline::{Id, Slot, Track};
use egui::{Align, Context, RichText, Ui};
pub(super) use load::Choose;
use std::{collections::BTreeMap, time::Duration};

#[derive(Default)]
pub(super) struct Rack {
    tiles: BTreeMap<Id, Tile>,
    focus: BTreeMap<Id, Id>,
    center: Option<Id>,
    pub(super) lane: Option<(Id, Id, u32)>,
    probe: Option<load::Probe>,
}

#[derive(Default)]
struct Tile {
    folded: bool,
    window: windows::Window,
    controls: controls::Controls,
}

impl Rack {
    fn reveal(&mut self, track: Id, id: Id) {
        self.focus.insert(track, id);
        self.center = Some(id);
    }
    fn navigate(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        let index = t
            .rack
            .iter()
            .position(|s| Some(&s.id) == self.focus.get(&t.id))
            .unwrap_or(0);
        if ink
            .icon(ui, Icon::ArrowUp, "Focus previous device", false, index > 0)
            .clicked()
        {
            self.reveal(t.id, t.rack[index - 1].id);
        }
        ui.menu_button(format!("{} / {}", index + 1, t.rack.len()), |ui| {
            for (i, s) in t.rack.iter().enumerate() {
                if ui
                    .selectable_label(index == i, format!("{}  {}", i + 1, s.device.name))
                    .clicked()
                {
                    self.reveal(t.id, s.id);
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text("Jump to a device without changing signal flow");
        if ink
            .icon(
                ui,
                Icon::ArrowDown,
                "Focus next device",
                false,
                index + 1 < t.rack.len(),
            )
            .clicked()
        {
            self.reveal(t.id, t.rack[index + 1].id);
        }
    }
}

impl Studio {
    pub(super) fn tick_rack(&mut self, ctx: &Context) {
        self.poll_probe();
        self.poll_editors(ctx);
        if self.rack.probe.is_some() {
            ctx.request_repaint_after(Duration::from_millis(25));
        }
    }

    pub(super) fn rack_bar(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        ui.horizontal_wrapped(|ui| {
            if self.rack.probe.is_some() {
                ui.spinner();
                if ui.small_button("Cancel load").clicked() {
                    self.rack.probe = None;
                    self.status.clear();
                }
            } else {
                ui.menu_button("+ Plug-in", |ui| {
                    for (windows, title) in [
                        (false, "Linux   ·   CLAP, VST2/3, LV2"),
                        (true, "Windows   ·   yabridge"),
                    ] {
                        if ui.button(title).clicked() {
                            self.open_dialog(Purpose::Device(Choose {
                                track: t.id,
                                replace: None,
                                windows,
                            }));
                            ui.close();
                        }
                    }
                });
            }
            if !t.rack.is_empty() {
                self.rack.navigate(ui, t, ink);
            }
            let hint = "Monitoring skips effects with over 3 ms delay. Export includes them.";
            if ink
                .icon(ui, Icon::Zap, hint, self.runtime.low_latency, true)
                .clicked()
            {
                self.runtime.low_latency = !self.runtime.low_latency;
                self.refresh_playback();
            }
        });
    }

    pub(super) fn rack_devices(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        for (i, slot) in t.rack.iter().enumerate() {
            let mut tile = self.rack.tiles.remove(&slot.id).unwrap_or_default();
            let focus = self.rack.focus.get(&t.id).copied().unwrap_or(t.rack[0].id) == slot.id;
            let r = ui
                .push_id(("device", slot.id), |ui| {
                    let stroke = if focus { ink.focus } else { ink.line };
                    egui::Frame::new()
                        .fill(ink.canvas)
                        .inner_margin(6)
                        .corner_radius(4)
                        .stroke((1., stroke))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            self.tile_head(ui, t, i, &mut tile, ink);
                            if !tile.folded {
                                self.tile_body(ui, t, slot, &mut tile, ink);
                            }
                        });
                })
                .response;
            if r.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
                self.rack.focus.insert(t.id, slot.id);
            }
            if self.rack.center == Some(slot.id) {
                r.scroll_to_me(Some(Align::Center));
                self.rack.center = None;
            }
            self.rack.tiles.insert(slot.id, tile);
        }
    }

    fn tile_head(&mut self, ui: &mut Ui, t: &Track, i: usize, tile: &mut Tile, ink: Ink) {
        let s = &t.rack[i];
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ink
                .icon(ui, Icon::Plug, "Enable or bypass", !s.bypass, true)
                .clicked()
            {
                self.change_slot(t.id, s.id, |v| v.bypass = !v.bypass);
            }
            let color = if s.bypass { ink.dim } else { ink.text };
            let space = (ui.available_width() - 42.).max(36.);
            let name = format!("{:02}  {}", i + 1, s.device.name);
            if ui
                .add_sized(
                    [space, 26.],
                    egui::Button::new(RichText::new(name).strong().color(color))
                        .truncate()
                        .frame(false),
                )
                .on_hover_text("Collapse or expand this device")
                .clicked()
            {
                tile.folded = !tile.folded;
            }
            ui.menu_button("⋯", |ui| self.tile_menu(ui, t, i));
        });
    }
    fn tile_menu(&mut self, ui: &mut Ui, t: &Track, i: usize) {
        let s = &t.rack[i];
        for (next, label) in [(i.checked_sub(1), "Move up"), (Some(i + 1), "Move down")] {
            if let Some(j) = next.filter(|&j| {
                t.rack
                    .get(j)
                    .is_some_and(|other| s.instrument() == other.instrument())
            }) && ui.button(label).clicked()
            {
                self.modify_track(t.id, |t| t.rack.swap(i, j));
                self.rack.reveal(t.id, s.id);
                ui.close();
            }
        }
        if ui.button("Remove device").clicked() {
            self.modify_track(t.id, |t| {
                t.rack.retain(|v| v.id != s.id);
                for n in &mut t.sequence.notes {
                    n.locks.retain(|l| l.slot != s.id);
                }
            });
            ui.close();
        }
    }
    fn tile_body(&mut self, ui: &mut Ui, t: &Track, s: &Slot, tile: &mut Tile, ink: Ink) {
        ui.horizontal_wrapped(|ui| {
            let mode = if s.instrument() {
                "Instrument"
            } else {
                "Insert"
            };
            let ms = 1000. * s.device.latency as f64 / self.doc.project().rate as f64;
            ui.label(
                RichText::new(format!("{}   ·   {mode}   ·   {ms:.1} ms", s.format))
                    .small()
                    .color(ink.soft),
            );
            if s.device.ara {
                ui.small("ARA detected")
                    .on_hover_text("Conventional audio processing only");
            }
        });
        if self.runtime.approved(s).is_none() {
            if ui.button("Offline · Reconnect…").clicked() {
                self.open_dialog(Purpose::Device(Choose {
                    track: t.id,
                    replace: Some(s.id),
                    windows: s.format.starts_with("Win "),
                }));
            }
        } else if self.runtime.skip(s, self.doc.project().rate) {
            ui.colored_label(ink.warm, "Skipped during low-latency monitoring");
        }
        self.device_panel(ui, t, s, tile, ink);
    }
    fn change_slot(&mut self, track: Id, id: Id, edit: impl FnOnce(&mut Slot)) {
        self.modify_track(track, |t| {
            if let Some(s) = t.rack.iter_mut().find(|s| s.id == id) {
                edit(s);
            }
        });
    }
}
