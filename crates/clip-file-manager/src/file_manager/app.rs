use std::path::PathBuf;

use egui::{Key, Modifiers};
use little_clip_core::{AppConfig, palette::AppPalette};

use super::{FileManager, Navigation};
use crate::{ui_appearance, ui_ext};

fn central_panel_mode<R>(
    root: &mut egui::Ui,
    fullscreen: bool,
    browser_chrome: bool,
    colors: ui_appearance::WorkbenchColors,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let mut panel = egui::CentralPanel::default();
    if fullscreen {
        panel = panel.frame(egui::Frame::NONE.fill(egui::Color32::BLACK));
    } else if browser_chrome {
        panel = panel.frame(egui::Frame::NONE.fill(colors.canvas));
    }
    panel.show(root, add_contents)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DropDestination {
    Directory(PathBuf),
    Bookmark,
    ShelfCollected,
    ShelfHand(little_clip_core::HandSide),
    Pad(usize, bool),
}

impl DropDestination {
    fn at(
        browser: &FileManager,
        pads: &[(egui::Rect, usize)],
        point: egui::Pos2,
        append: bool,
    ) -> Option<Self> {
        if let Some((_, index)) = pads.iter().find(|(rect, _)| rect.contains(point)) {
            return Some(Self::Pad(*index, append));
        }
        if let Some((_, hand)) = browser
            .shelf_hand_drop_rects
            .iter()
            .find(|(rect, _)| rect.contains(point))
        {
            return Some(Self::ShelfHand(*hand));
        }
        if browser
            .shelf_collected_drop_rect
            .is_some_and(|rect| rect.contains(point))
        {
            return Some(Self::ShelfCollected);
        }
        if browser
            .bookmark_drop_rect
            .is_some_and(|rect| rect.contains(point))
        {
            return Some(Self::Bookmark);
        }
        browser
            .drop_targets
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(point))
            .map(|(_, path)| Self::Directory(path.clone()))
    }
}

struct FileManagerApp {
    webviews: egui_webview::WebViews,
    vector_runtime: Option<clip_ui::vectors::Runtime>,
    model_runtime: Option<clip_studios::model3d_view::GpuRuntime>,
    map_runtime: Option<clip_studios::geography::Runtime>,
    embroidery_runtime: Option<super::embroidery::gpu::Runtime>,
    browser: FileManager,
    viewers: super::viewers::Viewers,
    external: super::external::Launcher,
    palette: AppPalette,
    native: Option<super::native_drag::NativeDrag>,
    drop_destinations: std::collections::BTreeMap<u64, DropDestination>,
    pad_studio: Option<super::constellation::pad_interaction::StudioRequest>,
    closing: Option<Vec<egui::epaint::ClippedShape>>,
}

impl FileManagerApp {
    fn new(cc: &eframe::CreationContext<'_>, initial: Startup) -> Self {
        let ctx = &cc.egui_ctx;
        let vector_runtime =
            cc.gl
                .as_ref()
                .zip(cc.get_proc_address.as_deref())
                .and_then(|(gl, loader)| {
                    // SAFETY: eframe invokes its creator with this window's context
                    // current. Its matching loader is used only here, and on_exit
                    // releases the UI-thread runtime before eframe destroys the context.
                    unsafe { clip_ui::vectors::Runtime::install(ctx, gl, loader) }
                        .map_err(
                            |error| tracing::warn!(%error, "Native vector initialization failed"),
                        )
                        .ok()
                });
        let model_runtime = cc
            .gl
            .as_ref()
            .map(|gl| clip_studios::model3d_view::GpuRuntime::install(ctx, gl));
        let map_runtime = cc
            .gl
            .as_ref()
            .map(|gl| clip_studios::geography::Runtime::install(ctx, gl));
        let embroidery_runtime = cc
            .gl
            .as_ref()
            .map(|gl| super::embroidery::gpu::Runtime::install(ctx, gl));
        let config = AppConfig::load();
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::unique("audio_dadaspec"),
                config.file_manager.audio_dadaspec,
            )
        });
        let palette = ui_appearance::palette(config.workbench.appearance);
        ui_ext::configure_workbench_style(ctx);
        ui_appearance::apply_visuals(ctx, &palette);
        let mut browser = FileManager::default();
        browser
            .constellation
            .configure_pad_keys(&config.file_manager.constellation_pad_keys);
        browser.search.settings = config.file_manager.search.clone();
        if !browser.search.settings.roots.is_empty()
            && let Err(error) = browser.search_service()
        {
            browser.search.error = Some(error);
        }
        browser.bookmarks = super::bookmarks::Bookmarks::for_user(&browser.home);
        browser.view_preferences = super::view_preferences::Preferences::for_user(&browser.home);
        browser.containers.configure(
            config.file_manager.inline_container_previews,
            usize::from(config.file_manager.small_container_items),
        );
        browser
            .music_previews
            .set_audio_spectrum(config.file_manager.audio_spectrum);
        browser
            .music_previews
            .set_audio_dadaspec(config.file_manager.audio_dadaspec);
        browser
            .previews
            .geography
            .configure(config.geo_assets_dir());
        browser.video_previews.subtitles_enabled = config.file_manager.video_subtitles_enabled;
        browser.video_timeline_decimation = match config.file_manager.video_timeline_decimation {
            value @ (1 | 2 | 4 | 8 | 16) => value,
            _ => 1,
        };
        browser.photo_globe.configure(&config);
        browser.photo_mode = super::gallery::PhotoMode::from_str(&config.file_manager.photo_mode);
        browser.photo_recurse = config.file_manager.photo_recurse;
        browser.set_inline_image_masonry(config.file_manager.inline_image_masonry);
        browser.photo_recursive_limit = config.file_manager.photo_recursive_limit;
        browser.photo_recursive_depth = config.file_manager.photo_recursive_depth;
        browser.photo_recursive_timeout_seconds =
            config.file_manager.photo_recursive_timeout_seconds;
        let mut viewers = super::viewers::Viewers::new(config);
        match initial {
            Startup::Browse(Some(path)) => browser.navigate(path, Navigation::New),
            Startup::Browse(None) => {}
            Startup::File(path, pinned) => {
                if let Some(parent) = path.parent() {
                    browser.navigate(parent.to_owned(), Navigation::New);
                }
                if let Some(file) = pinned {
                    viewers.open_pinned_map(path, file);
                } else {
                    viewers.open(path);
                }
            }
            Startup::Location(location) => viewers.open_location(&location),
        }
        Self {
            webviews: egui_webview::WebViews::new(ctx, cc.embedded_views()),
            vector_runtime,
            model_runtime,
            map_runtime,
            embroidery_runtime,
            browser,
            viewers,
            pad_studio: None,
            closing: None,
            external: Default::default(),
            palette,
            native: super::native_drag::NativeDrag::new(cc),
            drop_destinations: Default::default(),
        }
    }
}

