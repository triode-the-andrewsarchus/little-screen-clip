use super::{
    Automation, Studio,
    files::Purpose,
    input::Target,
    output::Format,
    surface::{Ink, timecode},
};
use crate::icons::Icon;
use clip_timeline::Kind;
use egui::{Align, Context, Key, Layout, Modifiers, RichText, Ui};
use little_clip_core::palette::AppPalette;

impl Studio {
    pub(super) fn shortcuts(&mut self, ctx: &Context, close: &mut bool) {
        let none = Modifiers::NONE;
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        self.file_keys(ctx);
        if key(none, Key::R) {
            self.toggle_record();
        }
        if key(none, Key::Space) {
            self.toggle_play();
        }
        if key(none, Key::Escape) {
            self.escape(close);
        }
        if self.fx.owns_keys(ctx) {
            return;
        }
        if key(none, Key::Home) {
            self.seek(self.duration().0);
        }
        if key(none, Key::L) {
            self.toggle_loop();
        }
        if key(none, Key::F) {
            self.view.fit = true;
        }
        if key(none, Key::G) {
            self.view.toggle_snap();
        }
        if key(none, Key::A) {
            self.automation.toggle_draw();
        }
        if key(none, Key::D) {
            self.toggle_spectrum();
        }
        if let Some(track) = self.roll.active() {
            self.note_keys(ctx, track);
        } else {
            if self.spectrum.open {
                self.spectrum_keys(ctx);
            }
            self.edit_keys(ctx);
        }
    }
    fn file_keys(&mut self, ctx: &Context) {
        let cmd = Modifiers::COMMAND;
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if key(cmd | Modifiers::SHIFT, Key::Z) || key(cmd, Key::Y) {
            self.doc.redo();
        } else if key(cmd, Key::Z) {
            self.doc.undo();
        }
        if key(cmd | Modifiers::SHIFT, Key::S) {
            self.open_dialog(Purpose::Save(Format::Project));
        } else if key(cmd, Key::S) {
            self.save();
        }
        if key(cmd, Key::B) {
            self.new_label(self.cursor);
        }
        if key(cmd, Key::I) {
            self.import_dialog();
        }
    }
    fn edit_keys(&mut self, ctx: &Context) {
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::NONE, Key::S) || key(Modifiers::COMMAND, Key::E) {
            self.split();
        }
        if let Some(action) = super::transfer::Transfer::shortcut(ctx) {
            self.transfer(action);
        }
    }
    fn escape(&mut self, close: &mut bool) {
        if self.fx.dismiss() {
            return;
        }
        if self.drag.take().is_some() {
            self.doc.cancel();
        } else if self.player.is_some() || self.live.recording() {
            self.stop();
        } else if self.spectrum.open {
            self.close_spectrum();
        } else if self.roll.active().is_some() {
            self.roll.close();
        } else if self.selection.take().is_none() && self.clip.take().is_none() {
            *close = !self.writes_pending();
        }
    }
    fn split(&mut self) {
        let id = self.clip.or_else(|| {
            let t = self.doc.project().track(self.track?)?;
            t.clips
                .iter()
                .rev()
                .find(|c| c.start < self.cursor && self.cursor < c.end())
                .map(|c| c.id)
        });
        if let Some(id) = id
            && let Some(right) = self.doc.edit().project.split(id, self.cursor)
        {
            self.clip = Some(right);
        } else {
            self.warning = Some("Place the playhead inside the region to cut.".into());
        }
    }
    fn toggle_loop(&mut self) {
        self.repeat = !self.repeat;
        self.refresh_playback();
    }
    pub(super) fn import_dialog(&mut self) {
        self.open_dialog(Purpose::Import(Target::Tracks {
            time: self.cursor,
            row: self.track,
        }));
    }
    fn history_actions(&mut self, ui: &mut Ui, ink: Ink) {
        if ink
            .icon(
                ui,
                Icon::Save,
                "Save timeline  ·  Ctrl S",
                false,
                !self.writes_pending(),
            )
            .clicked()
        {
            self.save();
        }
        if ink
            .icon(
                ui,
                Icon::Undo,
                "Undo  ·  Ctrl Z",
                false,
                self.doc.can_undo(),
            )
            .clicked()
        {
            self.doc.undo();
        }
        if ink
            .icon(
                ui,
                Icon::Redo,
                "Redo  ·  Ctrl Shift Z",
                false,
                self.doc.can_redo(),
            )
            .clicked()
        {
            self.doc.redo();
        }
        ui.separator();
    }
    pub(super) fn chrome(&mut self, ui: &mut Ui, palette: &AppPalette, ink: Ink, close: &mut bool) {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            if let Some(name) = self.return_to
                && w > 690.
                && ui.add_enabled(!self.writes_pending(), egui::Button::new(name))
                    .on_hover_text("Return to the original editor. The timeline and its undo history stay here.")
                    .clicked()
            {
                *close = true;
            }
            self.file_menu(ui);
            if w > 605. { self.history_actions(ui, ink); }
            let label = &self.doc.project().title;
            let title = if label.is_empty() { "Untitled" } else { label };
            let mark = if self.doc.dirty() { " •" } else { "" };
            let name = RichText::new(format!("{title}{mark}"))
                .strong()
                .color(ink.text);
            ui.add_sized(
                egui::vec2((w - 530.).clamp(48., 315.), 25.),
                egui::Label::new(name).truncate(),
            )
            .on_hover_text(title);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ink
                    .icon(
                        ui,
                        Icon::Close,
                        "Close timeline",
                        false,
                        !self.writes_pending(),
                    )
                    .clicked()
                {
                    *close = true;
                }
                if ink
                    .icon(
                        ui,
                        Icon::Layers,
                        "Track inspector and devices",
                        self.view.inspector,
                        true,
                    )
                    .clicked()
                {
                    self.view.inspector = !self.view.inspector;
                }
                if w > 485. {
                    if ui
                        .add(clip_ui::buttons::ButtonRole::Primary.button("Export", palette))
                        .clicked()
                    {
                        self.open_dialog(Purpose::Save(Format::Wav(
                            clip_timeline::wave::Depth::Pcm24,
                        )));
                    }
                    if ui
                        .add(clip_ui::buttons::ButtonRole::Secondary.button("Import…", palette))
                        .clicked()
                    {
                        self.import_dialog();
                    }
                }
                if w > 860. {
                    ui.label(
                        RichText::new(format!("{} Hz", self.doc.project().rate))
                            .small()
                            .color(ink.soft),
                    );
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            self.transport(ui, ink);
            ui.separator();
            self.timing(ui);
            ui.separator();
            self.tools(ui, ink);
            self.speed_toggle(ui);
        });
        ui.add_space(3.);
    }
    fn file_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("Timeline", |ui| {
            ui.menu_button("Edit arrangement", |ui| self.transfer_menu(ui));
            self.speed_menu(ui);
            if ui.button("Import audio or MIDI…     Ctrl I").clicked() {
                self.import_dialog();
                ui.close();
            }
            if ui
                .button("Save project                    Ctrl S")
                .clicked()
            {
                self.save();
                ui.close();
            }
            if ui.button("Save as…               Ctrl Shift S").clicked() {
                self.open_dialog(Purpose::Save(Format::Project));
                ui.close();
            }
            ui.separator();
            for format in Format::CHOICES.into_iter().skip(1) {
                if ui.button(format!("Export {}…", format.name())).clicked() {
                    self.open_dialog(Purpose::Save(format));
                    ui.close();
                }
            }
            ui.separator();
            ui.checkbox(&mut self.follow, "Follow playback");
            ui.add(egui::Slider::new(&mut self.view.height, 72.0..=260.).text("Row height"));
            super::files::project_notices(ui, self.doc.project());
        });
    }
    fn transport(&mut self, ui: &mut Ui, ink: Ink) {
        let active = self.player.is_some();
        let icon = if active { Icon::Pause } else { Icon::Play };
        if ink
            .icon(ui, icon, "Play / pause  ·  Space", active, true)
            .clicked()
        {
            self.toggle_play();
        }
        if ink
            .icon(ui, Icon::Stop, "Stop and return to cue", false, true)
            .clicked()
        {
            self.stop();
            self.cursor = self.home;
        }
        self.record_controls(ui, ink);
        if ink
            .icon(
                ui,
                Icon::Repeat,
                "Loop the selection or arrangement  ·  L",
                self.repeat && !self.live.recording(),
                !self.live.recording(),
            )
            .clicked()
        {
            self.toggle_loop();
        }
        ui.add_sized(
            [96., 26.],
            egui::Label::new(
                RichText::new(timecode(self.cursor))
                    .monospace()
                    .strong()
                    .color(ink.focus),
            )
            .sense(egui::Sense::click()),
        )
        .on_hover_text("Return to start  ·  Home")
        .clicked()
        .then(|| self.seek(self.duration().0));
    }
    fn timing(&mut self, ui: &mut Ui) {
        let mut bpm = self.doc.project().clock.bpm;
        if ui
            .add(
                egui::DragValue::new(&mut bpm)
                    .speed(0.2)
                    .range(1.0..=2000.)
                    .suffix(" BPM"),
            )
            .on_hover_text("Tempo at the start. Notes and labels follow their beats. Select an audio region to change how it follows tempo.")
            .changed()
            && let Err(e) = self.doc.edit().project.set_bpm(bpm)
        {
            self.warning = Some(e);
        }
        let [mut n, mut d] = self.doc.project().clock.meter;
        ui.menu_button(format!("{n}/{d}"), |ui| {
            ui.label("Time signature");
            ui.add(egui::DragValue::new(&mut n).range(1..=64));
            ui.horizontal(|ui| {
                for i in [1, 2, 4, 8, 16, 32, 64] {
                    ui.selectable_value(&mut d, i, i.to_string());
                }
            });
        });
        if [n, d] != self.doc.project().clock.meter {
            self.doc.edit().project.clock.meter = [n, d];
        }
        let step = self.view.step();
        if ui
            .selectable_label(self.view.snap > 0., "Snap")
            .on_hover_text("Snap to grid  ·  G    Hold Alt for a free edit")
            .clicked()
        {
            self.view.toggle_snap();
        }
        ui.menu_button(format!("1/{:.0}", 4. / step), |ui| {
            for n in [1, 2, 4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 128] {
                let length = 4. / n as f64;
                if ui
                    .selectable_label(length == step, format!("1/{n}"))
                    .clicked()
                {
                    self.view.snap = length;
                    self.view.last_step = length;
                    ui.close();
                }
            }
        });
    }
    fn tools(&mut self, ui: &mut Ui, ink: Ink) {
        if ink
            .icon(ui, Icon::Scissors, "Split at playhead  ·  S", false, true)
            .clicked()
        {
            self.split();
        }
        if ink
            .icon(
                ui,
                Icon::Copy,
                "Duplicate  ·  Ctrl D     Shift for linked edits",
                false,
                self.clip.is_some() || self.selection.is_some(),
            )
            .clicked()
        {
            self.duplicate(ui.input(|i| i.modifiers.shift));
        }
        if ui
            .selectable_label(self.automation != Automation::Off, self.automation.label())
            .on_hover_text("Toggle automation  ·  A. Choose a region or a device in the inspector to draw its own curve.")
            .clicked()
        {
            self.automation.toggle_draw();
        }
        if (self.spectrum.open
            || self
                .track
                .and_then(|id| self.doc.project().track(id))
                .is_some_and(|t| t.kind == Kind::Audio))
            && ui
                .selectable_label(self.spectrum.open, "Spectrum")
                .on_hover_text("Edit a time and frequency selection  ·  D")
                .clicked()
        {
            self.toggle_spectrum();
        }
        if ink
            .icon(ui, Icon::ZoomFit, "Fit all  ·  F", false, true)
            .clicked()
        {
            self.view.fit = true;
        }
    }
    pub(super) fn footer(&mut self, ui: &mut Ui, ink: Ink) {
        let mut clear = false;
        ui.horizontal(|ui|{
            if let Some(w)=&self.warning{
                clear=ink.icon(ui,Icon::Close,"Dismiss",false,true).clicked();
                ui.add(egui::Label::new(RichText::new(w).color(ink.warm)).truncate()).on_hover_text(w);
            }else if self.files.ara.is_some(){
                ui.spinner();ui.label("Rendering ARA2 region…");
                if ui.button("Cancel render").clicked(){self.files.ara=None;self.status.clear();}
            }else if let Some(p)=self.files.pending.as_ref(){
                ui.spinner();let done=p.progress.load(std::sync::atomic::Ordering::Relaxed);ui.label(format!("Saving… {done}%"));
            }else{
                let info=if let Some(hint)=self.roll.hint(){hint.to_owned()}else if let Some((a,b))=self.selection{format!("{} – {}    {} s",timecode(a),timecode(b),timecode(b-a))}
                else if !self.status.is_empty(){self.status.clone()}
                else {"Wheel on ruler to zoom    ·    Middle drag to pan    ·    Drag ruler for a range    ·    Double-click region to cut".into()};
                if let Some(player)=&self.player && player.underflows()>0 {ui.colored_label(ink.warm,format!("{} buffer gaps",player.underflows()));}
                ui.add(egui::Label::new(RichText::new(&info).small().color(ink.soft)).truncate()).on_hover_text(info);
            }
        });
        if clear {
            self.warning = None;
        }
    }
    pub(super) fn add_menu(&mut self, ui: &mut Ui) {
        ui.menu_button("+ Track", |ui| {
            for kind in [Kind::Audio, Kind::Instrument, Kind::Bus] {
                if ui.button(format!("{kind:?}")).clicked() {
                    self.add_track(kind);
                    ui.close();
                }
            }
            ui.separator();
            if ui
                .button("Add label…   Ctrl+B")
                .on_hover_text("Mark the selection or current playhead")
                .clicked()
            {
                self.new_label(self.cursor);
                ui.close();
            }
        });
    }
}
