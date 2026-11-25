use super::*;
use crate::ui_ext::StatusMessage;

impl TextPreviewState {
    /// Triggers opening the text in the configured external editor (e.g. VS Code).
    pub fn trigger_escape_hatch(&mut self) {
        self.trigger_escape_hatch_with(|editor, command, target| {
            EscapeHatchLauncher::spawn_with_fallback(editor, command, target)
        });
    }

    pub(super) fn trigger_escape_hatch_with(
        &mut self,
        launch: impl FnOnce(&str, &str, &Path) -> Result<String, String>,
    ) {
        let editor = &self.editor_cmd;

        let mut staged = if self.path.is_none() {
            // Keep the file private and delete it unless an editor receives it.
            let ext = match self.language {
                "rs" => "rs",
                "py" => "py",
                "js" => "js",
                "ts" => "ts",
                "c" => "c",
                "cpp" => "cpp",
                "html" => "html",
                "json" => "json",
                "yaml" => "yaml",
                "toml" => "toml",
                "sh" => "sh",
                "md" => "md",
                _ => "txt",
            };

            let file = tempfile::Builder::new()
                .prefix("little_clip_preview_")
                .suffix(&format!(".{ext}"))
                .tempfile()
                .and_then(|mut file| {
                    file.write_all(self.content.as_bytes())?;
                    Ok(file)
                });
            match file {
                Ok(file) => Some(file),
                Err(error) => {
                    self.status_toast.set(
                        StatusMessage::error(format!("Failed to write temporary file: {error}")),
                        crate::ui_ext::feedback_time(),
                    );
                    return;
                }
            }
        } else {
            None
        };

        let target = self
            .path
            .as_deref()
            .or_else(|| staged.as_ref().map(|file| file.path()))
            .expect("text handoff has a source path or a staged file");
        match launch(editor, editor, target) {
            Ok(_) => {
                if let Some(file) = &mut staged {
                    file.disable_cleanup(true);
                }
                self.status_toast.clear();
            }
            Err(message) => self.status_toast.set(
                StatusMessage::error(message),
                crate::ui_ext::feedback_time(),
            ),
        }
    }

    /// Copies the full text content to the system clipboard.
    pub fn copy_all_to_clipboard(&mut self, ctx: &egui::Context) {
        ctx.copy_text(self.content.as_str().to_owned());
        if let Err(error) = little_clip_core::copy_text_to_system_clipboard(&self.content) {
            tracing::debug!(%error, "failed to copy text preview to system clipboard");
        }

        self.status_toast.clear();
    }

    /// Renders the complete preview modal UI.
    pub fn tick(&mut self, ctx: &egui::Context) {
        self.poll_markdown_link(ctx);
        self.service_search_jobs(ctx, BackgroundJobs::global(), Instant::now());
        if self.minimap_overflows && self.view_mode == TextViewMode::Raw {
            self.minimap_lines.start(
                Arc::clone(&self.content),
                self.language.to_owned(),
                BackgroundJobs::global(),
            );
            if self.minimap_lines.poll() {
                ctx.request_repaint();
            } else if !self.minimap_lines.ready && !self.minimap_lines.failed {
                ctx.request_repaint_after(std::time::Duration::from_millis(40));
            }
        }
        for preview in self.diagram_previews.values_mut() {
            preview.tick(ctx);
        }
    }

