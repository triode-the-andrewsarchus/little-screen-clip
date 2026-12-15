use super::*;

fn studio_delete_pressed(ui: &egui::Ui) -> bool {
    use egui::{Key, Modifiers};
    ui.input(|input| input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace))
        || ui.input_mut(|input| {
            input.consume_key(Modifiers::NONE, Key::Delete)
                || input.consume_key(Modifiers::NONE, Key::Backspace)
        })
}

fn studio_command_key(ui: &egui::Ui, key: egui::Key) -> bool {
    ui.input(|input| {
        let modifiers = input.modifiers;
        input.key_pressed(key) && (modifiers.command || modifiers.ctrl || modifiers.mac_cmd)
    }) || ui.input_mut(|input| {
        input.consume_key(egui::Modifiers::COMMAND, key)
            || input.consume_key(egui::Modifiers::CTRL, key)
    })
}

fn unmodified_studio_key<T: Copy>(ui: &egui::Ui, bindings: &[(egui::Key, T)]) -> Option<T> {
    ui.input(|input| {
        let modifiers = input.modifiers;
        if modifiers.command || modifiers.ctrl || modifiers.alt || modifiers.mac_cmd {
            return None;
        }
        bindings
            .iter()
            .find_map(|&(key, value)| input.key_pressed(key).then_some(value))
    })
}

impl ImagePreviewState {
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.poll_save_destination(ctx);
        self.poll_image_handoff_with(ctx, crate::shell::EscapeHatchLauncher::spawn_with_fallback);
        if self.poll_cached_jobs() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        self.poll_ocr();
        self.poll_barcode_scan(ctx);
        if self.ocr_state.in_progress {
            let delay = self
                .ocr_retry_at
                .map_or(std::time::Duration::from_millis(40), |retry_at| {
                    retry_at.saturating_duration_since(std::time::Instant::now())
                });
            ctx.request_repaint_after(delay);
        }

        self.poll_palette_extraction(ctx);

        self.poll_decorrelation_stretch(ctx, BackgroundJobs::global());
        self.poll_document_unwarp(ctx, BackgroundJobs::global());
        if self.active_mode == ImageToolMode::DecorrelationStretch {
            if let Some(retry_at) = self.dcs_state.retry_at {
                ctx.request_repaint_after(
                    retry_at.saturating_duration_since(std::time::Instant::now()),
                );
            } else if self.dcs_state.is_computing {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }

        self.tick_resize_jobs(ctx);
        self.tick_segmentation_jobs(ctx);
        self.tick_conversion_jobs(ctx);
        self.tick_film_jobs(ctx);
        self.tick_creative_jobs(ctx);
    }

    fn tick_resize_jobs(&mut self, ctx: &egui::Context) {
        self.poll_optimizer();
        self.poll_pixel_resize(ctx, BackgroundJobs::global());
        if self.pixel_resize_job.pending || self.resize_state.is_optimizing {
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
        }
        if let Some(retry_at) = [self.pixel_resize_job.retry_at, self.optimizer_retry_at]
            .into_iter()
            .flatten()
            .min()
        {
            ctx.request_repaint_after(
                retry_at.saturating_duration_since(std::time::Instant::now()),
            );
        }
    }