impl FileManagerApp {
    fn edit_menu(&mut self, ui: &mut egui::Ui) {
        if ui
            .add_enabled(!self.viewers.active(), egui::Button::new("Find [Ctrl+F]"))
            .clicked()
        {
            self.browser.search.open(self.browser.search.draft.clone());
            ui.close();
        }
        ui.separator();
        let folders = self
            .browser
            .selected_bookmark_folders()
            .filter(|_| !self.viewers.active());
        let Some(paths) = folders else {
            ui.add_enabled(false, egui::Label::new("No actions available"));
            return;
        };
        if ui
            .button(if paths.len() == 1 {
                "Add bookmark"
            } else {
                "Add bookmarks"
            })
            .clicked()
        {
            self.browser.bookmarks.add(paths, None);
            ui.close();
        }
    }
    fn native_tick(&mut self, ctx: &egui::Context) {
        let Some(native) = &mut self.native else {
            return;
        };
        let pads_visible =
            !self.viewers.active() && self.browser.view == super::BrowserView::Constellation;
        let pad_targets = if pads_visible {
            self.browser.constellation.pad_drop_targets.clone()
        } else {
            Vec::new()
        };
        let references = self
            .browser
            .bookmark_drop_rect
            .into_iter()
            .chain(self.browser.shelf_collected_drop_rect)
            .chain(
                self.browser
                    .shelf_hand_drop_rects
                    .iter()
                    .map(|(rect, _)| *rect),
            )
            .chain(pad_targets.iter().map(|(rect, _)| *rect))
            .map(|rect| {
                egui::Rect::from_min_max(rect.min * ctx.zoom_factor(), rect.max * ctx.zoom_factor())
            })
            .collect();
        native.set_reference_targets(references);
        for event in native.tick() {
            use super::native_drag::Event;
            match event {
                Event::Drop(token, point) => {
                    let point = point / ctx.zoom_factor();
                    if let Some(destination) = DropDestination::at(
                        &self.browser,
                        &pad_targets,
                        point,
                        ctx.input(|input| input.modifiers.shift),
                    ) {
                        self.drop_destinations.insert(token, destination);
                    }
                }
                Event::Files(token, paths, moving, guards) => {
                    let accepted = match self.drop_destinations.remove(&token) {
                        Some(DropDestination::Pad(index, append)) if !moving && pads_visible => {
                            self.browser.constellation.drop_on_pad(
                                index,
                                paths,
                                append,
                                Some(token),
                            )
                        }
                        Some(DropDestination::Bookmark) if !moving => {
                            self.browser.bookmarks.add(paths, Some(token))
                        }
                        Some(DropDestination::ShelfCollected) if !moving => {
                            self.browser.shelf.add_native_files(paths, token)
                        }
                        Some(DropDestination::ShelfHand(hand)) if !moving => {
                            self.browser.shelf.send_native_files(paths, hand, token)
                        }
                        Some(DropDestination::Directory(destination)) => self
                            .browser
                            .queue_native_drop(token, paths, destination, moving, guards),
                        _ => false,
                    };
                    if !accepted {
                        native.finish(token, false);
                    }
                }
                Event::Remove(expected, snapshot, guards) => {
                    self.browser.native_move_cleanup(expected, snapshot, guards)
                }
                Event::Failed(token, text) => {
                    self.drop_destinations.remove(&token);
                    self.browser.edits.report =
                        Some(super::edits::EditReport { text, failed: true });
                }
                Event::Refresh => self.browser.refresh_after_transfer = true,
                Event::Notice(text) => {
                    self.browser.edits.report =
                        Some(super::edits::EditReport { text, failed: true })
                }
            }
        }
        self.browser.native_drag_point = native
            .drag_position()
            .map(|point| point / ctx.zoom_factor());
        self.browser.constellation.pad_drop_hover = if pads_visible {
            self.browser.native_drag_point
        } else {
            None
        };
        for (token, success) in self.browser.constellation.native_drop_results.drain(..) {
            native.finish(token, success);
        }
        for (token, success) in self.browser.bookmarks.native_results.drain(..) {
            native.finish(token, success);
        }
        for (token, success) in self.browser.shelf.native_results.drain(..) {
            native.finish(token, success);
        }
        for (token, success) in self.browser.transfers.native_results.drain(..) {
            native.finish(token, success);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(if native.busy() {
            50
        } else {
            100
        }));
    }
    fn native_start(&mut self, ctx: &egui::Context) {
        let Some(native) = &mut self.native else {
            return;
        };
        let Some(payload) = egui::DragAndDrop::payload::<super::transfers::FileDrag>(ctx) else {
            return;
        };
        let guards = match payload.context.guards_for(&payload.paths) {
            Ok(guards) => guards,
            Err(error) => {
                self.browser.error = Some(error);
                egui::DragAndDrop::clear_payload(ctx);
                return;
            }
        };
        let identities = payload
            .paths
            .iter()
            .map(|path| {
                let identity = guards
                    .get(path)
                    .map(super::search::SourceGuard::expected_identity)
                    .unwrap_or_else(|| {
                        self.browser
                            .directory
                            .as_ref()
                            .and_then(|dir| dir.entries.iter().find(|e| &e.path == path))
                            .and_then(|e| e.identity)
                    });
                (path.clone(), identity)
            })
            .collect();
        match native.start(
            identities,
            payload.copy_only || ctx.input(|i| i.modifiers.ctrl),
            guards,
        ) {
            Ok(true) => {
                egui::DragAndDrop::clear_payload(ctx);
            }
            Ok(false) => {}
            Err(text) => {
                self.browser.edits.report = Some(super::edits::EditReport { text, failed: true })
            }
        }
    }
}