    pub fn render_ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        close: &mut bool,
    ) {
        self.render_ui_with_modes(ui, ctx, palette, close, |_| {}, None)
    }

    pub(crate) fn render_ui_with_modes(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
        close: &mut bool,
        modes: impl FnOnce(&mut egui::Ui),
        notice: Option<&str>,
    ) {
        if self.view_mode != TextViewMode::RenderedMarkdown {
            self.cancel_diagram_previews();
        }

        let now = crate::ui_ext::feedback_time();

        self.poll_markdown_link(ctx);
        self.handle_shortcuts(ctx, close);

        let trailing = usize::from(self.content.ends_with(['\n', '\r']));
        let total_lines = self
            .line_first_fragment
            .len()
            .saturating_sub(trailing)
            .max(1);
        let total_chars = self.character_count;
        let icon = if self.is_markdown {
            Icon::Book
        } else if self.language != "txt" {
            Icon::Code
        } else {
            Icon::Text
        };
        let lang_label = self.language.to_uppercase();
        let title = self.title.clone();

        let editor_hatch = EscapeHatch::new(
            format!("Open in {}", self.editor_cmd),
            self.editor_cmd.clone(),
            format!("Open in {}", self.editor_cmd),
        )
        .with_icon(Icon::Pencil);

        let mut shell = StudioShell::new(title, icon, palette, close)
            .with_badge(lang_label, Some(hex_to_c32(&palette.harmonies.base)))
            .with_escape_hatch(editor_hatch)
            .with_footer_hints("Ctrl+F: Find • Esc: Close/Dismiss")
            .with_footer_readout(format!("{} lines • {} chars", total_lines, total_chars));

        egui::Frame::NONE
            .fill(hex_to_c32(&palette.colors.canvas))
            .inner_margin(egui::Margin::from(crate::ui_ext::SPACE_MD))
            .show(ui, |ui| {
                // Header (Zone 1)
                let actions = |ui: &mut egui::Ui| self.render_header_actions(ui, ctx, palette);
                let clicked_hatch = if ui.available_width() >= 900. {
                    shell.render_header_with_title_actions(ui, modes, actions)
                } else {
                    let clicked = shell.render_header(ui, actions);
                    modes(ui);
                    clicked
                };
                if let Some(text) = notice {
                    ui.label(text);
                }

                if clicked_hatch.is_some() {
                    self.trigger_escape_hatch();
                }

                if shell.is_closed() {
                    return;
                }

                if self.can_go_back_in_markdown()
                    && ui
                        .add(
                            clip_ui::buttons::ButtonRole::Secondary
                                .button("Back to document", palette),
                        )
                        .on_hover_text("Return to the previous reading position [Alt+Left]")
                        .clicked()
                {
                    self.go_back_in_markdown();
                }

                if self.resolving_markdown_link() {
                    ui.weak("Resolving link…");
                }

                // Zone 2b: Find Toolbar (if open)
                if self.show_find {
                    if self.view_mode == TextViewMode::SubtitleTimeline {
                        self.show_subtitle_source();
                    } else if self.view_mode == TextViewMode::RenderedMarkdown {
                        self.switch_view_mode(TextViewMode::Raw);
                        self.cancel_diagram_previews();
                    }
                    self.render_search_toolbar(ui, palette);
                }

                ui.add_space(crate::ui_ext::SPACE_XS);

                // Zone 3: Main text viewport
                shell.body_above_footer(ui, self.status_toast.active(now).cloned(), now, |ui| {
                    match self.view_mode {
                        TextViewMode::RenderedMarkdown => {
                            self.render_markdown_view(ui, palette);
                        }
                        TextViewMode::SubtitleTimeline => {
                            if let Some(viewer) = &mut self.subtitle_view {
                                viewer.show(ui, palette);
                            }
                        }
                        TextViewMode::Raw => {
                            if let Some(error) = &self.subtitle_error {
                                ui.colored_label(
                                    ui.visuals().error_fg_color,
                                    format!("Cue timeline unavailable: {error}"),
                                );
                            }
                            self.render_raw_code_view(ui, palette);
                        }
                    }
                });
            });
    }

    pub(super) fn handle_shortcuts(&mut self, ctx: &egui::Context, close: &mut bool) {
        if self.can_go_back_in_markdown()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft))
        {
            self.go_back_in_markdown();
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.show_find {
                self.show_find = false;
            } else {
                *close = true;
            }
        }

        if !ctx.egui_wants_keyboard_input()
            && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::F))
        {
            self.show_find = true;
            self.focus_find_input = true;
        }
    }

    pub(super) fn render_header_command_buttons(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
    ) {
        let copy_btn = clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
            Some(Icon::Copy),
            "Copy All",
            palette,
        );
        if ui.add(copy_btn).clicked() {
            self.copy_all_to_clipboard(ctx);
        }

        let find_fg = if self.show_find {
            ui.visuals().selection.stroke.color
        } else {
            ui.visuals().text_color()
        };
        if clip_ui::buttons::toggle(
            ui,
            &mut self.show_find,
            (
                Icon::Search.image_tinted(crate::ui_ext::CONTROL_ICON_SIZE, find_fg),
                "Find (Ctrl+F)",
            ),
        )
        .changed()
            && self.show_find
        {
            self.focus_find_input = true;
        }
    }

    pub(super) fn render_header_toggle_buttons(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        if self.subtitle_view.is_some() {
            let tabs = [
                crate::ui_tabs::Tab::new(TextViewMode::SubtitleTimeline, "Cue timeline"),
                crate::ui_tabs::Tab::new(TextViewMode::Raw, "Raw / Code"),
            ];
            if let Some(mode) =
                crate::ui_tabs::TabBar::new("subtitle_views", self.view_mode, &tabs, palette)
                    .show(ui)
            {
                if mode == TextViewMode::Raw {
                    self.show_subtitle_source();
                } else {
                    self.view_mode = mode;
                }
            }
        }

        ui.add_enabled_ui(self.view_mode != TextViewMode::SubtitleTimeline, |ui| {
            let wrap_fg = if self.wrap_lines {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().text_color()
            };
            clip_ui::buttons::toggle(
                ui,
                &mut self.wrap_lines,
                (
                    Icon::Wrap.image_tinted(crate::ui_ext::CONTROL_ICON_SIZE, wrap_fg),
                    "Wrap",
                ),
            )
            .on_hover_text("Toggle line-wrapping on/off");
        });
        ui.add_enabled_ui(self.view_mode == TextViewMode::Raw, |ui| {
            let num_fg = if self.show_line_numbers {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().text_color()
            };
            clip_ui::buttons::toggle(
                ui,
                &mut self.show_line_numbers,
                (
                    Icon::Code.image_tinted(crate::ui_ext::CONTROL_ICON_SIZE, num_fg),
                    "Lines",
                ),
            )
            .on_hover_text("Toggle line numbers gutter");
        });

        if self.is_markdown {
            let tabs = [
                crate::ui_tabs::Tab::new(TextViewMode::RenderedMarkdown, "Rendered MD")
                    .icon(Icon::Book),
                crate::ui_tabs::Tab::new(TextViewMode::Raw, "Raw / Code").icon(Icon::Code),
            ];
            if let Some(mode) =
                crate::ui_tabs::TabBar::new("markdown_views", self.view_mode, &tabs, palette)
                    .show(ui)
            {
                self.switch_view_mode(mode);
            }
        }
    }

    pub(super) fn render_header_actions(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        palette: &AppPalette,
    ) {
        self.render_header_command_buttons(ui, ctx, palette);
        self.render_header_toggle_buttons(ui, palette);
    }
}