    fn tick_segmentation_jobs(&mut self, ctx: &egui::Context) {
        self.poll_bg_removal();
        if self.bg_removal_in_progress {
            if let Some(retry_at) = self.bg_removal_retry_at {
                ctx.request_repaint_after(
                    retry_at.saturating_duration_since(std::time::Instant::now()),
                );
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }

        self.poll_lama_inpaint();
        if self.redaction_state.inpaint_in_progress {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }

        if self.active_mode == ImageToolMode::Redact
            && self.redaction_state.tool_type == RedactToolType::LamaInpaint
            && self.redaction_state.inpaint_mode == InpaintSelectionMode::PointSam
        {
            self.poll_sam(ctx);
        }
    }

    fn tick_conversion_jobs(&mut self, ctx: &egui::Context) {
        self.poll_conversion();
        if self.active_mode == ImageToolMode::Convert {
            if let Some(dirty_at) = self.convert_state.params_dirty_at
                && !self.convert_state.is_encoding
            {
                let delay = std::time::Duration::from_millis(180);
                if dirty_at.elapsed() >= delay {
                    self.run_conversion_worker();
                } else {
                    ctx.request_repaint_after(delay.saturating_sub(dirty_at.elapsed()));
                }
            }
            let retry_at = self
                .convert_state
                .render_retry_at
                .into_iter()
                .chain(self.convert_state.optipng_retry_at)
                .min();
            if let Some(retry_at) = retry_at {
                ctx.request_repaint_after(
                    retry_at.saturating_duration_since(std::time::Instant::now()),
                );
            } else if self.convert_state.is_pending() {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    fn tick_film_jobs(&mut self, ctx: &egui::Context) {
        if self.active_mode != ImageToolMode::FilmSim && !self.film_sim_state.initialized() {
            return;
        }
        self.poll_film_sim();
        if self.active_mode == ImageToolMode::FilmSim {
            if self
                .film_sim_state
                .render_retry_at
                .is_some_and(|retry_at| std::time::Instant::now() >= retry_at)
                && !self.film_sim_state.is_rendering
            {
                self.film_sim_state.render_retry_at = None;
                self.run_film_sim_render();
            }
            if let Some(retry_at) = self.film_sim_state.render_retry_at {
                ctx.request_repaint_after(
                    retry_at.saturating_duration_since(std::time::Instant::now()),
                );
            }
            if let Some(dirty_at) = self.film_sim_state.params_dirty_at
                && !self.film_sim_state.is_rendering
            {
                let delay = std::time::Duration::from_millis(400);
                if dirty_at.elapsed() >= delay {
                    self.film_sim_state.params_dirty_at = None;
                    self.run_film_sim_render();
                } else {
                    ctx.request_repaint_after(delay.saturating_sub(dirty_at.elapsed()));
                }
            }
            if let Some(dirty_at) = self.film_sim_state.thumbnail_dirty_at
                && !self.film_sim_state.is_generating_thumbnails
            {
                let delay = std::time::Duration::from_millis(500);
                if dirty_at.elapsed() >= delay {
                    self.film_sim_state.thumbnail_dirty_at = None;
                    self.run_thumbnail_batch();
                } else {
                    ctx.request_repaint_after(delay.saturating_sub(dirty_at.elapsed()));
                }
            }
            self.retry_thumbnail_batch_if_due(BackgroundJobs::global());
            if let Some(retry_at) = self.film_sim_state.thumbnail_retry_at {
                ctx.request_repaint_after(
                    retry_at.saturating_duration_since(std::time::Instant::now()),
                );
            }
            if self.film_sim_state.is_rendering || self.film_sim_state.is_generating_thumbnails {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    fn tick_creative_jobs(&mut self, ctx: &egui::Context) {
        if self.active_mode != ImageToolMode::CreativeFx && !self.creative_fx_state.initialized() {
            return;
        }
        self.poll_creative_fx();
        let state = &self.creative_fx_state;
        if let Some(retry_at) = [
            state.thumbnail_retry_at,
            state.depth_retry_at,
            state.alpha_retry_at,
            state
                .render_retry_at
                .filter(|_| self.active_mode == ImageToolMode::CreativeFx),
        ]
        .into_iter()
        .flatten()
        .min()
        {
            ctx.request_repaint_after(
                retry_at.saturating_duration_since(std::time::Instant::now()),
            );
        }
        if self.active_mode == ImageToolMode::CreativeFx {
            if let Some(dirty_at) = self.creative_fx_state.params_dirty_at
                && !self.creative_fx_state.is_rendering
            {
                let debounce = if self.creative_fx_state.selected_fx == CreativeFxType::ByteBend {
                    std::time::Duration::ZERO
                } else {
                    std::time::Duration::from_millis(150)
                };
                if dirty_at.elapsed() >= debounce {
                    self.creative_fx_state.params_dirty_at = None;
                    self.run_creative_fx_render();
                } else {
                    ctx.request_repaint_after(debounce.saturating_sub(dirty_at.elapsed()));
                }
            }
            if self.creative_fx_state.is_rendering
                || self.creative_fx_state.is_generating_thumbnails
            {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
    }

    pub fn render_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        close: &mut bool,
    ) {
        if self.render_pending_writes(ui, ctx, palette) {
            return;
        }
        self.sync_studio_texture(ctx);
        let save_modal_active = self.render_save_dialog(ctx, palette);

        if self.save_snapshot_pending() && self.render_save_progress(ui, ctx, palette) {
            return;
        }

        if save_modal_active && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.dismiss_save_as();
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        let image_shortcuts_enabled =
            ui.is_enabled() && !save_modal_active && !ctx.egui_wants_keyboard_input();

        if image_shortcuts_enabled
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            && self.escape_studio_tool()
        {
            *close = true;
            return;
        }

        self.rendering_frame = true;
        self.studio_shortcuts(ui, save_modal_active, image_shortcuts_enabled);
        self.render_studio_workspace(ui, ctx, palette, close);
        self.rendering_frame = false;
        if let Some(hand) = self.copy_requested.take() {
            self.start_copy_to_hand_slot(hand, crate::desktop_ipc::mutation_jobs());
        }
    }

    fn render_pending_writes(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
    ) -> bool {
        if self.file_write_pending() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        if crate::ui_ext::debounced_busy(
            ctx,
            ui.scope_id().with("image_text_copy_busy"),
            self.text_copy_job.is_some(),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        ) {
            let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
            egui::Area::new(ui.scope_id().with("image_text_copy_overlay"))
                .order(egui::Order::Foreground)
                .interactable(false)
                .fade_in(false)
                .anchor(
                    egui::Align2::CENTER_BOTTOM,
                    Vec2::new(
                        0.0,
                        -2.0 * (crate::ui_ext::CONTROL_HEIGHT + crate::ui_ext::SPACE_MD * 2.0),
                    ),
                )
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(colors.panel)
                        .stroke(Stroke::new(1.0_f32, colors.border_subtle))
                        .corner_radius(CornerRadius::from(crate::ui_ext::CONTROL_CORNER_RADIUS))
                        .inner_margin(egui::Margin::from(egui::vec2(
                            crate::ui_ext::BUTTON_PADDING_X,
                            crate::ui_ext::SPACE_XS,
                        )))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::Spinner::new()
                                        .size(crate::ui_ext::CONTROL_ICON_SIZE)
                                        .color(colors.accent),
                                );
                                ui.label(
                                    egui::RichText::new("Copying recognized text…")
                                        .size(crate::ui_ext::BODY_FONT_SIZE)
                                        .color(colors.text_primary),
                                );
                            });
                        });
                });
        }
        self.render_copy_progress(ui, ctx, palette);
        let saving = self.render_save_progress(ui, ctx, palette);
        saving || self.copy_snapshot_pending()
    }

    fn sync_studio_texture(&mut self, ctx: &egui::Context) {
        if self.texture.is_none() || self.dirty_texture {
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                [
                    self.current_rgba.width() as usize,
                    self.current_rgba.height() as usize,
                ],
                self.current_rgba.as_raw(),
            );
            self.texture = Some(ctx.load_texture(
                "image_preview_tex",
                color_image,
                image_texture_options(&self.current_rgba),
            ));
            self.dirty_texture = false;
        }
    }