impl FileManagerApp {
    fn follow_file_renames(&mut self) {
        for (source, destination) in self.viewers.take_file_renames() {
            self.browser.follow_rename(&source, &destination);
        }
    }
    fn tick_external(&mut self, ctx: &egui::Context) {
        let request = self.viewers.external_request.take().or_else(|| {
            self.browser
                .external_file
                .take()
                .map(|path| super::external::Request {
                    search: self.browser.search_source_guard(&path),
                    path,
                    saved: None,
                })
        });
        let failure = request
            .and_then(|request| self.external.start(request).err())
            .or_else(|| self.external.poll(ctx));
        if let Some(error) = failure {
            if self.viewers.active() {
                self.viewers.external_error(error);
            } else {
                self.browser.error = Some(error);
            }
        }
    }
    fn audio_menu(&mut self, ui: &mut egui::Ui) {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        let spectrum = self.browser.music_previews.audio_spectrum();
        let dadaspec = self.browser.music_previews.audio_dadaspec();
        for (label, next_spectrum, next_dadaspec) in [
            ("Waveform", false, false),
            ("Spectrum", true, false),
            ("Dadaspec", false, true),
        ] {
            let selected = if next_dadaspec {
                dadaspec
            } else {
                !dadaspec && spectrum == next_spectrum
            };
            if ui.selectable_label(selected, label).clicked() && !selected {
                match AppConfig::save_file_manager_audio_view_to_file(next_spectrum, next_dadaspec)
                {
                    Ok(()) => {
                        self.browser
                            .music_previews
                            .set_audio_spectrum(next_spectrum);
                        self.browser
                            .music_previews
                            .set_audio_dadaspec(next_dadaspec);
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(egui::Id::unique("audio_dadaspec"), next_dadaspec)
                        });
                        ui.close();
                    }
                    Err(error) => {
                        self.browser.edits.report = Some(super::edits::EditReport {
                            text: format!("Cannot save audio view preference: {error}"),
                            failed: true,
                        });
                    }
                }
            }
        }
    }

    fn menu_bar(&mut self, root: &mut egui::Ui) {
        if !self.viewers.video_fullscreen() {
            egui::Panel::top("file_manager_title").show(root, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    for title in ["File", "Edit", "View"] {
                        ui.menu_button(title, |ui| {
                            if title == "View" {
                                if !self.viewers.active() {
                                    self.browser.folder_view_settings(ui, &self.palette);
                                }
                                ui.menu_button("Photos", |ui| {
                                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                                    self.browser.photo_mode_choices(ui);
                                    ui.separator();
                                    let mut recurse = self.browser.photo_recurse;
                                    if ui
                                        .checkbox(&mut recurse, "Recurse in Similarity Canvas")
                                        .clicked()
                                    {
                                        self.browser.photo_recurse = recurse;
                                        let _ = AppConfig::save_file_manager_photo_recurse_to_file(
                                            recurse,
                                        );
                                        self.browser.similarity_canvas.reset_view();
                                        self.browser.refresh();
                                    }
                                    let mut inline_masonry = self.browser.inline_image_masonry();
                                    if ui
                                        .add_enabled(
                                            !self.browser.view_preferences.saving_masonry(),
                                            egui::Checkbox::new(
                                                &mut inline_masonry,
                                                "Use masonry in type-sorted list view",
                                            ),
                                        )
                                        .changed()
                                    {
                                        self.browser.set_inline_image_masonry(inline_masonry);
                                        self.browser.view_preferences.save_masonry(inline_masonry);
                                    }
                                });
                                ui.menu_button("Audio", |ui| self.audio_menu(ui));
                            } else if title == "Edit" {
                                self.edit_menu(ui);
                                if !self.viewers.active() && ui.button("Search settings…").clicked()
                                {
                                    self.browser.open_search_settings();
                                    ui.close();
                                }
                            } else if title == "File" {
                                self.poi_folder_menu(ui);
                                self.comparison_menu(ui);
                                self.constellation_index_menu(ui);
                            } else {
                                ui.add_enabled(false, egui::Label::new("No actions yet"));
                            }
                        });
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.viewers.active() {
                            self.viewers.menu_controls(ui, &self.palette);
                        } else {
                            ui.add(
                                egui::Label::new("Ctrl+L: address  ·  Ctrl+Q: close").truncate(),
                            );
                        }
                    });
                });
            });
        }
    }
    fn comparison_menu(&mut self, ui: &mut egui::Ui) {
        if self.viewers.active() {
            return;
        }
        let pair = self.browser.comparable_selection();
        if (pair.is_some() || self.browser.can_compare_selection())
            && ui.button("Compare selected files").clicked()
        {
            if let Some(paths) = pair {
                self.browser.compare_files = Some(paths);
            } else {
                self.browser.engineering_selection = Some(super::EngineeringAction::Compare);
            }
            ui.close();
        }
    }

    fn try_open_selection(&mut self, ctx: &egui::Context) -> bool {
        let Some(action) = self.browser.engineering_selection.take() else {
            return self.open_requested_comparison();
        };
        match self.browser.comparison_paths() {
            Ok(paths) => {
                self.browser.stop_previews();
                self.viewers.open_engineering(paths, action);
                ctx.request_repaint();
                true
            }
            Err(error) => {
                self.browser.error = Some(error);
                self.open_requested_comparison()
            }
        }
    }

    fn main_content(&mut self, root: &mut egui::Ui) {
        let colors = ui_appearance::WorkbenchColors::from_palette(&self.palette);
        central_panel_mode(
            root,
            self.viewers.video_fullscreen(),
            !self.viewers.active(),
            colors,
            |ui| {
                let ctx = &ui.ctx().clone();
                self.viewers
                    .set_markdown_asset_context(self.browser.search_preview_context());
                if self.viewers.active() {
                    self.viewers
                        .sync_video_timeline(&mut self.browser.video_previews, ctx);
                    self.browser.previews.retire();
                    self.browser.music_previews.retire();
                    let closed =
                        self.viewers
                            .ui(ui, &self.palette, &mut self.browser.preview_copies);
                    if closed {
                        self.restore_browser_after_viewer(ctx);
                    }
                } else {
                    self.browser.ui(ui, &self.palette);
                    if self.try_open_selection(ctx) {
                        return;
                    }
                    if let Some(request) = self.browser.constellation.studio_request.take() {
                        self.browser.stop_previews();
                        self.viewers
                            .open_pad_audio(request.path.clone(), request.trim);
                        self.pad_studio = Some(request);
                    }
                    if let Some(path) = self.browser.take_available_open_file() {
                        self.browser.containers.retire();
                        self.viewers.source_guard = self.browser.search_source_guard(&path);
                        self.viewers.archive_location =
                            self.browser.archives.context(&path).map(|snapshot| {
                                (
                                    snapshot.root.clone(),
                                    self.browser
                                        .archives
                                        .label(&snapshot.root)
                                        .unwrap_or_else(|| snapshot.source.path().to_path_buf()),
                                )
                            });
                        self.viewers.archive_export_directory =
                            self.browser.archives.export_directory(&path);
                        let document_start = self
                            .browser
                            .document_start
                            .take()
                            .filter(|(source, _)| source == &path);
                        if little_clip_core::audio::is_audio_path(&path)
                            || little_clip_core::audio::is_ambiguous_audio_path(&path)
                            || little_clip_core::animation::is_video_path(&path)
                            || path.extension().is_some_and(|e| {
                                e.eq_ignore_ascii_case("mid") || e.eq_ignore_ascii_case("midi")
                            })
                        {
                            self.browser.stop_previews();
                        }
                        let start = self
                            .browser
                            .video_start
                            .take()
                            .filter(|(source, _)| source == &path);
                        let explicit_inspection =
                            self.browser.inspect_file.take().as_ref() == Some(&path);
                        let system = explicit_inspection
                            || self.browser.directory.as_ref().is_some_and(|directory| {
                                directory
                                    .entries
                                    .iter()
                                    .any(|entry| entry.path == path && entry.system.is_some())
                            });
                        if system {
                            self.viewers.open_system(path);
                        } else if let Some((_, position)) = document_start {
                            self.viewers.open_document_at(path, position);
                        } else if let Some((_, seconds)) = start {
                            self.viewers.open_video_at(path, seconds);
                        } else {
                            let collection = self.browser.photo_collection(&path);
                            let guards = self.browser.search_source_guards(&collection);
                            self.viewers.open_collection(path, collection, guards);
                        }
                    }
                }
            },
        );
    }
    fn open_requested_comparison(&mut self) -> bool {
        let Some(paths) = self.browser.compare_files.take() else {
            return false;
        };
        let guards = self.browser.search_source_guards(&paths);
        if self.browser.search.has_result_sources() && guards.len() != paths.len() {
            self.browser.error = Some("Refresh the search before comparing these files.".into());
            return false;
        }
        self.browser.containers.retire();
        self.browser.stop_previews();
        self.viewers.open_comparison(paths, guards);
        true
    }

    fn preview_keys(&mut self, ctx: &egui::Context) {
        // Handle preview keys before focused controls consume them.
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.browser.stop_previews();
        } else if ctx.input(|input| input.key_pressed(Key::Space)) {
            let focused_text = ctx
                .memory(|memory| memory.focused())
                .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some());
            if !self.viewers.active() && !focused_text && self.play_space_selection(ctx) {
                ctx.input_mut(|input| {
                    let modifiers = input.modifiers;
                    input.consume_key(modifiers, Key::Space);
                });
            } else {
                self.browser.stop_previews();
            }
        }
        if self.viewers.uses_audio() {
            self.browser.stop_previews();
        }
    }
    fn play_space_selection(&mut self, ctx: &egui::Context) -> bool {
        if self.browser.view == super::BrowserView::Constellation {
            let modifiers = ctx.input(|input| input.modifiers);
            if modifiers.ctrl
                || modifiers.alt
                || modifiers.command
                || self.browser.constellation.browser_open
            {
                return false;
            }
            if let Some(path) = self.browser.constellation.space_audition(modifiers.shift) {
                let guard = self.browser.search_source_guard(&path);
                self.browser.music.play(&path, guard);
            }
            return true;
        }

        if ctx.memory(|memory| memory.has_focus(super::midi_strip::focus_id())) {
            self.browser.music.stop();
            return self.browser.midi.play_selection();
        }
        if matches!(
            self.browser.view,
            super::BrowserView::List | super::BrowserView::Columns
        ) && ctx.memory(|memory| memory.has_focus(super::ui::music::waveform_id()))
            && let Some(range) = self.browser.music_selection.clone()
        {
            self.browser.midi.stop();
            let guard = self.browser.search_source_guard(&range.path);
            self.browser.music.play_range(range, guard);
            return true;
        }
        false
    }
    fn poi_folder_menu(&mut self, ui: &mut egui::Ui) {
        let Some(directory) = &self.browser.directory else {
            return;
        };
        if self.viewers.active()
            || self.browser.pending.is_some()
            || directory.system
            || self.browser.search.has_result_sources()
            || !directory.entries.iter().any(|entry| {
                entry.regular_file
                    && entry
                        .path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("poi"))
            })
        {
            return;
        }
        if ui.button("Map this folder’s POIs").clicked() {
            let folder = directory.path.clone();
            self.browser.retire_media_previews();
            self.browser.stop_previews();
            self.viewers.open_poi_folder(folder);
            ui.close();
        }
    }

    fn constellation_index_menu(&mut self, ui: &mut egui::Ui) {
        let folder = self.browser.path().to_path_buf();
        let state = &self.browser.constellation;
        let busy = state.active_job.is_some();
        let label = if state.is_indexing_folder(&folder) {
            "Indexing this folder in background…"
        } else if busy {
            "Indexing another folder in background…"
        } else if state.is_folder_already_indexed(&folder) {
            "Re-index folder into sample constellation (recursive)"
        } else {
            "Index folder into sample constellation (recursive)"
        };
        if ui.add_enabled(!busy, egui::Button::new(label)).clicked() {
            self.browser.constellation.start_indexing(&folder);
            self.browser.set_view(super::BrowserView::Constellation);
            ui.close();
        }
    }

    fn restore_browser_after_viewer(&mut self, ctx: &egui::Context) {
        self.browser.focus_list = matches!(
            self.browser.view,
            super::BrowserView::List | super::BrowserView::Columns
        );
        ctx.request_repaint();
        if let Some(request) = self.pad_studio.take()
            && let Some(path) = self.viewers.take_audio_result()
        {
            self.browser.constellation.accept_studio_edit(request, path);
        }
        if let Some(target) = self.viewers.take_system_navigation() {
            self.browser.browse_system_target(target);
        } else {
            self.browser.refresh_after_transfer = true;
            self.browser.restore_scroll = true;
        }
    }

    // Preview textures may retire during shutdown. Keep only untextured shapes and text.
    fn closing_snapshot(ctx: &egui::Context) -> Vec<egui::epaint::ClippedShape> {
        ctx.graphics(|layers| {
            layers
                .get(egui::LayerId::background())
                .into_iter()
                .flat_map(|list| list.all_entries())
                .filter(|entry| {
                    entry.shape.texture_id() == egui::TextureId::default()
                        && !matches!(entry.shape, egui::Shape::Callback(_) | egui::Shape::Vec(_))
                })
                .cloned()
                .collect()
        })
    }

    fn file_operations_pending(&self) -> bool {
        self.browser.edit_busy()
            || self.browser.drives.submitting()
            || self.browser.transfers.busy()
            || self.browser.constellation.writing_pack()
            || self.browser.bookmarks.busy()
            || self.browser.view_preferences.writing()
            || self.browser.music.copying()
            || self.browser.midi.copying()
            || self.browser.preview_copies.busy()
            || self.browser.photo_globe.writes_pending()
            || self.browser.shelf.sending()
            || self.native.as_ref().is_some_and(|native| native.busy())
    }

    fn request_app_close(&mut self, ctx: &egui::Context) {
        if self.viewers.active() && !self.viewers.request_close() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            return;
        }
        // Search maintenance defers through Service::allow_close below so an
        // accepted close completes after its write, rather than being discarded.
        if self.file_operations_pending() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.browser.edits.report = Some(super::edits::EditReport {
                text: "Wait for the file operation to finish before closing.".into(),
                failed: false,
            });
        } else {
            if !self.browser.constellation.allow_close() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.request_repaint();
                return;
            }
            self.browser.stop_previews();
            self.closing = Some(Self::closing_snapshot(ctx));
            self.finish_app_close(ctx);
        }
    }
    fn finish_app_close(&mut self, ctx: &egui::Context) {
        let ready = self
            .browser
            .search
            .service
            .as_mut()
            .is_none_or(|service| service.allow_close());
        if ready {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint_after(std::time::Duration::from_millis(10));
        }
    }
    fn selection_summary(&mut self, root: &mut egui::Ui) {
        let colors = ui_appearance::WorkbenchColors::from_palette(&self.palette);
        egui::Panel::bottom("file_manager_summary")
            .frame(
                egui::Frame::NONE
                    .fill(colors.panel)
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(root, |ui| {
                let height = ui
                    .text_style_height(&egui::TextStyle::Body)
                    .max(clip_ui::ui_ext::COMPACT_CONTROL_HEIGHT);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.add(egui::Label::new(self.browser.selection_summary()).truncate());
                        if matches!(
                            self.browser.analysis_selection_action(),
                            Some(super::EngineeringAction::CompareRf)
                        ) {
                            let button = clip_ui::buttons::ButtonRole::Primary
                                .button("Compare RF sweeps", &self.palette)
                                .compact();
                            if ui
                                .add_enabled(!self.browser.browser_modal(), button)
                                .on_hover_text(
                                    "Compare selected sweeps on one frequency axis [Enter]",
                                )
                                .clicked()
                            {
                                self.browser.open_selected();
                            }
                        }
                        if let Some((text, color, tooltip)) =
                            self.browser.summary_status_text(colors)
                        {
                            ui.separator();
                            let resp = ui.add(
                                egui::Label::new(egui::RichText::new(&text).color(color))
                                    .truncate(),
                            );
                            if let Some(tip) = tooltip {
                                resp.on_hover_text(tip);
                            }
                        }
                        let now = ui.input(|input| input.time);
                        let busy_tooltip = self.browser.summary_busy_tooltip();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            clip_ui::ui_ext::loading_icon_slot(
                                ui,
                                egui::Id::unique("fm_summary_busy"),
                                busy_tooltip.is_some(),
                                busy_tooltip.unwrap_or_default(),
                            );
                            if let Some(hint) = self.browser.type_navigation.hint(now) {
                                ui.add(egui::Label::new(hint).truncate());
                            }
                        });
                    },
                );
            });
    }
}

