use super::*;
use clip_ui::buttons::ButtonRole;

#[derive(Clone)]
pub(super) enum MapTarget {
    File(PathBuf),
    Location(String),
}

fn geographic_path(path: &std::path::Path) -> bool {
    use little_clip_core::file_format::Format;
    Format::for_path(path) == Some(Format::Geography)
}

fn file_manager_request(target: MapTarget) -> std::io::Result<little_clip_core::CommandRequest> {
    use little_clip_core::{CommandRequest, kernel_interface};
    use std::os::fd::AsRawFd;

    let binary = std::env::current_exe()?.with_file_name("clip-file-manager");
    let request = CommandRequest::new(binary);
    match target {
        MapTarget::Location(text) => Ok(request.arg("--map-location").arg(text)),
        MapTarget::File(path) => {
            let path = std::path::absolute(path)?;
            let pinned = kernel_interface::pin(&path, true)?;
            if kernel_interface::classify_handle(&pinned)?.protected() {
                return Err(std::io::Error::other("Map source is not ordinary content"));
            }
            let file = if pinned.metadata()?.is_dir() {
                pinned
            } else {
                kernel_interface::open_content(
                    std::path::Path::new(&format!("/proc/self/fd/{}", pinned.as_raw_fd())),
                    true,
                )?
            };
            let (request, descriptor) = request.inherit_handle(&file)?;
            Ok(request
                .arg("--internal-map-file-fd")
                .arg(descriptor.to_string())
                .arg(path))
        }
    }
}

impl WorkbenchApp {
    pub(crate) fn retire_hidden_rolling_audio(&mut self) {
        let hidden = self.view != WorkbenchView::Palette
            || self.viewer.is_some()
            || self.in_app_prompt.is_some()
            || self.image_load_job.is_some()
            || self.text_load_job.is_some()
            || self.office_load_job.is_some();
        if hidden && let Some(strip) = &mut self.rolling_audio_strip {
            strip.stop();
        }
    }

    pub fn is_audio_region_active(&self) -> bool {
        self.view == WorkbenchView::Palette
            && self
                .rolling_audio_strip
                .as_ref()
                .is_some_and(|s| s.selected_region.is_some())
    }

