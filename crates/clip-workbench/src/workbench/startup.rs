use super::*;

impl WorkbenchApp {
    pub(crate) fn set_status_message(&mut self, message: impl Into<String>) {
        self.status_msg.set(
            ui_ext::StatusMessage::error(message),
            ui_ext::feedback_time(),
        );
    }

    pub(crate) fn clear_status_message(&mut self) {
        self.status_msg.clear();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Startup arguments mirror independent CLI launch modes shared by the desktop host"
    )]
    pub(crate) fn new(
        ctx: egui::Context,
        start_with_diff: bool,
        start_with_binary_diff: bool,
        initial_audio: Option<PathBuf>,
        initial_image: Option<PathBuf>,
        initial_pdf: Option<PathBuf>,
        initial_midi: Option<PathBuf>,
        initial_scene: Option<PathBuf>,
        initial_sheet: Option<PathBuf>,
        initial_text: Option<PathBuf>,
        open_component_gallery: bool,
        start_node_machine: bool,
        start_auto_actions: bool,
    ) -> Self {
        let mut config = AppConfig::load();
        // Desktop monitor mirror is always upright (no 180 flip)
        config.display.rotate_180 = false;
        let ui_palette = ui_appearance::palette(config.workbench.appearance);
        let state = Arc::new(SlotManager::default());
        let state_rx = state_sync::spawn_state_poller(ctx);

        let canvas_state = NodeCanvasState::new();
        let recipes = load_all_recipes();

        let audio_preview = initial_audio.map(|p| {
            let title = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "Audio file".to_string());
            AudioPreviewState::new(p, title).with_editor(config.audio.editor.clone())
        });

        let rolling_audio_strip = Some(RollingAudioStripState::new(config.audio.dadaspec));
        let mut startup_viewers = VecDeque::new();
        if let Some(audio) = audio_preview {
            startup_viewers.push_back(ViewerSession::Shared(Studio::Audio(Box::new(audio))));
        }
        if let Some(path) = initial_image {
            startup_viewers.push_back(ViewerSession::ImageLoading(ImageLoadJob::new(
                ImageLoadSource::File(path),
            )));
        }
        if let Some(path) = initial_pdf {
            startup_viewers.push_back(ViewerSession::Shared(Studio::Pdf(
                PdfEditorState::new(path).into(),
            )));
        }
        if let Some(path) = initial_scene {
            startup_viewers.push_back(scene_file_viewer(path, &config));
        }
        let startup_file_loads = [
            initial_sheet.map(StartupFileLoad::Sheet),
            initial_text.map(StartupFileLoad::Text),
            initial_midi.map(StartupFileLoad::Midi),
        ]
        .into_iter()
        .flatten()
        .collect();

        let view = if start_node_machine {
            WorkbenchView::NodeMachine
        } else if start_auto_actions {
            WorkbenchView::AutoActions
        } else {
            WorkbenchView::Palette
        };

        let mut app = Self {
            #[cfg(feature = "docs")]
            example: false,
            vector_runtime: None,
            state,
            state_rx,
            state_loaded: false,
            daemon_mutation: None,
            startup_comparison: (!open_component_gallery
                && (start_with_diff || start_with_binary_diff))
                .then_some(start_with_binary_diff),
            view,
            tools: Default::default(),
            canvas_state,
            recipes,
            search_query: String::new(),
            palette_search_needs_focus: true,
            selected_action_index: 0,
            selected_slots: vec![SlotId::LeftHand],
            inspector_text_preview_cache: None,
            status_msg: Default::default(),
            appearance_sync: AppearanceSync::default(),
            renderer: None,
            mirror_job: None,
            mirror_error: None,
            mirror_animated: false,
            native_mirror_mode: std::env::var("LITTLE_CLIP_NATIVE_MIRROR")
                .is_ok_and(|value| value == "1")
                .then_some(shell::native_mirror::MirrorPresentation::Native),
            native_mirror_data: None,
            palette_ops: None,
            palette_ops_job: None,
            ui_palette,
            mirror_texture: None,
            dirty_mirror: true,
            in_app_prompt: None,
            viewer: None,
            active_image_key: None,
            retained_image_session: None,
            pending_image_close: false,
            timeline_load: None,
            leave_studio: None,
            startup_viewers,
            startup_file_loads,
            image_load_job: None,
            text_load_job: None,
            linked_document: None,
            link_back: None,
            spreadsheet_load_job: None,
            midi_load_job: None,
            office_load_job: None,
            rolling_editor_job: None,
            rolling_audio_strip,
            dragging_slot: None,
            config,
            appearance_applied: false,
        };

        if open_component_gallery {
            match component_gallery::ComponentGalleryState::new() {
                Ok(gallery) => app.viewer = Some(ViewerSession::ComponentGallery(gallery)),
                Err(error) => {
                    app.set_status_message(format!("Cannot open component gallery: {error}"))
                }
            }
        }

        if app.viewer.is_none() && app.startup_comparison.is_none() {
            app.advance_startup();
        }

        app
    }

    pub(crate) fn advance_startup(&mut self) {
        if !self.retain_current_image_session() {
            self.pending_image_close = true;
            return;
        }
        self.viewer = self.startup_viewers.pop_front();
        self.active_image_key = None;
        if self.viewer.is_none()
            && let Some(load) = self.startup_file_loads.pop_front()
        {
            match load {
                StartupFileLoad::Sheet(path) => {
                    self.start_spreadsheet_load(SpreadsheetLoadSource::File(path))
                }
                StartupFileLoad::Text(path) => self.start_text_file_load(path),
                StartupFileLoad::Midi(path) => self.start_midi_load(path),
                StartupFileLoad::Timeline(project) => self.start_timeline(project),
            }
        }
    }
}
