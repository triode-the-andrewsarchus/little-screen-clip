use super::*;

impl AudioPreviewState {
    pub fn tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|input| input.time);
        self.timeline.tick(ctx);
        self.poll_editor_jobs(ctx, now);
        self.poll_digital_decode(ctx);
        if self.active_mode == AudioToolMode::ChannelTools {
            self.poll_derived_signals(ctx);
        }
        self.tick_stem_separation(ctx, now);
    }

    pub(super) fn poll_editor_jobs(&mut self, ctx: &egui::Context, now: f64) {
        self.poll_audio_analysis(ctx, now);
        self.poll_session_edit(ctx);
        self.poll_audio_editor(ctx);
        self.poll_image_copy(ctx, now);
        self.poll_slice_copy_job(ctx, now);
        self.poll_save_job(ctx, now);
        self.poll_browse_directory(ctx, now);
    }

    #[cfg(test)]
    pub(super) fn handle_studio_shortcuts(
        &mut self,
        ctx: &egui::Context,
        close_requested: &mut bool,
    ) -> bool {
        self.handle_studio_shortcuts_with_start(ctx, close_requested, Self::start_stem_separation)
    }

    pub(super) fn handle_studio_shortcuts_with_start(
        &mut self,
        ctx: &egui::Context,
        close_requested: &mut bool,
        mut start_stem_separation: impl FnMut(&mut Self),
    ) -> bool {
        let dialog_open = self.save_dialog_open || self.stem_separation.save_dialog_open;
        let tool_shortcuts_enabled = !dialog_open && !ctx.egui_wants_keyboard_input();
        if tool_shortcuts_enabled {
            // Priority matches the former sequential checks when a frame has
            // more than one pressed key; modified keys belong to other controls.
            let mode = ctx.input(|i| {
                let keys = [
                    (egui::Key::C, AudioToolMode::ChannelTools),
                    (egui::Key::H, AudioToolMode::HfAnalysis),
                    (egui::Key::D, AudioToolMode::DigitalDecode),
                    (egui::Key::S, AudioToolMode::StemSeparation),
                    (egui::Key::I, AudioToolMode::Inspect),
                ];
                (!i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.mac_cmd)
                    .then(|| {
                        keys.into_iter().find_map(|(key, mode)| {
                            (i.key_pressed(key)
                                && (mode != AudioToolMode::ChannelTools || self.is_stereo()))
                            .then_some(mode)
                        })
                    })
                    .flatten()
            });
            if let Some(mode) = mode {
                self.active_mode = mode;
            }
            self.handle_channel_shortcuts(ctx);
        }
        // Nested save dialogs handle Escape themselves, leaving the studio open.
        if !dialog_open
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.stop();
            self.stop_group_playback();
            *close_requested = !self.file_write_pending();
            return true;
        }
        let space_pressed = ctx.input(|i| i.key_pressed(egui::Key::Space));
        if should_start_stem_separation_on_space(
            space_pressed,
            tool_shortcuts_enabled,
            self.active_mode,
            self.stem_separation.stems.is_empty(),
            self.stem_separation.in_progress,
        ) {
            start_stem_separation(self);
        }
        false
    }

    /// Renders shared studio chrome, then the selected audio tool workspace.
    pub fn render_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        close_requested: &mut bool,
    ) {
        self.render_ui_with_start(
            ui,
            ctx,
            palette,
            close_requested,
            Self::start_stem_separation,
        );
    }

    pub(super) fn render_ui_with_start(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        close_requested: &mut bool,
        mut start_stem_separation: impl FnMut(&mut Self),
    ) {
        if self.timeline.show(ui, palette) {
            return;
        }
        let mode_before_frame = self.active_mode;
        if !self.handle_studio_shortcuts_with_start(
            ctx,
            close_requested,
            &mut start_stem_separation,
        ) {
            layout::AudioWorkspace::show(ui, palette, |ui| {
                self.render_audio_header(ui, ctx, palette, close_requested);
                if let Some(tracker) = &self.tracker_preview {
                    super::show_tracker_preview(ui, tracker);
                }
                ui.add_space(crate::ui_ext::SPACE_XS);
                self.render_audio_tool_bar(ui, palette);
                if mode_before_frame == AudioToolMode::StemSeparation
                    && self.active_mode != AudioToolMode::StemSeparation
                {
                    self.cancel_stem_separation();
                    self.pause_group_playback();
                } else if mode_before_frame != AudioToolMode::StemSeparation
                    && self.active_mode == AudioToolMode::StemSeparation
                    && self.stem_separation.stems.is_empty()
                    && !self.stem_separation.in_progress
                {
                    start_stem_separation(self);
                }
                self.sync_channel_monitor();
                ui.add_space(crate::ui_ext::SPACE_SM);
                match self.active_mode {
                    AudioToolMode::Inspect | AudioToolMode::ChannelTools => {
                        self.render_standard_ui(ui, ctx, palette, close_requested, None)
                    }
                    AudioToolMode::StemSeparation => {
                        self.render_stem_separation_ui(ui, ctx, palette, close_requested)
                    }
                    AudioToolMode::DigitalDecode => {
                        self.render_digital_decode_ui(ui, ctx, palette, close_requested)
                    }
                    AudioToolMode::HfAnalysis => {
                        self.render_hf_analysis_ui(ui, ctx, palette, close_requested)
                    }
                }
            });
        }
        if self.file_write_pending() {
            *close_requested = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }
}