    fn escape_studio_tool(&mut self) -> bool {
        if self.ocr_state.in_progress {
            self.cancel_ocr();
            return false;
        }
        let full_crop = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        match self.active_mode {
            ImageToolMode::Deskew
                if self.document_unwarp.pending() || self.document_unwarp.preview_ready() =>
            {
                self.cancel_document_unwarp();
            }
            ImageToolMode::Crop if self.crop_state.normalized_rect != full_crop => {
                self.crop_state.normalized_rect = full_crop;
                self.crop_state.ratio = CropRatio::Free;
            }
            ImageToolMode::Deskew if self.deskew_state.is_clicking_points => {
                self.deskew_state.cancel_clicking_points();
                self.show_toast("Cancelled 4-point placement");
            }
            ImageToolMode::Redact if self.redaction_state.selected_idx.is_some() => {
                self.redaction_state.selected_idx = None;
            }
            ImageToolMode::Redact if !self.redaction_state.boxes.is_empty() => {
                self.clear_all_redactions();
            }
            ImageToolMode::Markup if self.markup_state.editing_text_idx.is_some() => {
                self.markup_state.editing_text_idx = None;
            }
            ImageToolMode::Markup if self.markup_state.selected_idx.is_some() => {
                self.markup_state.selected_idx = None;
            }
            _ => return true,
        }
        false
    }

    fn studio_shortcuts(
        &mut self,
        ui: &mut egui::Ui,
        save_modal_active: bool,
        image_shortcuts_enabled: bool,
    ) {
        if image_shortcuts_enabled {
            self.history_shortcuts(ui);
        }
        let enter_pressed =
            ui.is_enabled() && !save_modal_active && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let enter_from_field = ui.input(|i| i.modifiers.ctrl || i.modifiers.command);
        if enter_pressed && (image_shortcuts_enabled || enter_from_field) {
            self.apply_enter_shortcut(image_shortcuts_enabled);
        }

        if !image_shortcuts_enabled {
            return;
        }
        if self.active_mode == ImageToolMode::Redact {
            self.redaction_shortcuts(ui);
        }
        self.markup_or_reset_shortcuts(ui);
        self.viewport_shortcuts(ui);
        self.clipboard_and_save_shortcuts(ui);
    }

