//! Track settings follow the selection. The same strip continues into
//! instruments, inserts, gain and bus routing, in signal order.
use super::{Automation, Ink, Studio};
use crate::icons::Icon;
use clip_timeline::{Anchor, Clip, Id, Kind, PanLaw, Send, Shape, Track};
use egui::{ComboBox, DragValue, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder};
use little_clip_core::palette::AppPalette;

pub(super) fn level(ui: &mut Ui, v: &mut f32, label: &str, max: f32) -> bool {
    let mut db = 20. * v.max(1e-5).log10();
    let response = ui
        .add(
            DragValue::new(&mut db)
                .speed(0.15)
                .range(-100.0..=20. * max.log10())
                .fixed_decimals(1)
                .suffix(" dB"),
        )
        .on_hover_text(format!("{label} · Drag vertically or enter a level"));
    if response.changed() {
        *v = if db <= -100. {
            0.
        } else {
            10f32.powf(db / 20.).min(max)
        };
    }
    response.changed()
}

fn heading(ui: &mut Ui, label: &str, ink: Ink) {
    ui.add_space(6.);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).color(ink.soft).size(12.).strong());
        let r = ui.available_rect_before_wrap();
        if r.width() > 4. {
            ui.painter()
                .hline(r.x_range(), r.center().y, (1., ink.line));
        }
    });
    ui.add_space(2.);
}

