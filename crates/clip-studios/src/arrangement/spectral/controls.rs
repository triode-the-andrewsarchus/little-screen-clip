use super::{Action, DragValue, Edit, Ink, Listen, Rect, RichText, Studio, Track, Ui, UiBuilder};
use egui::{Button, Label, ScrollArea};

impl Studio {
    pub(super) fn mask_controls(&mut self, ui: &mut Ui, rect: Rect, t: &Track, ink: Ink) {
        let mut side = ui.new_child(
            UiBuilder::new()
                .max_rect(rect.shrink(6.))
                .id_salt(("spectral tools", t.id)),
        );
        side.shrink_clip_rect(rect);
        side.spacing_mut().item_spacing.x = 4.;
        side.spacing_mut().button_padding = egui::vec2(5., 3.);
        side.spacing_mut().interact_size.y = 21.;
        ScrollArea::vertical().show(&mut side, |ui| {
            ui.add(Label::new(RichText::new(&t.name).strong()).truncate());
            if self.spectrum.reduction.open {
                self.noise_tools(ui, t, ink);
                return;
            }
            if let Some(edit) = self.spectrum.current(t) {
                self.mask_actions(ui, t, &edit);
                self.mask_audition(ui, ink);
                ui.separator();
                self.mask_details(ui, t, edit);
            } else {
                if self.spectrum.pencil.active {
                    ui.label("Follow a sound left or right. Retrace a passage to correct it.");
                    ui.small("B to return to boxes and resize a stroke. Enter to listen.");
                } else {
                    ui.label("Drag across time and frequency to make a selection.");
                    ui.small("Shift-drag to overlap. Drag a corner to resize.");
                }
            }
            if !t.spectral.edits.is_empty() {
                ui.separator();
                ui.small(format!("{} spectral edits", t.spectral.edits.len()));
                for (i, e) in t.spectral.edits.iter().enumerate() {
                    let text = format!(
                        "{}   {:.2} s   {:.0}–{:.0} Hz",
                        i + 1,
                        e.start,
                        e.low_hz,
                        e.high_hz
                    );
                    let color = if e.enabled { ink.text } else { ink.dim };
                    if ui
                        .add(
                            Button::selectable(
                                self.spectrum.selected == Some(i),
                                RichText::new(text).color(color),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!("{:?}   {:.3}–{:.3} s", e.action, e.start, e.end))
                        .clicked()
                    {
                        self.spectrum.select(Some(i));
                        self.cursor = e.start;
                    }
                }
            }
        });
    }

    fn mask_actions(&mut self, ui: &mut Ui, t: &Track, e: &Edit) {
        let applied = self.spectrum.selected.is_some();
        let mut db = if let Action::Gain(g) = e.action {
            g
        } else {
            -9.
        };
        ui.horizontal_wrapped(|ui| {
            let gain = applied && matches!(e.action, Action::Gain(_));
            if ui
                .add(Button::new(if applied { "Gain" } else { "Apply gain" }).selected(gain))
                .on_hover_text("Set the gain of this frequency band")
                .clicked()
            {
                self.apply_mask(Action::Gain(db));
            }
            if ui
                .add(
                    DragValue::new(&mut db)
                        .speed(0.1)
                        .range(-120.0..=48.)
                        .fixed_decimals(1)
                        .suffix(" dB"),
                )
                .on_hover_text("Drag to set gain. Click Gain to apply to a selection.")
                .changed()
            {
                self.update_mask(
                    t,
                    Edit {
                        action: Action::Gain(db),
                        ..e.clone()
                    },
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (action, name, hint) in [
                (
                    Action::Delete,
                    "Delete",
                    "Suppress only the selected frequencies",
                ),
                (
                    Action::Repair,
                    "Repair",
                    "Reconstruct this band using neighboring frequencies",
                ),
                (
                    Action::Isolate,
                    "Isolate",
                    "Keep only these frequencies for the selected time",
                ),
            ] {
                if ui
                    .add(Button::new(name).selected(applied && e.action == action))
                    .on_hover_text(hint)
                    .clicked()
                {
                    self.apply_mask(action);
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            if applied {
                if ui.selectable_label(!e.enabled, "Bypass").clicked() {
                    self.put_mask(
                        t.id,
                        Edit {
                            enabled: !e.enabled,
                            ..e.clone()
                        },
                    );
                }
                if ui
                    .button("Remove")
                    .on_hover_text("Remove this spectral edit  ·  Delete")
                    .clicked()
                {
                    self.remove_mask();
                }
            }
            if ui
                .button("Label")
                .on_hover_text("Save the time and frequency bounds as a rectangular Audacity label")
                .clicked()
            {
                self.new_band_label(e);
            }
        });
    }

    fn mask_audition(&mut self, ui: &mut Ui, ink: Ink) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Listen").color(ink.soft).small());
            if self.audition.is_some() && ui.small_button("Stop").clicked() {
                self.audition = None;
            }
        });
        ui.add_enabled_ui(!self.live.recording(), |ui| {
            ui.horizontal_wrapped(|ui| {
                for (mode, name, hint) in [
                    (
                        Listen::Band,
                        "Band",
                        "Audition the selection alone  ·  Enter",
                    ),
                    (
                        Listen::Removed,
                        "Difference",
                        "Only what this edit removes or changes",
                    ),
                    (
                        Listen::Source,
                        "Before",
                        "Source audio during this selection",
                    ),
                    (
                        Listen::Result,
                        "After",
                        "Source with only this edit applied",
                    ),
                ] {
                    if ui.button(name).on_hover_text(hint).clicked() {
                        self.listen_mask(mode);
                    }
                }
            });
        });
    }

    fn update_mask(&mut self, t: &Track, e: Edit) {
        if !e.valid() {
            return;
        }
        if self.spectrum.selected.is_some() {
            self.put_mask(t.id, e);
        } else {
            if self.spectrum.pencil.active {
                self.spectrum.pencil.remember(&e);
            }
            self.spectrum.draft = Some(e);
        }
    }

    fn mask_details(&mut self, ui: &mut Ui, t: &Track, original: Edit) {
        let mut e = original.clone();
        use clip_timeline::{equalizer::Channel, spectral::MAX_PARTIALS};
        ui.horizontal_wrapped(|ui|{
            egui::ComboBox::from_id_salt("channel")
                .width(60.).selected_text(format!("{:?}",e.brush.channel)).show_ui(ui,|ui|{
                    for ch in [Channel::Stereo,Channel::Left,Channel::Right,Channel::Mid,Channel::Side]{
                        ui.selectable_value(&mut e.brush.channel,ch,format!("{ch:?}"));
                    }
                }).response.on_hover_text("Work on both channels, one side, the stereo center or the stereo difference");
            ui.add(DragValue::new(&mut e.brush.partials).speed(0.12).prefix("× ").range(1..=MAX_PARTIALS))
                .on_hover_text("Harmonics including the fundamental. The same width follows each multiple up to Nyquist.");
            ui.small("partials");
        });
        let max = clip_timeline::MAX_TIME;
        let top = self.doc.project().rate as f32 / 2.;
        egui::Grid::new("selection edges")
            .num_columns(2)
            .spacing([6., 3.])
            .show(ui, |ui| {
                for (label, time) in [("Start", &mut e.start), ("End", &mut e.end)] {
                    ui.small(label);
                    ui.add(
                        DragValue::new(time)
                            .range(-max..=max)
                            .speed(0.001)
                            .min_decimals(3)
                            .suffix(" s"),
                    );
                    ui.end_row();
                }
                for (label, v, limit) in [
                    ("High", &mut e.high_hz, top),
                    ("Low", &mut e.low_hz, top),
                    ("Soften", &mut e.feather_hz, top),
                ] {
                    ui.small(label);
                    ui.add(
                        DragValue::new(v)
                            .range(0.0..=limit)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix(" Hz"),
                    );
                    ui.end_row();
                }
                ui.small("Fade");
                ui.add(
                    DragValue::new(&mut e.fade_ms)
                        .range(0.0..=10000.)
                        .speed(0.1)
                        .suffix(" ms"),
                );
                ui.end_row();
            });
        if e != original {
            self.update_mask(t, e);
        }
    }
}