    fn history_shortcuts(&mut self, ui: &egui::Ui) {
        let (command, shift, z, y) = ui.input(|input| {
            (
                input.modifiers.command,
                input.modifiers.shift,
                input.key_pressed(egui::Key::Z),
                input.key_pressed(egui::Key::Y),
            )
        });
        if !command {
            return;
        }
        if z {
            if shift {
                self.redo();
            } else {
                self.undo();
            }
        }
        if y {
            self.redo();
        }
    }

    fn apply_enter_shortcut(&mut self, image_shortcuts_enabled: bool) {
        match self.active_mode {
            ImageToolMode::Crop if image_shortcuts_enabled => self.apply_crop(),
            ImageToolMode::Deskew if image_shortcuts_enabled => self.apply_deskew(),
            ImageToolMode::Redact if image_shortcuts_enabled => {
                if self.redaction_state.tool_type == RedactToolType::LamaInpaint {
                    self.run_lama_inpaint();
                } else {
                    self.apply_redactions();
                }
            }
            ImageToolMode::Markup
                if image_shortcuts_enabled && self.markup_state.editing_text_idx.is_none() =>
            {
                self.apply_flatten_markup();
            }
            ImageToolMode::Resize
                if image_shortcuts_enabled && self.resize_state.sub_tab == ResizeSubTab::Pixels =>
            {
                self.apply_pixel_resize(
                    self.resize_state.target_width,
                    self.resize_state.target_height,
                    self.resize_state.filter,
                );
            }
            ImageToolMode::RemoveBg => self.run_background_removal(),
            ImageToolMode::DepthMap if image_shortcuts_enabled => self.run_depth_estimation(),
            ImageToolMode::Convert
                if image_shortcuts_enabled
                    && self.convert_state.output_matches(&self.input_stamp()) =>
            {
                self.apply_converted_to_canvas();
            }
            ImageToolMode::Ocr => self.run_ocr(),
            ImageToolMode::Barcode if image_shortcuts_enabled => self.run_barcode_scan(),
            ImageToolMode::DecorrelationStretch if image_shortcuts_enabled => {
                self.apply_decorrelation_stretch();
            }
            _ => {}
        }
    }

    fn redaction_shortcuts(&mut self, ui: &mut egui::Ui) {
        if studio_delete_pressed(ui) {
            if self.redaction_state.tool_type == RedactToolType::LamaInpaint {
                self.clear_inpaint_mask();
            } else {
                self.delete_selected_redaction();
            }
        }
        let plus_pressed = ui.input(|i| {
            i.key_pressed(egui::Key::Plus)
                || i.key_pressed(egui::Key::Equals)
                || i.events.iter().any(|e| match e {
                    egui::Event::Key {
                        key: egui::Key::Plus,
                        pressed: true,
                        ..
                    }
                    | egui::Event::Key {
                        key: egui::Key::Equals,
                        pressed: true,
                        ..
                    } => true,
                    egui::Event::Text(t) => t == "+" || t == "=",
                    _ => false,
                })
        });
        let minus_pressed = ui.input(|i| {
            i.key_pressed(egui::Key::Minus)
                || i.events.iter().any(|e| match e {
                    egui::Event::Key {
                        key: egui::Key::Minus,
                        pressed: true,
                        ..
                    } => true,
                    egui::Event::Text(t) => t == "-",
                    _ => false,
                })
        });

        if plus_pressed {
            self.adjust_brush_radius(4.0);
        } else if minus_pressed {
            self.adjust_brush_radius(-4.0);
        }
    }