impl Studio {
    pub(super) fn inspector(
        &mut self,
        ui: &mut Ui,
        mut rect: Rect,
        ink: Ink,
        _palette: &AppPalette,
    ) -> Rect {
        let max = (rect.width() - 270.).max(210.);
        let x = rect.right() - self.view.panel.min(max);
        let grip = Rect::from_x_y_ranges(x - 7.0..=x, rect.y_range());
        let drag = ui
            .interact(grip, ui.make_persistent_id("channel_size"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if drag.dragged() {
            self.view.panel = (self.view.panel - drag.drag_delta().x).clamp(210., max);
        }
        if drag.double_clicked() {
            self.view.panel = 322.;
        }
        let pane = Rect::from_x_y_ranges(x..=rect.right(), rect.y_range());
        ui.painter().rect_filled(pane, 3, ink.panel);
        ui.painter().vline(
            grip.center().x,
            grip.y_range(),
            (
                if drag.hovered() { 2. } else { 1. },
                if drag.hovered() { ink.focus } else { ink.line },
            ),
        );
        let mut panel = ui.new_child(
            UiBuilder::new()
                .id_salt("inspector")
                .max_rect(pane.shrink(9.)),
        );
        panel.shrink_clip_rect(pane);
        let snapshot = self.doc.snapshot();
        let track = self.track.and_then(|id| snapshot.project.track(id));
        if let Some(t) = track {
            self.track_properties(&mut panel, t, ink);
            self.rack_bar(&mut panel, t, ink);
        }
        ScrollArea::vertical()
            .id_salt(("chain", self.track))
            .auto_shrink([false, false])
            .show(&mut panel, |ui| {
                ui.spacing_mut().item_spacing.y = 6.;
                if let Some(t) = track {
                    if let Some(c) = self.clip.and_then(|id| t.clips.iter().find(|c| c.id == id)) {
                        self.region_controls(ui, c, ink);
                    }
                    if t.kind == Kind::Instrument {
                        self.sample_rack(ui, t, ink);
                    }
                    self.rack_devices(ui, t, ink);
                    self.fx_strip(ui, Some(t), ink);
                    self.channel_eq(ui, t, ink);
                    self.fader(ui, t, ink);
                    self.routing(ui, t, ink);
                }
                self.project_controls(ui, ink);
            });
        rect.max.x = grip.left();
        rect
    }
    fn track_properties(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{:?}", t.kind))
                    .strong()
                    .color(ink.focus),
            );
            self.mute_solo(ui, t);
            ui.menu_button("Edit", |ui| {
                if ui.button("Move up").clicked() {
                    self.reorder(t.id, -1);
                    ui.close();
                }
                if ui.button("Move down").clicked() {
                    self.reorder(t.id, 1);
                    ui.close();
                }
                if ui.button("Delete track").clicked() {
                    self.remove_track(t.id);
                    ui.close();
                }
            });
        });
        let mut name = t.name.clone();
        if ui
            .add(egui::TextEdit::singleline(&mut name).desired_width(f32::INFINITY))
            .accessible_name("Track name")
            .changed()
        {
            self.modify_track(t.id, |r| r.name = name);
        }
        ui.add_space(3.);
    }
    fn reorder(&mut self, id: Id, delta: isize) {
        let rows = &mut self.doc.edit().project.tracks;
        if let Some(i) = rows.iter().position(|t| t.id == id) {
            let j = i.saturating_add_signed(delta).min(rows.len() - 1);
            rows.swap(i, j);
        }
    }
    fn remove_track(&mut self, id: Id) {
        let p = &mut self.doc.edit().project;
        if p.master_effects.key == Some(id) {
            p.master_effects.key = None;
        }
        let rows = &mut p.tracks;
        rows.retain(|t| t.id != id);
        for row in rows {
            row.sends.retain(|s| s.bus != id);
            if row.effects.key == Some(id) {
                row.effects.key = None;
            }
            if row.output == Some(id) {
                row.output = None;
            }
        }
    }
    fn channel_eq(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        heading(ui, "EQ", ink);
        let mut eq = t.eq;
        ui.horizontal_wrapped(|ui| {
            for (v, hint) in eq.iter_mut().zip(["Low", "Mid", "High"]) {
                ui.vertical(|ui| {
                    ui.small(hint);
                    ui.add(
                        DragValue::new(v)
                            .speed(0.15)
                            .range(-24.0..=24.)
                            .fixed_decimals(1)
                            .suffix(" dB"),
                    );
                });
            }
            if ink
                .icon(ui, Icon::Undo, "Reset EQ", false, eq != [0.; 3])
                .clicked()
            {
                eq = [0.; 3];
            }
        });
        if eq != t.eq {
            self.modify_track(t.id, |r| r.eq = eq);
        }
    }
    fn fader(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        heading(ui, "LEVEL", ink);
        ui.horizontal_wrapped(|ui| {
            let mut gain = t.gain;
            if level(ui, &mut gain, "Track gain", 64.) {
                self.modify_track(t.id, |r| r.gain = gain);
            }
            let mut pan = t.pan * 100.;
            if ui
                .add(
                    DragValue::new(&mut pan)
                        .prefix("Pan ")
                        .speed(1.)
                        .range(-100.0..=100.),
                )
                .changed()
            {
                self.modify_track(t.id, |r| r.pan = pan / 100.);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (law, text) in [
                (PanLaw::EqualPower, "Equal power"),
                (PanLaw::Balance, "Balance"),
            ] {
                if ui.selectable_label(t.pan_law == law, text).clicked() {
                    self.modify_track(t.id, |r| r.pan_law = law);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.automation == Automation::Volume, "Volume points")
                .on_hover_text("Click to add, drag to move, right-click to delete")
                .clicked()
            {
                self.automation.toggle(Automation::Volume);
            }
            let mut shape = t.volume.shape;
            ComboBox::from_id_salt("volume_shape")
                .width(82.)
                .selected_text(format!("{shape:?}"))
                .show_ui(ui, |ui| {
                    for s in [Shape::Linear, Shape::Log, Shape::Hold] {
                        ui.selectable_value(&mut shape, s, format!("{s:?}"));
                    }
                })
                .response
                .accessible_name("Volume interpolation");
            if t.volume.shape != shape {
                self.modify_track(t.id, |r| r.volume.shape = shape);
            }
        });
    }
    fn routing(&mut self, ui: &mut Ui, t: &Track, ink: Ink) {
        heading(ui, "OUTPUT & SENDS", ink);
        let data = self.doc.snapshot();
        let p = &data.project;
        let bus_name = |id: Id| p.track(id).map_or("Missing bus", |t| t.name.as_str());
        let mut output = t.output;
        ComboBox::from_label("Output")
            .selected_text(output.map_or("Master", bus_name))
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut output, None, "Master");
                for bus in p
                    .tracks
                    .iter()
                    .filter(|b| b.kind == Kind::Bus && b.id != t.id)
                {
                    ui.selectable_value(&mut output, Some(bus.id), &bus.name);
                }
            });
        if output != t.output {
            self.modify_track(t.id, |r| r.output = output);
        }
        let mut remove = None;
        for (i, s) in t.sends.iter().enumerate() {
            let mut send = s.clone();
            ui.push_id(i, |ui| {
                ui.label(bus_name(send.bus));
                ui.horizontal_wrapped(|ui| {
                    level(ui, &mut send.gain, "Send gain", 16.);
                    let tap = if send.pre_fader { "Pre" } else { "Post" };
                    ui.toggle_value(&mut send.pre_fader, tap)
                        .on_hover_text("Pre-fader / post-fader");
                    if ink
                        .icon(ui, Icon::Close, "Remove send", false, true)
                        .clicked()
                    {
                        remove = Some(i);
                    }
                });
            });
            if send != *s {
                self.modify_track(t.id, |r| r.sends[i] = send);
            }
        }
        if let Some(i) = remove {
            self.modify_track(t.id, |r| {
                r.sends.remove(i);
            });
        }
        ui.menu_button("+ Send", |ui| {
            for b in p
                .tracks
                .iter()
                .filter(|b| b.kind == Kind::Bus && b.id != t.id)
            {
                if ui.button(&b.name).clicked() {
                    self.send_to(t.id, b.id);
                    ui.close();
                }
            }
            if ui.button("New return bus").clicked() {
                let bus = self.doc.edit().project.add_track(Kind::Bus, "Return");
                self.send_to(t.id, bus);
                ui.close();
            }
        });
    }
    fn send_to(&mut self, track: Id, bus: Id) {
        self.modify_track(track, |r| {
            r.sends.push(Send {
                bus,
                gain: 0.25,
                pre_fader: false,
            })
        });
    }
    fn region_controls(&mut self, ui: &mut Ui, c: &Clip, ink: Ink) {
        heading(
            ui,
            if c.link.is_some() {
                "LINKED REGION"
            } else {
                "REGION"
            },
            ink,
        );
        let mut edit = c.clone();
        ui.add(egui::TextEdit::singleline(&mut edit.name).desired_width(f32::INFINITY))
            .accessible_name("Region name");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                DragValue::new(&mut edit.start)
                    .speed(0.001)
                    .fixed_decimals(3)
                    .prefix("At ")
                    .suffix(" s"),
            );
            level(ui, &mut edit.gain, "Region level", 64.);
            ui.toggle_value(&mut edit.muted, "Mute");
        });
        ui.horizontal_wrapped(|ui| {
            let mut stretch = edit.stretch * 100.;
            if ui
                .add(
                    DragValue::new(&mut stretch)
                        .speed(0.2)
                        .range(12.5..=800.)
                        .suffix("%"),
                )
                .on_hover_text("Duration as a percentage of the source")
                .changed()
            {
                edit.set_stretch(stretch / 100.);
            }
            ui.add(
                DragValue::new(&mut edit.cents)
                    .speed(1.)
                    .range(-4800.0..=4800.)
                    .suffix(" ¢"),
            );
            ui.toggle_value(&mut edit.reverse, "Reverse");
        });
        ui.horizontal_wrapped(|ui| {
            for (left, mut v, label) in [(true, c.fade_in, "In "), (false, c.fade_out, "Out ")] {
                if ui
                    .add(
                        DragValue::new(&mut v)
                            .range(0.0..=c.duration)
                            .prefix(label)
                            .speed(0.005)
                            .fixed_decimals(3)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    edit.fade(left, v);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("On tempo change");
            for (anchor, label, help) in [
                (
                    Anchor::Time,
                    "Stay",
                    "Keep the start time and duration in seconds",
                ),
                (
                    Anchor::Beat,
                    "Move",
                    "Keep the start beat and play at the same speed",
                ),
                (
                    Anchor::Stretch,
                    "Stretch",
                    "Keep both ends on their beats. Stretch the sound without changing pitch",
                ),
            ] {
                if ui
                    .selectable_value(&mut edit.tempo.anchor, anchor, label)
                    .on_hover_text(help)
                    .changed()
                {
                    let bpm = self.doc.project().clock.bpm;
                    edit.tempo.source.get_or_insert(bpm);
                    edit.tempo.playback = Some(bpm);
                }
            }
        });
        if edit.transformed() {
            pitch_mode(ui, &mut edit);
        }
        self.cut_controls(ui, c, ink);
        self.region_render(ui, c, ink);
        if c.link.is_some() && ui.small_button("Unlink gain, pitch and envelope").clicked() {
            edit.link = None;
        }
        if *c != edit {
            let p = &mut self.doc.edit().project;
            if let Some(dest) = p.clip_mut(c.id) {
                *dest = edit;
                p.propagate(c.id);
            }
        }
    }
    fn region_render(&mut self, ui: &mut Ui, c: &Clip, ink: Ink) {
        let p = self.doc.snapshot();
        let info = p.project.render_for(c.source);
        ui.horizontal_wrapped(|ui| {
            let lane = Automation::Region(c.id);
            if ui.selectable_label(self.automation == lane, "Clip envelope")
                .on_hover_text("Draw gain on this waveform. Points stay with the sound through trimming, stretching and reversing. Alt bypasses snap. Right-click deletes a point.")
                .clicked() {
                self.automation.toggle(lane);
            }
            let action = if info.is_some() {
                "Re-render ARA2…"
            } else {
                "ARA2…"
            };
            if ui
                .add_enabled(self.files.ara.is_none(), egui::Button::new(action))
                .on_hover_text(
                    "Process this region with a CLAP playback renderer. Keeps the dry source.",
                )
                .clicked()
            {
                self.open_dialog(super::files::Purpose::Ara(c.id));
            }
            if info.is_some()
                && ui.button("Use original").clicked()
                && let Err(e) = self.doc.edit().project.remove_render(c.id)
            {
                self.warning = Some(e);
            }
        });
        if let Some(render) = info {
            let rate = p.media[&c.source].rate as f64;
            let at = render.position as f64 / rate;
            let delta = c.offset - render.first as f64 / rate;
            let moved = (at + delta - c.start).abs() > 1. / rate
                || delta < -1. / rate
                || delta + c.duration / c.stretch > (render.frames as f64 + 1.) / rate;
            let color = if moved { ink.warm } else { ink.soft };
            ui.colored_label(
                color,
                format!("{}   ·   {:.2} BPM", render.name, render.tempo),
            )
            .on_hover_text(
                "Playback uses the saved render. Select its module again to update the document.",
            );
            if moved {
                ui.small("Timing changed since render.");
            }
        }
    }
    fn project_controls(&mut self, ui: &mut Ui, ink: Ink) {
        heading(ui, "MASTER", ink);
        let mut gain = self.doc.project().master;
        if level(ui, &mut gain, "Master", 64.) {
            self.doc.edit().project.master = gain;
        }
        self.fx_add(ui, 0, "+ Master FX");
        self.fx_strip(ui, None, ink);
        ui.collapsing("Project", |ui| {
            let p = self.doc.project();
            let mut title = p.title.clone();
            let mut rate = p.rate;
            if ui
                .text_edit_singleline(&mut title)
                .accessible_name("Project title")
                .changed()
            {
                self.doc.edit().project.title = title;
            }
            if ui
                .add(DragValue::new(&mut rate).suffix(" Hz").range(1000..=768000))
                .on_hover_text("Mix rate. Imported sources keep their original rates.")
                .changed()
            {
                self.doc.edit().project.rate = rate;
            }
            for (k, v) in &self.doc.project().tags {
                ui.label(format!("{k}    {v}"));
            }
        });
    }
}

fn pitch_mode(ui: &mut Ui, clip: &mut Clip) {
    use clip_timeline::PitchMode;
    ui.horizontal_wrapped(|ui| {
        ui.label("Pitch");
        ui.selectable_value(&mut clip.pitch_mode, PitchMode::General, "Full take")
            .on_hover_text("Keep transients aligned through cuts on the same take");
        ui.selectable_value(&mut clip.pitch_mode, PitchMode::Music, "Music")
            .on_hover_text("Audacity stretch on the trimmed region");
        ui.selectable_value(&mut clip.pitch_mode, PitchMode::Voice, "Voice")
            .on_hover_text("Audacity stretch optimized for speech");
    });
    if clip.pitch_mode != PitchMode::General
        && (clip.cents.fract() != 0. || clip.cents.abs() > 1200.)
    {
        ui.small("Outside Audacity’s whole-cent octave range. Using Full take.");
    }
}