impl eframe::App for FileManagerApp {
    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        self.webviews.update(ctx, output);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        // Retire outstanding reads and release the shared text encoder even
        // when Files exits directly from the similarity view.
        self.browser.retire_media_previews();
        if let (Some(runtime), Some(gl)) = (self.model_runtime.take(), gl) {
            // SAFETY: eframe holds the Files context current through on_exit.
            unsafe { runtime.destroy(gl) };
        }
        if let (Some(runtime), Some(gl)) = (&mut self.embroidery_runtime, gl) {
            // SAFETY: eframe retains this host's owning current context through on_exit.
            unsafe { runtime.destroy(gl) };
        }
        if let (Some(runtime), Some(gl)) = (&mut self.map_runtime, gl) {
            // SAFETY: eframe retains this host's owning current context through on_exit.
            unsafe {
                runtime.destroy(gl);
            }
        }
        if let (Some(runtime), Some(gl)) = (&mut self.vector_runtime, gl) {
            // SAFETY: eframe retains this application's current context through
            // on_exit. Runtime checks the identity before releasing GPU objects.
            if let Err(error) = unsafe { runtime.destroy(gl) } {
                tracing::error!(%error, "Native vector cleanup failed");
            }
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        if let Some(native) = &mut self.native {
            native.raw_input(ctx, input, !self.viewers.active());
        }
    }
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.closing.is_some() {
            self.finish_app_close(ctx);
            return;
        }
        self.tick_external(ctx);
        let was_active = self.viewers.active();
        self.viewers.tick(ctx);
        let viewer_active = self.viewers.active();
        self.follow_file_renames();
        for path in self.viewers.saved_rating_paths.drain(..) {
            self.browser
                .gallery_previews
                .invalidate_gallery_rating(&path);
        }
        if was_active && !viewer_active {
            self.restore_browser_after_viewer(ctx);
        }
        self.browser.search.images.set_suspended(viewer_active);
        self.browser.search.answers.set_suspended(viewer_active);
        self.browser
            .tick(little_clip_core::BackgroundJobs::global());
        let photo_globe_visible = !viewer_active && self.browser.is_photo_globe();
        self.browser
            .photo_globe
            .poll_background(ctx, photo_globe_visible);
        self.browser.retire_constellation_audition();
        if self.browser.view == super::BrowserView::Constellation {
            let constellation = &mut self.browser.constellation;
            self.browser
                .music
                .tick_with_output(ctx, &mut self.browser.music_selection, |source| {
                    constellation.play_map_source(source)
                });
            self.browser
                .constellation
                .set_map_playing(self.browser.music.playing());
        } else {
            self.browser
                .music
                .tick(ctx, &mut self.browser.music_selection);
        }
        self.browser.midi.tick(ctx);
        if let Some(result) = self.browser.preview_copies.poll(ctx) {
            self.viewers
                .notify_video_copy(ctx, result.as_ref().unwrap_or_else(|error| error));
            match result {
                Ok(text) => self
                    .browser
                    .set_status(crate::icons::Icon::Copy, text, false),
                Err(error) => self.browser.set_error(error),
            }
        }
        self.browser.schedule_repaints(ctx);
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        if let Some(backdrop) = &self.closing {
            // Keep the last browser chrome visible without running widgets, starting
            // new previews, or replaying callbacks after shutdown has begun.
            for shape in backdrop {
                root.painter()
                    .with_clip_rect(shape.clip_rect)
                    .add(shape.shape.clone());
            }
            if clip_ui::ui_ext::debounced_busy(
                ctx,
                root.scope_id().with("closing"),
                true,
                clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
            ) {
                egui::Area::new(egui::Id::unique("closing_overlay"))
                    .order(egui::Order::Foreground)
                    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                    .movable(false)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label("Closing…");
                            });
                        });
                    });
            }
            return;
        }
        self.preview_keys(ctx);
        if self.viewers.active() {
            // Browser file-reference shortcuts must not suppress studio text clipboard events.
            ctx.data_mut(|data| {
                data.insert_temp(
                    egui::Id::unique(egui_winit::CLIPBOARD_SHORTCUTS_AS_KEYS),
                    false,
                );
                data.remove_temp::<Vec<egui::KeyboardShortcut>>(egui::Id::unique(
                    egui_winit::CLIPBOARD_TEXT_FOCUS_SHORTCUTS,
                ));
            });
            self.browser.drop_targets.clear();
            self.browser.bookmark_drop_rect = None;
            self.browser.shelf_collected_drop_rect = None;
            self.browser.shelf_hand_drop_rects.clear();
        }
        self.native_tick(ctx);
        self.browser.handle_address_escape(ctx);
        self.menu_bar(root);
        if !self.viewers.active() {
            self.selection_summary(root);
        }
        let folder = self.browser.path().to_path_buf();
        self.browser
            .constellation
            .render_bank_guard(root, &folder, &self.palette);
        self.browser
            .constellation
            .render_duplicate_warning(ctx, &self.palette);
        self.main_content(root);
        if self.browser.view_preferences.active() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        self.browser.previews.multisample.finish_frame(ctx);
        self.native_start(ctx);
        let close = ctx.input_mut(|input| input.consume_key(Modifiers::CTRL, Key::Q));
        if close
            || self.browser.constellation.close_approved
            || ctx.input(|i| i.viewport().close_requested())
        {
            self.request_app_close(ctx);
        }
    }
}

