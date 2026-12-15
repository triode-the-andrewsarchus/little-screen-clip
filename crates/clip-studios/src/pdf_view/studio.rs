use super::navigation::LeftTab;
use super::*;

impl PdfEditorState {
    pub fn tick(&mut self, ctx: &egui::Context) {
        let now = crate::ui_ext::feedback_time();
        self.poll_existing_ocr(ctx, now);
        self.poll_info_worker(ctx, now);
        self.poll_preview_worker(ctx);
        self.poll_edit_worker(ctx, now);
        self.poll_document_tools(ctx, now);
        self.tick_navigation(ctx);
        self.poll_decode_worker(ctx);
        self.schedule_page_decode(ctx);
    }

    pub fn render_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &little_clip_core::palette::AppPalette,
        close: &mut bool,
    ) {
        let now = crate::ui_ext::feedback_time();
        let navigation_escape = self.navigation_shortcuts(ctx);
        if !navigation_escape
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.file_write_pending() {
                self.status_toast
                    .set("PDF edit is still running; wait for it to finish", now);
            } else {
                *close = true;
                return;
            }
        }
        self.page_shortcuts(ctx);
        if !self.source.read_only()
            && !ctx.egui_wants_keyboard_input()
            && !self.document_tools.ocr_busy()
        {
            if ctx.input(|input| {
                input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace)
            }) {
                self.delete_current_page(now);
            }
            if ctx.input(|input| input.key_pressed(egui::Key::R)) {
                self.rotate_current_page(90, now);
            }
        }
        self.texture_frame += 1;
        self.decode_requests.clear();
        if let Some(page) = self.selected_page {
            self.ensure_page_texture(page, ctx);
        }
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        egui::Frame::NONE.fill(colors.canvas).inner_margin(egui::Margin::from(crate::ui_ext::SPACE_MD))
            .show(ui, |ui| {
                let read_only = self.source.read_only();
                let mut rotate = false;
                let mut delete = false;
                let mut shell = StudioShell::new(&self.title, Icon::Pdf, palette, close)
                    .with_footer_hints(if read_only { "Drag: Pan | Scroll: Zoom | Click thumbnail: Select page" } else { "Drag text: Select | Ctrl+C: Copy | Right-click image: Copy | Space-drag: Pan | Scroll: Zoom | T: ToC" })
                    .with_footer_readout(self.selected_page.map(|page| format!("Page {page} of {}", self.page_count)).unwrap_or_default());
                if self.page_count > 0 {
                    shell = shell.with_badge(format!("{} pages", self.page_count), None);
                }
                if !read_only {
                    shell = shell.with_escape_hatch(EscapeHatch::primary("Okular", "okular", "Open PDF in Okular").with_icon(Icon::Pdf));
                }
                let hatch = shell.render_header(ui, |ui| {
                    (rotate, delete) = self.render_document_actions(ui, palette);
                });
                if let Some(0) = hatch { EscapeHatchLauncher::launch("PDF Viewer", "okular", &self.path, &mut self.status_toast, now); }
                if rotate { self.rotate_current_page(90, now); }
                if delete { self.delete_current_page(now); }
                ui.separator();
                self.render_docked_body(ui, ctx, palette);
                let toast = self.status_toast.active(now).cloned();
                shell.render_footer(ui, &toast, now);
            });
        if let Some(page) = self.selected_page {
            self.ensure_page_texture(page, ctx);
        }
        if self.file_write_pending() {
            *close = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn render_document_actions(
        &mut self,
        ui: &mut egui::Ui,
        palette: &little_clip_core::palette::AppPalette,
    ) -> (bool, bool) {
        if self.source.read_only() {
            if !self.source_warnings.is_empty() {
                ui.colored_label(ui.visuals().warn_fg_color, "Paper artwork unavailable")
                    .on_hover_text(self.source_warnings.join("\n"));
            }
            return (false, false);
        }
        let enabled = self.info_job.is_none()
            && !self.edit_in_progress
            && !self.document_tools.ocr_busy()
            && self.selected_page.is_some();
        self.navigation_buttons(ui, palette);
        let rotate = ui
            .add_enabled(
                enabled,
                clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
                    Some(Icon::RotateCw),
                    "Rotate [R]",
                    palette,
                ),
            )
            .clicked();
        let delete = ui
            .add_enabled(
                enabled,
                clip_ui::buttons::ButtonRole::Destructive.button_with_icon(
                    Some(Icon::Trash),
                    "Delete [Del]",
                    palette,
                ),
            )
            .clicked();
        (rotate, delete)
    }

    fn render_docked_body(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        let height = (ui.available_height() - 32.0).max(100.0);
        let gaps = ui.spacing().item_spacing.x * 2.0 + 1.0;
        let right_visible = self.navigation.right.is_some();
        let content =
            (ui.available_width() - gaps * if right_visible { 2.0 } else { 1.0 }).max(0.0);
        let left = (content * 0.22).clamp(160.0, 260.0).min(content * 0.3);
        let right = if right_visible {
            (content * 0.25).clamp(210.0, 310.0).min(content * 0.3)
        } else {
            0.0
        };
        let center = (content - left - right).max(0.0);
        ui.horizontal(|ui| {
            self.render_pane(ui, Vec2::new(left, height), palette, |state, ui| {
                if state.source.read_only() {
                    ui.label("Pages");
                } else {
                    state.navigation.left_tabs(ui, palette);
                }
                ui.separator();
                match state.navigation.left {
                    LeftTab::Pages => state.render_page_thumbnails(ui, ctx, palette),
                    LeftTab::Contents => {
                        if let Some(page) = state.navigation.render_contents(ui, ctx) {
                            state.selected_page = Some(page);
                        }
                    }
                }
            });
            ui.separator();
            self.render_pane(ui, Vec2::new(center, height), palette, |state, ui| {
                state.render_page_canvas(ui, ctx, palette);
            });
            if right_visible {
                ui.separator();
                self.render_pane(ui, Vec2::new(right, height), palette, |state, ui| {
                    state.render_right_bar(ui, ctx, palette)
                });
            }
        });
    }

    fn render_pane(
        &mut self,
        ui: &mut egui::Ui,
        size: Vec2,
        palette: &little_clip_core::palette::AppPalette,
        render: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Min), |ui| {
            ui.set_width(size.x);
            ui.set_height(size.y);
            egui::Frame::NONE
                .fill(colors.recessed)
                .stroke(Stroke::new(1.0_f32, colors.panel))
                .corner_radius(CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS))
                .inner_margin(egui::Margin::from(crate::ui_ext::SPACE_SM))
                .show(ui, |ui| render(self, ui));
        });
    }

    fn render_page_thumbnails(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let reveal_selected = std::mem::take(&mut self.navigation.reveal_selected_page);
        egui::ScrollArea::vertical()
            .id_salt("pdf-page-thumbnails")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let fallback_dims = self
                    .pages
                    .iter()
                    .find_map(|page| page.raster.as_ref().map(|raster| raster.dimensions()))
                    .unwrap_or((595, 842));
                let pages = self
                    .pages
                    .iter()
                    .map(|page| {
                        (
                            page.page_num,
                            page.raster
                                .as_ref()
                                .map(|raster| raster.dimensions())
                                .unwrap_or(fallback_dims),
                            page.error.is_some(),
                        )
                    })
                    .collect::<Vec<_>>();
                for (page, (width, height), failed) in pages {
                    let selected = self.selected_page == Some(page);
                    let accent = crate::hex_to_c32(&palette.harmonies.base);
                    let thumbnail = egui::Frame::NONE
                        .fill(colors.canvas)
                        .stroke(Stroke::new(
                            if selected { 2.0_f32 } else { 1.0_f32 },
                            if selected { accent } else { colors.panel },
                        ))
                        .corner_radius(CornerRadius::from(crate::ui_ext::CONTROL_CORNER_RADIUS))
                        .inner_margin(egui::Margin::from(crate::ui_ext::ITEM_SPACING_Y))
                        .show(ui, |ui| {
                            let aspect = width.max(1) as f32 / height.max(1) as f32;
                            let image_width =
                                (130.0 * aspect).min((ui.available_width() - 10.0).max(20.0));
                            let size = Vec2::new(image_width, image_width / aspect);
                            let visible = ui.is_rect_visible(egui::Rect::from_min_size(
                                ui.next_widget_position(),
                                size,
                            ));
                            let texture = visible
                                .then(|| self.ensure_page_texture(page, ctx))
                                .flatten();
                            let clicked = if let Some(texture) = texture {
                                ui.add(egui::Button::image(egui::load::SizedTexture::new(
                                    texture, size,
                                )))
                                .clicked()
                            } else {
                                ui.add(
                                    egui::Button::new(if failed { "Unavailable" } else { "…" })
                                        .min_size(size),
                                )
                                .clicked()
                            };
                            if clicked {
                                self.selected_page = Some(page);
                            }
                            ui.label(
                                egui::RichText::new(format!("Page {page}"))
                                    .strong()
                                    .color(colors.text_primary),
                            );
                        });
                    if selected && reveal_selected {
                        thumbnail.response.scroll_to_me(None);
                    }
                    ui.add_space(crate::ui_ext::ITEM_SPACING_Y);
                }
            });
    }

    fn render_page_canvas(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        self.detail.select(self.selected_page);
        let show_loading = crate::ui_ext::debounced_busy(
            ctx,
            ui.scope_id().with("pdf_info_loading"),
            self.selected_page.is_none() && self.info_job.is_some(),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let page_busy_id = ui.scope_id().with("pdf_page_loading");
        let Some(page_num) = self.selected_page else {
            crate::ui_ext::debounced_busy(
                ctx,
                page_busy_id,
                false,
                crate::ui_ext::LOADING_SHOW_DELAY_SECS,
            );
            ui.centered_and_justified(|ui| {
                if self.info_job.is_none() {
                    ui.label("No document pages available. Reload the file to try again.");
                } else if show_loading {
                    ui.label("Loading pages…");
                }
            });
            return;
        };
        self.ensure_page_texture(page_num, ctx);
        self.viewport.select_page(page_num);
        ui.horizontal(|ui| {
            if ui
                .add(
                    clip_ui::buttons::ButtonRole::Secondary
                        .button("Fit", palette)
                        .compact(),
                )
                .clicked()
            {
                self.viewport.zoom = 1.0;
                self.viewport.pan = Vec2::ZERO;
            }
            ui.label(format!("{:.0}%", self.viewport.zoom * 100.0));
        });
        ui.separator();
        if let Some(error) = &self.document_tools.layout_error {
            ui.collapsing("Text selection unavailable", |ui| {
                ui.label(error);
            });
        }
        let page = self.pages.iter().find(|page| page.page_num == page_num);
        if let Some(error) = page.and_then(|page| page.error.as_deref()) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let texture = page.and_then(|page| page.texture.as_ref());
        let dimensions = page
            .and_then(|page| page.raster.as_ref())
            .map(|raster| raster.dimensions())
            .unwrap_or_default();
        let error = page.and_then(|page| page.error.as_ref());
        let show_spinner = crate::ui_ext::debounced_busy(
            ctx,
            page_busy_id,
            texture.is_none() && error.is_none(),
            crate::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if let Some(texture) = texture {
            let layout = self.document_tools.layout_for(page_num);
            let viewport =
                egui::Rect::from_min_size(ui.next_widget_position(), ui.available_size());
            let page_rect = self.viewport.page_rect(viewport, dimensions);
            self.viewport.pan_with_primary = layout.as_ref().is_none_or(|layout| {
                self.document_tools
                    .interaction
                    .prepare(ui, page_rect, layout)
            });
            let response = self.viewport.show(ui, texture.id(), dimensions);
            let page_rect = self.viewport.page_rect(response.rect, dimensions);
            self.detail.show(
                ui,
                response.rect,
                page_rect,
                texture.size(),
                detail::DetailSource {
                    path: &self.path,
                    check: &self.read_check,
                    backend: self.source,
                },
            );
            if let Some(layout) = layout
                && let Some(image) = self.document_tools.interaction.show(
                    ui,
                    &response,
                    page_rect,
                    &layout,
                    &self.navigation.query,
                )
            {
                self.copy_pdf_image(image);
            }
        } else {
            let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
            ui.centered_and_justified(|ui| {
                if let Some(error) = error {
                    ui.label(egui::RichText::new(error).color(colors.text_primary));
                } else if show_spinner {
                    ui.add(egui::Spinner::new().size(crate::ui_ext::CONTROL_ICON_SIZE));
                }
            });
        }
    }
}