    fn markup_or_reset_shortcuts(&mut self, ui: &mut egui::Ui) {
        if self.active_mode != ImageToolMode::Markup || self.markup_state.editing_text_idx.is_some()
        {
            if ui.input(|input| input.key_pressed(egui::Key::Num1)) {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
            return;
        }
        let del_pressed = studio_delete_pressed(ui);
        if del_pressed
            && let Some(sel) = self.markup_state.selected_idx
            && sel < self.markup_state.items.len()
        {
            self.markup_state.items.remove(sel);
            self.markup_state.selected_idx = None;
            self.markup_state.sync_next_badge_number();
            self.show_toast(crate::ui_ext::StatusMessage::new(
                crate::icons::Icon::Trash,
                "Markup item deleted",
            ));
        }
        use egui::Key;
        let tools = [
            (Key::Num1, MarkupToolType::Select),
            (Key::Num2, MarkupToolType::Arrow),
            (Key::Num3, MarkupToolType::Circle),
            (Key::Num4, MarkupToolType::Rectangle),
            (Key::Num5, MarkupToolType::Line),
            (Key::Num6, MarkupToolType::Highlighter),
            (Key::Num7, MarkupToolType::StepBadge),
            (Key::Num8, MarkupToolType::Text),
        ];
        if let Some(tool) = unmodified_studio_key(ui, &tools) {
            self.markup_state.active_tool = tool;
            self.markup_state.editing_text_idx = None;
        }
    }

    fn viewport_shortcuts(&mut self, ui: &egui::Ui) {
        use egui::Key;
        if ui.input(|input| input.key_pressed(Key::Num0)) {
            self.fit_to_view(self.viewport_size);
        }
        if ui.input(|input| input.key_pressed(Key::Equals) || input.key_pressed(Key::Plus)) {
            self.zoom = (self.zoom * 1.25).clamp(0.05, self.maximum_zoom(self.viewport_size));
        }
        if ui.input(|input| input.key_pressed(Key::Minus)) {
            self.zoom = (self.zoom / 1.25).clamp(0.05, self.maximum_zoom(self.viewport_size));
        }
        let tools = [
            (Key::V, ImageToolMode::View),
            (Key::C, ImageToolMode::Crop),
            (Key::K, ImageToolMode::Deskew),
            (Key::F, ImageToolMode::Transform),
            (Key::X, ImageToolMode::Redact),
            (Key::M, ImageToolMode::Markup),
            (Key::P, ImageToolMode::PickColor),
            (Key::S, ImageToolMode::Resize),
            (Key::T, ImageToolMode::Convert),
            (Key::O, ImageToolMode::Ocr),
            (Key::B, ImageToolMode::Barcode),
            (Key::R, ImageToolMode::RemoveBg),
            (Key::D, ImageToolMode::DepthMap),
            (Key::L, ImageToolMode::FilmSim),
        ];
        if let Some(mode) = unmodified_studio_key(ui, &tools) {
            self.set_tool_mode(mode);
        }
    }

    fn clipboard_and_save_shortcuts(&mut self, ui: &mut egui::Ui) {
        let copy_event = ui.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Copy))
        });
        if copy_event || studio_command_key(ui, egui::Key::C) {
            self.copy_to_clipboard_slot();
        }
        if studio_command_key(ui, egui::Key::S) {
            self.open_save_dialog();
        }
    }

    fn render_studio_workspace(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        close: &mut bool,
    ) {
        let now = crate::ui_ext::feedback_time();
        egui::Frame::NONE
            .fill(hex_to_c32(&palette.colors.canvas))
            .show(ui, |ui| {
                let toast = self.status_toast.clone();
                let mut shell = self.create_studio_shell(palette, close);
                egui::Panel::bottom(ui.make_persistent_id("image_studio_footer"))
                    .frame(egui::Frame::NONE)
                    .resizable(false)
                    .show(ui, |ui| {
                        shell.render_footer_with_center(ui, &toast, now, 184.0, |ui| {
                            self.render_zoom_controls(ui, palette)
                        });
                    });

                self.render_header(ui, ctx, palette, &mut shell);

                ui.add_space(crate::ui_ext::SPACE_XS);

                self.render_toolbar(ui, palette);

                ui.add_space(crate::ui_ext::SPACE_XS);

                self.render_active_tool_workspace(ui, ctx, palette);
            });
    }

    pub(super) fn create_studio_shell<'a>(
        &self,
        palette: &'a AppPalette,
        close: &'a mut bool,
    ) -> crate::shell::StudioShell<'a> {
        let aspect_str = format_aspect_ratio(self.current_rgba.width(), self.current_rgba.height());
        let dim_text = format!(
            "{}×{} ({})",
            self.current_rgba.width(),
            self.current_rgba.height(),
            aspect_str
        );
        let fmt_str = if self.is_svg && self.undo_stack.is_empty() {
            "SVG (VECTOR)".to_string()
        } else {
            self.mime.replace("image/", "").to_uppercase()
        };
        let size_str = format_bytes_size(self.file_size_bytes);

        let is_primary_svg = self.is_svg && self.undo_stack.is_empty();
        let is_primary_raster = !is_primary_svg;

        let filename = self
            .path
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.title.clone());
        let title = self
            .path
            .as_ref()
            .and_then(|path| path.parent())
            .map(|parent| format!("{filename} — {}", parent.display()))
            .unwrap_or_else(|| filename.clone());
        crate::shell::StudioShell::new(title, Icon::Image, palette, close)
            .with_badge(dim_text, Some(hex_to_c32(&palette.harmonies.split_comp_1)))
            .with_badge(fmt_str, Some(hex_to_c32(&palette.diff_add)))
            .with_badge(size_str, Some(hex_to_c32(&palette.diff_mod)))
            .with_escape_hatch(
                image_editor_hatch("Krita", "krita", &self.external_editor)
                    .with_primary(is_primary_raster)
                    .with_icon(Icon::Palette),
            )
            .with_escape_hatch(
                image_editor_hatch("Inkscape", "inkscape", &self.svg_editor)
                    .with_primary(is_primary_svg)
                    .with_icon(Icon::Pencil),
            )
            .with_escape_hatch(
                image_editor_hatch("Nomacs", "nomacs", &self.viewer)
                    .with_primary(false)
                    .with_icon(Icon::Eye),
            )
            .with_footer_hint_icon(crate::icons::Icon::Mouse)
            .with_footer_hints(image_studio_footer_hint(self.active_mode))
    }

    pub(super) fn render_header(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        shell: &mut crate::shell::StudioShell<'_>,
    ) {
        let mut clicked_save_as = false;
        let mut clicked_copy = false;

        let clicked_hatch = shell.render_header(ui, |ui| {
            // The shared header lays actions out from the right edge inward.
            // Draw Copy first so Save As appears immediately after Close.
            let copy_btn = clip_ui::buttons::ButtonRole::Primary
                .button_with_icon(Some(Icon::Copy), "Copy (Ctrl+C)", palette)
                .stroke(Stroke::new(1.0_f32, hex_to_c32(&palette.harmonies.base)));
            if ui
                .add(copy_btn)
                .on_hover_text(
                    "Copy current image to Left Hand clipboard slot & OS clipboard (Ctrl+C)",
                )
                .clicked()
            {
                clicked_copy = true;
            }

            ui.add_space(crate::ui_ext::SPACE_XS);

            // Save As button
            let save_btn = clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
                Some(Icon::Save),
                "Save As…",
                palette,
            );
            if ui
                .add(save_btn)
                .on_hover_text("Save current image to file (Ctrl+S)")
                .clicked()
            {
                clicked_save_as = true;
            }
        });

        if clicked_save_as {
            self.open_save_dialog();
        }
        if clicked_copy {
            self.copy_to_clipboard_slot();
        }

        if let Some(hatch) = clicked_hatch.and_then(|idx| shell.escape_hatches.get(idx)) {
            self.launch_external_app(&hatch.command, ctx, shell.close);
        }
    }

    pub fn set_tool_mode(&mut self, mode: ImageToolMode) {
        let target_mode = if mode == ImageToolMode::Palette {
            ImageToolMode::PickColor
        } else {
            mode
        };
        if self.active_mode == target_mode {
            return;
        }
        let prev_mode = self.active_mode;
        self.active_mode = target_mode;
        if prev_mode == ImageToolMode::FilmSim && target_mode != ImageToolMode::FilmSim {
            self.film_sim_state.cancel_render();
            self.film_sim_state.cancel_thumbnail_batch();
        }
        if prev_mode == ImageToolMode::CreativeFx && target_mode != ImageToolMode::CreativeFx {
            self.creative_fx_state.clear_byte_bend_interaction();
            self.creative_fx_state.cancel_render();
            self.cancel_creative_fx_thumbnail_batch();
        }
        if prev_mode == ImageToolMode::DecorrelationStretch
            && target_mode != ImageToolMode::DecorrelationStretch
        {
            self.cancel_decorrelation_stretch();
        }
        if prev_mode == ImageToolMode::Resize && target_mode != ImageToolMode::Resize {
            self.cancel_pixel_resize();
        }
        if prev_mode == ImageToolMode::Redact && target_mode != ImageToolMode::Redact {
            self.sam_state.reset_hover();
        }
        if target_mode == ImageToolMode::Redact
            && self.redaction_state.tool_type == RedactToolType::LamaInpaint
            && self.redaction_state.inpaint_mode == InpaintSelectionMode::PointSam
        {
            self.ensure_sam_worker();
            self.sync_sam_image();
        }
        if prev_mode == ImageToolMode::Ocr
            && target_mode != ImageToolMode::Ocr
            && self.ocr_state.in_progress
        {
            self.cancel_ocr();
        }
        if prev_mode == ImageToolMode::Barcode && target_mode != ImageToolMode::Barcode {
            self.cancel_barcode_scan();
        }
        if prev_mode == ImageToolMode::Deskew && target_mode != prev_mode {
            self.cancel_document_unwarp();
        }
        let leaving_active_image_tool = matches!(
            (prev_mode, self.bg_removal_operation),
            (
                ImageToolMode::RemoveBg,
                BgRemovalOperation::BackgroundRemoval
            ) | (ImageToolMode::DepthMap, BgRemovalOperation::DepthMap)
        );
        if leaving_active_image_tool && target_mode != prev_mode && self.bg_removal_in_progress {
            self.cancel_image_tool_process();
        }
        match target_mode {
            ImageToolMode::View
            | ImageToolMode::Crop
            | ImageToolMode::Deskew
            | ImageToolMode::Transform
            | ImageToolMode::Redact
            | ImageToolMode::Markup
            | ImageToolMode::Ocr
            | ImageToolMode::RemoveBg
            | ImageToolMode::DepthMap => {}
            ImageToolMode::PickColor | ImageToolMode::Palette => {
                self.invalidate_stale_palette_result();
                if !self.palette_state.is_extracted
                    || self.palette_state.extracted_colors.is_empty()
                {
                    self.run_palette_extraction();
                }
            }
            ImageToolMode::Resize => {
                self.resize_state.sync_from_image(&self.current_rgba);
            }
            ImageToolMode::Convert => {
                if !self.convert_state.output_matches(&self.input_stamp())
                    && !self.convert_state.is_encoding
                    && self.convert_state.params_dirty_at.is_none()
                {
                    self.schedule_conversion();
                }
            }
            ImageToolMode::DecorrelationStretch => {
                if !self.dcs_preview_is_current() && !self.dcs_state.is_computing {
                    self.update_decorrelation_stretch();
                }
            }
            ImageToolMode::Barcode => {
                // Decoding is explicitly user initiated. Entering this mode must
                // remain instant even for a multi-megapixel image.
            }
            ImageToolMode::FilmSim => {
                self.film_sim_state.auto_fitted = false;
                // Rerender when either the image or Film Look parameters changed.
                if !self.film_sim_preview_is_current() && !self.film_sim_state.is_rendering {
                    self.run_film_sim_render();
                }
                // Trigger thumbnail batch if not generated yet.
                if self.film_sim_state.stock_thumbnails.len()
                    + self.film_sim_state.pending_thumbnails.len()
                    < tools::all_film_stocks().len()
                    && !self.film_sim_state.is_generating_thumbnails
                {
                    self.run_thumbnail_batch();
                }
            }
            ImageToolMode::CreativeFx => {
                self.creative_fx_state
                    .select_fx(CreativeFxType::BasicControls);
                self.creative_fx_state.auto_fitted = false;
                // Re-entering after an image edit must not retain a hidden stale preview.
                if !self.creative_fx_preview_is_current() && !self.creative_fx_state.is_rendering {
                    self.run_creative_fx_render();
                }
                // Trigger thumbnail batch if not generated yet.
                if self.creative_fx_state.fx_thumbnails.len()
                    + self.creative_fx_state.pending_thumbnails.len()
                    < CreativeFxType::all().len()
                    && !self.creative_fx_state.is_generating_thumbnails
                {
                    self.run_creative_fx_thumbnail_batch();
                }
            }
        }
    }

    pub(super) fn render_toolbar(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        egui::Frame::NONE
            .fill(colors.recessed)
            .inner_margin(egui::Margin::from(egui::vec2(
                crate::ui_ext::PANEL_INSET,
                crate::ui_ext::CONTROL_GROUP_INSET_Y,
            )))
            .stroke(Stroke::new(1.0_f32, colors.border_subtle))
            .show(ui, |ui| {
                {
                    // Tool Modes
                    let modes = [
                        ImageToolMode::View,
                        ImageToolMode::Crop,
                        ImageToolMode::Deskew,
                        ImageToolMode::Transform,
                        ImageToolMode::Redact,
                        ImageToolMode::Markup,
                        ImageToolMode::PickColor,
                        ImageToolMode::Resize,
                        ImageToolMode::Convert,
                        ImageToolMode::Ocr,
                        ImageToolMode::Barcode,
                        ImageToolMode::RemoveBg,
                        ImageToolMode::DepthMap,
                        ImageToolMode::DecorrelationStretch,
                        ImageToolMode::FilmSim,
                        ImageToolMode::CreativeFx,
                    ];

                    let tabs: Vec<_> = modes
                        .iter()
                        .map(|&mode| crate::ui_tabs::Tab::new(mode, mode.label()).icon(mode.icon()))
                        .collect();
                    let selected = if self.active_mode == ImageToolMode::Palette {
                        ImageToolMode::PickColor
                    } else {
                        self.active_mode
                    };
                    if let Some(mode) =
                        crate::ui_tabs::TabBar::new("image_tools", selected, &tabs, palette)
                            .fill_width()
                            .show(ui)
                    {
                        self.set_tool_mode(mode);
                    }
                }
            });
    }
    fn render_save_dialog(&mut self, ctx: &egui::Context, palette: &AppPalette) -> bool {
        // Keep ownership for this whole frame, even if Save or Cancel closes the dialog.
        let save_modal_active = self.show_fallback_save_modal;
        if save_modal_active {
            egui::Area::new(egui::Id::unique("image_save_backdrop"))
                .order(egui::Order::Middle)
                .fixed_pos(ctx.content_rect().min)
                .show(ctx, |ui| {
                    let rect = ctx.content_rect();
                    ui.allocate_rect(rect, egui::Sense::click());
                    ui.painter().rect_filled(
                        rect,
                        0.0,
                        hex_to_c32_alpha(&palette.colors.canvas, 180),
                    );
                });
            egui::Window::new("Save Image As")
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .movable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(clip_ui::ui_ext::modal_window_frame(ctx, palette))
                .show(ctx, |ui| {
                    if clip_ui::ui_ext::modal_header(ui, Some(Icon::Save), "Save Image As", palette)
                    {
                        self.dismiss_save_as();
                    }
                    ui.label(egui::RichText::new("Enter destination file path:").strong());
                    ui.add_space(crate::ui_ext::SPACE_XS);
                    let path_field = ui.add_sized(
                        [
                            ui.available_width().clamp(260.0, 440.0),
                            crate::ui_ext::CONTROL_HEIGHT,
                        ],
                        egui::TextEdit::singleline(&mut self.fallback_save_path),
                    );
                    if Path::new(&self.fallback_save_path)
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("pcx"))
                    {
                        ui.label("PCX is lossless; transparency is composited on white.");
                    }
                    if self.fallback_save_needs_focus {
                        path_field.request_focus();
                        self.fallback_save_needs_focus = false;
                    }
                    if path_field.changed() {
                        self.reset_save_destination();
                    }
                    let confirm_overwrite = self.fallback_save_destination.is_some();
                    let checking = self.fallback_save_probe.is_some();
                    if confirm_overwrite {
                        ui.label("A file at this path already exists. Replace it?");
                    } else if checking {
                        ui.label("Checking destination…");
                    } else if let Some(error) = &self.fallback_save_error {
                        ui.label(
                            egui::RichText::new(error)
                                .color(hex_to_c32(&palette.harmonies.warm_attention)),
                        );
                    } else if self.save_requires_unused_destination() {
                        ui.label("Choose an unused filename for this RAW export.");
                    } else if self.file_source.is_some() {
                        ui.label("Choose an unused filename to save a copy.");
                    }
                    ui.add_space(crate::ui_ext::SPACE_SM);
                    ui.horizontal(|ui| {
                        let (role, label) = if confirm_overwrite {
                            (clip_ui::buttons::ButtonRole::Destructive, "Replace")
                        } else {
                            (clip_ui::buttons::ButtonRole::Primary, "Save")
                        };
                        if ui
                            .add_enabled(
                                !checking,
                                role.button_with_icon(Some(Icon::Save), label, palette),
                            )
                            .clicked()
                        {
                            self.request_save_as();
                        }
                        if ui
                            .add(clip_ui::buttons::ButtonRole::Secondary.button("Cancel", palette))
                            .clicked()
                        {
                            if confirm_overwrite {
                                self.reset_save_destination();
                            } else {
                                self.dismiss_save_as();
                            }
                        }
                    });
                });
        }

        save_modal_active
    }
}