enum Startup {
    Browse(Option<PathBuf>),
    File(PathBuf, Option<std::fs::File>),
    Location(little_clip_core::geography::places::Location),
}

pub fn run(initial: Option<PathBuf>) -> Result<(), eframe::Error> {
    let initial = match initial {
        Some(path) if path.is_file() => return run_file(path),
        path => Startup::Browse(path),
    };
    run_with(initial)
}

pub fn run_file(path: PathBuf) -> Result<(), eframe::Error> {
    run_with(Startup::File(
        std::path::absolute(&path).unwrap_or(path),
        None,
    ))
}

pub fn run_pinned_map(path: PathBuf, file: std::fs::File) -> Result<(), eframe::Error> {
    run_with(Startup::File(path, Some(file)))
}

pub fn run_location(
    location: little_clip_core::geography::places::Location,
) -> Result<(), eframe::Error> {
    run_with(Startup::Location(location))
}

fn run_with(initial: Startup) -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_app_id("little-clip-file-manager")
            .with_title("Little Screen Clip — Files")
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([640.0, 400.0])
            .with_resizable(true),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "clip-file-manager",
        options,
        Box::new(move |cc| Ok(Box::new(FileManagerApp::new(cc, initial)))),
    )
}

impl Drop for FileManagerApp {
    fn drop(&mut self) {
        super::system::shutdown();
    }
}