    pub(crate) fn tick_viewer(&mut self, ctx: &egui::Context) {
        self.retire_hidden_rolling_audio();
        if let Some(strip) = &mut self.rolling_audio_strip {
            strip.tick(ctx);
        }
        match self.viewer.as_mut() {
            Some(ViewerSession::Diff(state)) => state.tick(ctx),
            Some(ViewerSession::BinaryDiff(state)) => state.tick(ctx),
            Some(ViewerSession::Audio(state)) => state.tick(ctx),
            Some(ViewerSession::Image(state)) => state.tick(ctx),
            Some(ViewerSession::Pdf(state)) => state.tick(ctx),
            Some(ViewerSession::Midi(state)) => state.tick(ctx),
            Some(ViewerSession::Model3d(state)) => state.tick(ctx),
            Some(ViewerSession::Splat(state)) => state.tick(ctx),
            Some(ViewerSession::TextEditor(state)) => state.tick(ctx),
            Some(ViewerSession::Text(state)) => state.tick(ctx),
            Some(
                ViewerSession::ImageLoading(_)
                | ViewerSession::Spreadsheet(_)
                | ViewerSession::ComponentGallery(_),
            )
            | None => {}
        }
        if let Some((_, state)) = self.retained_image_session.as_mut()
            && state.poll_cached_jobs()
        {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(crate) fn render_modal_viewers(&mut self, root: &mut egui::Ui) -> bool {
        let ctx = &root.ctx().clone();
        if self.render_prompt_modal(ctx) {
            return true;
        }

        let Some(viewer) = self.viewer.as_mut() else {
            if self.image_load_job.is_some()
                || self.text_load_job.is_some()
                || self.office_load_job.is_some()
                || self.spreadsheet_load_job.is_some()
                || self.midi_load_job.is_some()
            {
                let mut cancel = false;
                show_viewer_panel(root, |ui| {
                    let message = if self.image_load_job.is_some() {
                        "Loading image…"
                    } else if self.office_load_job.is_some() {
                        "Converting document…"
                    } else if self.spreadsheet_load_job.is_some() {
                        "Loading spreadsheet…"
                    } else if self.midi_load_job.is_some() {
                        "Loading MIDI…"
                    } else {
                        "Loading text…"
                    };
                    ui.allocate_ui_with_layout(
                        ui.available_size().max(egui::vec2(1.0, 120.0)),
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add(egui::Spinner::new().size(20.0));
                                ui.add_space(ui_ext::SPACE_XS);
                                ui.label(message);
                                ui.add_space(ui_ext::SPACE_SM);
                                cancel = ui
                                    .add(
                                        ButtonRole::Secondary
                                            .button("Cancel [Esc]", &self.ui_palette),
                                    )
                                    .clicked();
                            });
                        },
                    );
                });
                if cancel || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                    self.cancel_preview_loads();
                    self.advance_startup();
                }
                ctx.request_repaint_after(Duration::from_millis(40));
                return true;
            }
            return false;
        };
        let mut close = self.pending_image_close;
        let mut pdf_dirty = false;
        let mut gallery_open_request = None;
        match viewer {
            ViewerSession::Diff(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
            }
            ViewerSession::BinaryDiff(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
            }
            ViewerSession::Audio(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
                if close {
                    state.stop();
                }
            }
            ViewerSession::ImageLoading(_) => {
                show_viewer_panel(root, |ui| {
                    ui.allocate_ui_with_layout(
                        ui.available_size().max(egui::vec2(1.0, 120.0)),
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            ui.vertical_centered(|ui| {
                                ui.add(egui::Spinner::new().size(20.0));
                                ui.add_space(ui_ext::SPACE_XS);
                                ui.label("Loading image…");
                                ui.add_space(ui_ext::SPACE_SM);
                                close = ui
                                    .add(
                                        ButtonRole::Secondary
                                            .button("Cancel [Esc]", &self.ui_palette),
                                    )
                                    .clicked();
                            });
                        },
                    );
                });
                close |= ctx.input(|input| input.key_pressed(egui::Key::Escape));
                ctx.request_repaint_after(Duration::from_millis(40));
            }
            ViewerSession::Image(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
            }
            ViewerSession::Spreadsheet(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
            }
            ViewerSession::Pdf(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
                pdf_dirty = close && state.dirty;
            }
            ViewerSession::Midi(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, &self.ui_palette, &mut close);
                });
                if close {
                    state.stop();
                }
            }
            ViewerSession::Model3d(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, &self.ui_palette, &mut close);
                });
            }
            ViewerSession::Splat(state) => {
                show_viewer_panel(root, |ui| state.render_ui(ui, &self.ui_palette, &mut close));
            }
            ViewerSession::TextEditor(state) => {
                show_viewer_panel(root, |ui| state.ui(ui, &self.ui_palette, &mut close));
            }
            ViewerSession::Text(state) => {
                show_viewer_panel(root, |ui| {
                    state.render_ui(ui, ctx, &self.ui_palette, &mut close);
                });
            }
            ViewerSession::ComponentGallery(state) => {
                if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
                    close = true;
                } else {
                    show_viewer_panel(root, |ui| {
                        state.render_ui(ui, &self.ui_palette, &mut close);
                    });
                    gallery_open_request = state.take_pending_open();
                }
            }
        }

        if !close && let Some(request) = gallery_open_request {
            self.viewer = Some(gallery_request_to_viewer_session(request, &self.config));
            self.active_image_key = None;
            ctx.request_repaint();
            return true;
        }

        let image_loading = self.image_load_job.is_some();
        let text_loading = self.text_load_job.is_some();
        if image_loading
            || text_loading
            || self
                .status_msg
                .message(ui_ext::feedback_time())
                .is_some_and(|message| {
                    message.starts_with("Image preview failed:")
                        || message.starts_with("Text preview failed:")
                })
        {
            let rolling_banner_visible = self.rolling_editor_job.is_some()
                || self
                    .status_msg
                    .message(ui_ext::feedback_time())
                    .is_some_and(|message| {
                        message.starts_with("Could not open rolling audio selection:")
                    });
            let overlay_y = if rolling_banner_visible { 56.0 } else { 12.0 };
            egui::Area::new(egui::Id::unique("image_load_status"))
                .order(egui::Order::Foreground)
                .fade_in(false)
                .anchor(egui::Align2::RIGHT_TOP, [-12.0, overlay_y])
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if image_loading || text_loading {
                                ui.add(egui::Spinner::new().size(ui_ext::CONTROL_ICON_SIZE));
                                ui.label(if image_loading {
                                    "Loading image…"
                                } else {
                                    "Loading text…"
                                });
                                if ui
                                    .add(ButtonRole::Secondary.button("Cancel", &self.ui_palette))
                                    .clicked()
                                {
                                    self.cancel_preview_loads();
                                }
                            } else if let Some(message) =
                                self.status_msg.message(ui_ext::feedback_time())
                            {
                                ui.label(message);
                                if ui
                                    .add(ButtonRole::Secondary.button("Dismiss", &self.ui_palette))
                                    .clicked()
                                {
                                    self.status_msg.clear();
                                }
                            }
                        });
                    });
                });
            if image_loading || text_loading {
                ctx.request_repaint_after(Duration::from_millis(40));
            }
        }
        if close {
            self.cancel_preview_loads();
            if !self.retain_current_image_session() {
                self.pending_image_close = true;
                ctx.request_repaint_after(Duration::from_millis(16));
                return true;
            }
            self.pending_image_close = false;
            self.active_image_key = None;
            self.advance_startup();
            self.dirty_mirror |= pdf_dirty;
            ctx.request_repaint();
        }
        true
    }

    pub(crate) fn render_prompt_modal(&mut self, ctx: &egui::Context) -> bool {
        self.render_prompt_modal_dispatch(ctx, |app, request| {
            app.submit_daemon_mutation(request, DaemonMutationKind::Action);
        })
    }

    pub(crate) fn render_prompt_modal_dispatch(
        &mut self,
        ctx: &egui::Context,
        dispatch: impl FnOnce(&mut Self, IpcRequest),
    ) -> bool {
        let pending = self.daemon_mutation.is_some();
        if let Some(prompt) = &mut self.in_app_prompt {
            let mut close_prompt = false;
            let mut submit_request: Option<IpcRequest> = None;

            let title = format!("Input Required — {}", prompt.recipe_name);
            let max_width = (ctx.content_rect().width() - 24.0).max(260.0);
            egui::Window::new(&title)
                .title_bar(false)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .default_width(480.0_f32.min(max_width))
                .max_width(max_width)
                .frame(clip_ui::ui_ext::modal_window_frame(ctx, &self.ui_palette))
                .show(ctx, |ui| {
                    if pending {
                        ui.disable();
                    }
                    close_prompt |= clip_ui::ui_ext::modal_header(
                        ui,
                        Some(Icon::Sparkles),
                        &title,
                        &self.ui_palette,
                    );

                    ui.label(
                        egui::RichText::new(&prompt.message)
                            .color(hex_to_c32(&self.ui_palette.colors.text_secondary)),
                    );

                    ui.add_space(crate::ui_ext::SPACE_SM);
                    let edit_resp = ui.add_sized(
                        [ui.available_width(), ui_ext::CONTROL_HEIGHT],
                        egui::TextEdit::singleline(&mut prompt.input_text)
                            .hint_text("Type input text here..."),
                    );

                    if prompt.first_frame {
                        edit_resp.request_focus();
                        prompt.first_frame = false;
                    }

                    let enter =
                        edit_resp.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter));

                    ui.add_space(crate::ui_ext::SPACE_MD);
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let submit_btn = ui.add(
                                ButtonRole::Primary
                                    .button("Execute & Run [Enter]", &self.ui_palette),
                            );
                            let cancel_btn = ui.add(
                                ButtonRole::Secondary.button("Cancel [Esc]", &self.ui_palette),
                            );

                            if !pending && (submit_btn.clicked() || enter) {
                                submit_request = Some(IpcRequest::ExecuteRecipeWithPrompt {
                                    recipe_name: prompt.recipe_name.clone(),
                                    prompt_text: Some(prompt.input_text.clone()),
                                });
                            }

                            if cancel_btn.clicked()
                                || ctx.input(|i| i.key_pressed(egui::Key::Escape))
                            {
                                close_prompt = true;
                            }
                        });
                    });
                });

            if let Some(request) = submit_request {
                dispatch(self, request);
                ctx.request_repaint();
            } else if close_prompt && !pending {
                self.in_app_prompt = None;
            }
            return true;
        }
        false
    }

    pub(crate) fn replace_viewer(&mut self, viewer: Option<ViewerSession>) {
        if !self.retain_current_image_session() {
            return;
        }
        self.cancel_preview_loads();
        self.active_image_key = None;
        self.pending_image_close = false;
        self.viewer = viewer;
    }

    pub(crate) fn open_slot_file_preview(&mut self, fp: &std::path::Path, is_image: bool) {
        if geographic_path(fp) || self.minecraft_map_available(fp) {
            self.open_geography_file(fp);
        } else if little_clip_core::file_format::is_midi(fp) {
            self.start_midi_load(fp.to_path_buf());
        } else if little_clip_scene::is_splat_file(fp) || is_3d_model_file(fp) {
            self.replace_viewer(Some(scene_file_viewer(fp.to_path_buf(), &self.config)));
        } else if is_image && little_clip_core::notebook::is_candidate_path(fp) {
            self.replace_viewer(Some(ViewerSession::Pdf(
                PdfEditorState::new_notebook_checked(
                    fp.to_path_buf(),
                    crate::file_source::ReadCheck::default(),
                )
                .into(),
            )));
        } else if little_clip_core::pdf::is_pdf_path(fp) {
            self.replace_viewer(Some(ViewerSession::Pdf(
                PdfEditorState::new(fp.to_path_buf()).into(),
            )));
        } else if little_clip_core::document::is_office_document(fp) {
            self.start_office_document_load(fp.to_path_buf());
        } else if is_spreadsheet_file(fp) {
            self.start_spreadsheet_load(SpreadsheetLoadSource::File(fp.to_path_buf()));
        } else if is_image || is_image_path(fp) {
            self.start_image_load(ImageLoadSource::File(fp.to_path_buf()));
        } else if little_clip_core::geography::trajectory::Trajectory::is_candidate(fp) {
            self.start_file_map_or_text_load(fp.to_path_buf());
        } else {
            self.prepare_preview_load();
            self.text_load_job = Some(TextPreviewLoadJob::from_file(
                fp.to_owned(),
                self.config.clone(),
                false,
                true,
            ));
        }
    }

    pub(super) fn geography_action(&mut self, ui: &mut egui::Ui) {
        if let Some(target) = self.map_target(ui.ctx())
            && ui
                .add(contextual_palette_action_button(
                    Some(Icon::Map),
                    "Open in map",
                    &self.ui_palette,
                ))
                .clicked()
            && self.open_map(target)
        {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn map_target(&self, ctx: &egui::Context) -> Option<MapTarget> {
        self.selected_slots.iter().find_map(|slot| {
            let item = self.state.get(*slot)?;
            if let Some(path) = self.palette_item(item)?.file.clone() {
                return self
                    .map_file_available(&path)
                    .then_some(MapTarget::File(path));
            }
            let ClipPayload::Text(text) = &item.payload else {
                return None;
            };
            if text.trim().len() > 128 {
                return None;
            }
            let key = egui::Id::unique("workbench-map-location");
            if let Some((id, target)) =
                ctx.data(|d| d.get_temp::<(uuid::Uuid, Option<MapTarget>)>(key))
                && id == item.id
            {
                return target;
            }
            let target = little_clip_core::geography::places::resolve(text)
                .map(|_| MapTarget::Location(text.trim().to_owned()));
            ctx.data_mut(|d| d.insert_temp(key, (item.id, target.clone())));
            target
        })
    }

    pub(super) fn minecraft_map_available(&self, path: &std::path::Path) -> bool {
        little_clip_core::minecraft::is_map_file(path)
            || self
                .renderer
                .as_ref()
                .is_some_and(|renderer| renderer.cached_minecraft_map_for_file(path))
    }

    fn map_file_available(&self, path: &std::path::Path) -> bool {
        geographic_path(path)
            || little_clip_core::minecraft::is_map_file(path)
            || self
                .renderer
                .as_ref()
                .is_some_and(|renderer| renderer.cached_map_for_file(path))
    }

    pub(super) fn open_geography_file(&mut self, path: &std::path::Path) {
        self.open_map(MapTarget::File(path.to_owned()));
    }

    fn open_map(&mut self, target: MapTarget) -> bool {
        match file_manager_request(target).and_then(|request| request.launch_handoff()) {
            Ok(()) => {
                self.clear_status_message();
                true
            }
            Err(error) => {
                self.set_status_message(format!("Could not open the map in Files: {error}"));
                false
            }
        }
    }

    pub(crate) fn open_slot_text_preview(&mut self, text: String, title: &str) {
        // A distinctive diagram header takes precedence over delimiter-based
        // table inference, but all actual parsing/layout stays on the workers.
        if little_clip_core::diagram::Format::from_snippet(&text).is_some() {
            self.start_text_preview_load(text, Some(title.into()));
            return;
        }
        if text.len() <= MAX_FILE_PATH_TEXT_BYTES {
            self.prepare_preview_load();
            self.text_load_job = Some(TextPreviewLoadJob::route_clipboard(
                text,
                title.into(),
                None,
            ));
            return;
        }
        self.start_spreadsheet_load(SpreadsheetLoadSource::Text {
            content: Arc::new(text),
            title: title.to_string(),
        });
    }

    pub(crate) fn open_slot_preview_modal(&mut self, item: &ClipItem) {
        if is_large_text_payload(item) {
            if let Some(text) = item.to_clipboard_text() {
                self.open_slot_text_preview(text, &item.title);
            }
            return;
        }
        if matches!(
            &item.payload,
            ClipPayload::Text(_) | ClipPayload::Markdown(_) | ClipPayload::Url(_)
        ) {
            if let Some(text) = item.to_clipboard_text() {
                if little_clip_core::diagram::Format::from_snippet(&text).is_some() {
                    self.start_text_preview_load(text, Some(item.title.clone()));
                } else {
                    self.prepare_preview_load();
                    self.text_load_job = Some(TextPreviewLoadJob::route_clipboard(
                        text,
                        item.title.clone(),
                        Some(item.clone()),
                    ));
                }
            }
            return;
        }
        let path = bounded_item_file_path(item);
        if is_pdf_clip_item(item, path.as_deref()) {
            if let Some(path) = path {
                self.replace_viewer(Some(ViewerSession::Pdf(PdfEditorState::new(path).into())));
            } else {
                self.set_status_message("PDF preview requires a local file path".to_owned());
            }
        } else if is_office_document_clip_item(item, path.as_deref()) {
            if let Some(path) = path {
                self.start_office_document_load(path);
            } else {
                self.set_status_message(
                    "Office document preview requires a local file path".to_owned(),
                );
            }
        } else if let Some(audio_path) = item.audio_path() {
            self.open_clipboard_audio(audio_path, item.title.clone());
        } else if matches!(&item.payload, ClipPayload::Image { .. }) {
            self.start_image_item_load(item, None);
        } else if let Some(path) = path {
            if is_image_path(&path) {
                self.start_clipboard_image_file(item.id, path);
            } else {
                self.open_slot_file_preview(&path, false);
            }
        } else if let Some(text) = item.to_clipboard_text() {
            self.open_slot_text_preview(text, &item.title);
        }
    }

    pub(super) fn open_clipboard_audio(&mut self, path: PathBuf, title: String) {
        self.replace_viewer(Some(ViewerSession::Audio(Box::new(
            AudioPreviewState::new(path, title).with_editor(self.config.audio.editor.clone()),
        ))));
    }

    pub(super) fn open_clipboard_location(&mut self, location: String) {
        self.open_map(MapTarget::Location(location));
    }

    pub(crate) fn check_inspector_text_preview(
        &mut self,
    ) -> Option<(SlotId, Option<PathBuf>, bool)> {
        let selected_item_ids = self
            .selected_slots
            .iter()
            .map(|slot| self.state.get(*slot).map(|item| item.id))
            .collect::<Vec<_>>();
        if let Some(cache) = &self.inspector_text_preview_cache
            && cache.selected_slots == self.selected_slots
            && cache.selected_item_ids == selected_item_ids
        {
            return cache.text_preview.clone();
        }

        let spreadsheet_slot = self.selected_slots.iter().copied().find(|slot| {
            let Some(item) = self.state.get(*slot) else {
                return false;
            };
            if self
                .palette_item(item)
                .and_then(|item| item.file.as_deref())
                .is_some_and(is_spreadsheet_file)
            {
                return true;
            }
            match &item.payload {
                ClipPayload::Text(text) | ClipPayload::Markdown(text) => {
                    text.len() > MAX_INLINE_TEXT_ROUTING_BYTES || looks_like_csv_text(text)
                }
                _ => false,
            }
        });
        let text_preview = self.selected_slots.iter().find_map(|slot| {
            let item = self.state.get(*slot)?;
            let file_path = self
                .palette_item(item)
                .and_then(|item| item.text_file.clone());
            let (file_path, is_markdown) = if let Some(path) = file_path {
                let is_markdown = path.extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown")
                });
                (Some(path), is_markdown)
            } else {
                let is_markdown = match &item.payload {
                    ClipPayload::Markdown(_) => true,
                    ClipPayload::Text(text)
                        if text.len() <= MAX_INLINE_MARKDOWN_CLASSIFICATION_BYTES =>
                    {
                        text_preview::detect_markdown_text(text)
                    }
                    // Preview construction performs full classification on its
                    // worker. This value only chooses the inspector's button label.
                    ClipPayload::Text(_) => false,
                    _ => item
                        .to_clipboard_text()
                        .is_some_and(|text| text_preview::detect_markdown_text(&text)),
                };
                (None, is_markdown)
            };
            Some((*slot, file_path, is_markdown))
        });

        self.inspector_text_preview_cache = Some(InspectorTextPreviewCache {
            selected_slots: self.selected_slots.clone(),
            selected_item_ids,
            text_preview: text_preview.clone(),
            spreadsheet_slot,
        });
        text_preview
    }
}

#[cfg(test)]
mod map_handoff_tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn map_launch_preserves_the_original_name_and_pins_the_open_file() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("map.gpx");
        std::fs::write(&path, b"original").unwrap();
        let request = file_manager_request(MapTarget::File(path.clone())).unwrap();
        let command = request.build_command();
        assert_eq!(
            command.get_program(),
            std::env::current_exe()
                .unwrap()
                .with_file_name("clip-file-manager")
        );
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args[0], "--internal-map-file-fd");
        assert_eq!(args[2], path.as_os_str());
        let fd = args[1].to_str().unwrap().parse().unwrap();
        std::fs::rename(&path, scratch.path().join("old")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        let mut opened = little_clip_core::process::duplicate_inherited_handle(fd).unwrap();
        let mut contents = String::new();
        opened.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "original");
    }
}