#[cfg(test)]
mod media_view_removal_tests {
    use super::*;
    #[test]
    fn list_and_columns_play_ranges_only_with_waveform_focus() {
        // Dropping a real host shuts down the process-wide system collector.
        // Keep that lifecycle inside a disposable test process.
        const CHILD: &str = "LITTLE_CLIP_MEDIA_VIEW_REMOVAL_TEST";
        if std::env::var_os(CHILD).is_none() {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "file_manager::app::media_view_removal_tests::list_and_columns_play_ranges_only_with_waveform_focus", "--test-threads=1"])
                .env(CHILD, "1").output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            return;
        }
        let (_root, path) =
            crate::audio_preview::test_support::generate_fixture_wav("list-range", 0.1);
        let source = crate::file_source::FileSource::capture(&path).unwrap();
        let cc = eframe::CreationContext::_new_kittest(Default::default());
        let mut app = FileManagerApp {
            webviews: egui_webview::WebViews::new(&cc.egui_ctx, cc.embedded_views()),
            vector_runtime: None,
            model_runtime: None,
            map_runtime: None,
            embroidery_runtime: None,
            browser: FileManager::default(),
            viewers: super::super::viewers::Viewers::default(),
            external: Default::default(),
            palette: Default::default(),
            native: None,
            drop_destinations: Default::default(),
            pad_studio: None,
            closing: None,
        };
        app.browser.pending = None;
        app.browser.music_selection = Some(super::super::ui::music::MusicRange {
            path: path.clone(),
            start: 0.01,
            end: 0.08,
            revision: 0,
            source,
            snapped: true,
        });
        let ctx = egui::Context::default();
        for view in [
            super::super::BrowserView::List,
            super::super::BrowserView::Columns,
        ] {
            app.browser.view = view;
            ctx.memory_mut(|memory| memory.surrender_focus(super::super::ui::music::waveform_id()));
            assert!(!app.play_space_selection(&ctx));
            ctx.memory_mut(|memory| memory.request_focus(super::super::ui::music::waveform_id()));
            assert!(app.play_space_selection(&ctx));
            assert_eq!(app.browser.music.current(), Some(&path));
            app.browser.music.stop();
        }

        // Exercise shutdown in the same isolated host. No navigation event
        // precedes a window close, so it must retire retained previews itself.
        let directory = super::super::filesystem::read_directory(
            path.parent().unwrap(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        app.browser.similarity_canvas.entries = directory.entries.into();
        assert!(!app.browser.similarity_canvas.entries.is_empty());
        eframe::App::on_exit(&mut app, None);
        assert!(app.browser.similarity_canvas.entries.is_empty());
    }

    #[test]
    fn drop_destination_resolves_shelf_collected_and_hands_for_copy_targets() {
        let mut browser = FileManager::default();
        let collected_rect =
            egui::Rect::from_min_size(egui::pos2(10.0, 500.0), egui::vec2(500.0, 80.0));
        let left_hand_rect =
            egui::Rect::from_min_size(egui::pos2(100.0, 410.0), egui::vec2(196.0, 70.0));
        let right_hand_rect =
            egui::Rect::from_min_size(egui::pos2(304.0, 410.0), egui::vec2(196.0, 70.0));
        browser.shelf_collected_drop_rect = Some(collected_rect);
        browser.shelf_hand_drop_rects = vec![
            (left_hand_rect, little_clip_core::HandSide::Left),
            (right_hand_rect, little_clip_core::HandSide::Right),
        ];

        assert_eq!(
            DropDestination::at(&browser, &[], collected_rect.center(), false),
            Some(DropDestination::ShelfCollected)
        );
        assert_eq!(
            DropDestination::at(&browser, &[], left_hand_rect.center(), false),
            Some(DropDestination::ShelfHand(little_clip_core::HandSide::Left))
        );
        assert_eq!(
            DropDestination::at(&browser, &[], right_hand_rect.center(), false),
            Some(DropDestination::ShelfHand(
                little_clip_core::HandSide::Right
            ))
        );
        assert!(
            browser
                .shelf
                .add_native_files(vec![PathBuf::from("/tmp/native_drop.txt")], 77),
            "Native non-moving drop onto Collected should add file references and queue ack"
        );
        assert_eq!(browser.shelf.native_results, vec![(77, true)]);
        assert_eq!(browser.shelf.len(), 1);
    }
}
