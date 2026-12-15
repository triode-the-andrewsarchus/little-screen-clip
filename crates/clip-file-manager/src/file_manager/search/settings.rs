//! Search preferences are edited locally and persisted by the index coordinator.
use super::{service::Command, store::RootState};
use crate::file_manager::{FileManager, filesystem};
use clip_ui::buttons::ButtonRole;
use little_clip_core::config::FileSearchConfig;
use little_clip_core::palette::AppPalette;

#[derive(Default)]
pub(in crate::file_manager) struct Settings {
    pub open: bool,
    draft: FileSearchConfig,
    locations: String,
    exclusions: String,
    error: Option<String>,
    backup_address: String,
    restore_address: String,
    restore_confirm: bool,
    maintenance_pending: bool,
    clear_confirm: bool,
    recover_confirm: bool,
}

#[derive(Default)]
struct ViewState {
    roots: Vec<RootState>,
    message: String,
    error: Option<String>,
    busy: bool,
    paused: bool,
    has_index: bool,
    outcome: Option<Result<String, String>>,
}

use clip_search::policy::validate_preferences as validate;

impl Settings {
    fn restore_ui(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        palette: &AppPalette,
    ) -> Option<Command> {
        let mut command = None;
        ui.label("Restore source");
        ui.add(egui::TextEdit::singleline(&mut self.restore_address).desired_width(f32::INFINITY));
        if self.restore_confirm {
            ui.small("Replace generated index with this backup and pause indexing? Folders are kept; restored files require verification.");
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            ButtonRole::Destructive.button("Restore index and pause", palette),
                        )
                        .clicked()
                    {
                        match filesystem::decode_path(&self.restore_address) {
                            Ok(path) if path.is_absolute() && path.file_name().is_some() => {
                                self.restore_confirm = false;
                                command = Some(Command::Restore(path));
                            }
                            _ => self.error = Some("Enter an absolute backup filename".into()),
                        }
                    }
                    if ui
                        .add(ButtonRole::Secondary.button("Cancel restore", palette))
                        .clicked()
                    {
                        self.restore_confirm = false;
                    }
                });
            });
        } else if ui
            .add_enabled(
                !busy,
                ButtonRole::Secondary.button("Restore index…", palette),
            )
            .clicked()
        {
            self.restore_confirm = true;
            self.clear_confirm = false;
            self.recover_confirm = false;
        }
        command
    }

    fn recovery_ui(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        has_index: bool,
        palette: &AppPalette,
    ) -> Option<Command> {
        if self.recover_confirm {
            let mut recover_confirmed = false;
            ui.small("Pause indexing and reset into an empty cache? The old database is kept in a recovery folder.");
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            ButtonRole::Secondary.button("Preserve old cache and reset", palette),
                        )
                        .clicked()
                    {
                        self.recover_confirm = false;
                        recover_confirmed = true;
                    }
                    if ui
                        .add(ButtonRole::Secondary.button("Cancel recovery", palette))
                        .clicked()
                    {
                        self.recover_confirm = false;
                    }
                });
            });
            if recover_confirmed {
                return Some(Command::Recover);
            }
        } else if ui
            .add_enabled(
                !busy && has_index,
                ButtonRole::Secondary.button("Recover unreadable index…", palette),
            )
            .clicked()
        {
            self.recover_confirm = true;
            self.clear_confirm = false;
            self.restore_confirm = false;
        }
        None
    }

    fn maintenance_ui(
        &mut self,
        ui: &mut egui::Ui,
        busy: bool,
        has_index: bool,
        outcome: Option<&Result<String, String>>,
        palette: &AppPalette,
    ) -> Option<Command> {
        let mut command = None;
        ui.label("Backup destination");
        ui.add(egui::TextEdit::singleline(&mut self.backup_address).desired_width(f32::INFINITY));
        if ui
            .add_enabled(
                !busy && has_index,
                ButtonRole::Secondary.button("Back up index", palette),
            )
            .clicked()
        {
            match filesystem::decode_path(&self.backup_address) {
                Ok(path) if path.is_absolute() && path.file_name().is_some() => {
                    command = Some(Command::Backup(path))
                }
                _ => self.error = Some("Enter an absolute unused backup filename".into()),
            }
        }
        clip_ui::ui_ext::loading_slot(
            ui,
            egui::Id::unique("fm_search_maintenance_busy"),
            busy,
            Some("Index maintenance in progress…"),
            ui.available_width(),
            palette,
        );
        if busy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if self.clear_confirm {
            ui.small("Clear generated inventory and embeddings, then pause indexing? Folders, models, and source files are kept.");
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            !busy,
                            ButtonRole::Destructive.button("Clear index and pause", palette),
                        )
                        .clicked()
                    {
                        self.clear_confirm = false;
                        command = Some(Command::Clear);
                    }
                    if ui
                        .add(ButtonRole::Secondary.button("Cancel clear", palette))
                        .clicked()
                    {
                        self.clear_confirm = false;
                    }
                });
            });
        } else if ui
            .add_enabled(
                !busy && has_index,
                ButtonRole::Secondary.button("Clear generated index…", palette),
            )
            .clicked()
        {
            self.clear_confirm = true;
            self.restore_confirm = false;
            self.recover_confirm = false;
        }
        command = self.restore_ui(ui, busy, palette).or(command);
        command = self.recovery_ui(ui, busy, has_index, palette).or(command);
        if let Some(outcome) = outcome {
            match outcome {
                Ok(message) => {
                    ui.small(format!("Last maintenance: {message}"));
                }
                Err(error) => {
                    ui.colored_label(
                        ui.visuals().error_fg_color,
                        format!("Last maintenance failed: {error}"),
                    );
                }
            }
        }
        command
    }
    fn show(
        &mut self,
        ctx: &egui::Context,
        state: &ViewState,
        palette: &AppPalette,
    ) -> Option<Command> {
        if self.maintenance_pending && !state.busy {
            self.draft.paused = state.paused;
            self.maintenance_pending = false;
        }
        let roots = &state.roots;
        let status = &state.message;
        let error = state.error.as_deref();
        let busy = state.busy;
        let has_index = state.has_index;
        let outcome = state.outcome.as_ref();
        let mut open = self.open;
        let mut command = None;
        let mut header_closed = false;
        egui::Window::new("Search settings")
            .title_bar(false)
            .open(&mut open)
            .default_width(540.0)
            .default_height(600.0)
            .frame(clip_ui::ui_ext::modal_window_frame(ctx, palette))
            .show(ctx, |ui| {
                header_closed = clip_ui::ui_ext::modal_header(
                    ui,
                    Some(crate::icons::Icon::Settings),
                    "Search settings",
                    palette,
                );
                let scroll_max_h = (ctx.content_rect().height() - 180.0).clamp(200.0, 460.0);
                egui::ScrollArea::vertical().max_height(scroll_max_h).show(ui, |ui| {
                    ui.label("Nothing is indexed until you enroll a folder with its Index button.");
                    ui.checkbox(&mut self.draft.paused, "Pause background indexing");
                    ui.checkbox(&mut self.draft.include_hidden, "Include eligible hidden files when indexing");
                    ui.checkbox(&mut self.draft.keep_model_loaded, "Keep the last-used model loaded").on_hover_text("Otherwise release the model after five idle minutes. Only one model is resident at a time.");
                    ui.small("Protected folders and credential files remain excluded.");
                    clip_ui::ui_ext::section_header(ui, "Automatic filename-search locations", palette);
                    ui.small("One absolute folder address per line. These locations are searched after local matching fails; saving them does not index them.");
                    ui.add(egui::TextEdit::multiline(&mut self.locations).desired_rows(3).desired_width(f32::INFINITY));
                    ui.collapsing("Semantic relevance thresholds", |ui| {
                        ui.small("Higher values omit weaker meaning matches. Filename and keyword matches remain available. Changing thresholds does not rebuild vectors.");
                        for modality in ["text", "image", "audio"] {
                            let default = FileSearchConfig::default_semantic_floor(modality);
                            let value = self.draft.semantic_floors.entry(modality.into()).or_insert(default);
                            clip_ui::sliders::render_context_slider(ui, modality, value, -1.0..=1.0, default, "", ui.spacing().slider_width, palette);
                        }
                    });
                    ui.separator();
                    ui.collapsing("Excluded search paths", |ui| {
                        ui.small("One exact absolute file or folder address per line. A folder excludes its descendants. Use the resolved address from the browser; no glob syntax. Source files are unchanged.");
                        ui.add(egui::TextEdit::multiline(&mut self.exclusions).id_salt("search_excluded_paths").desired_rows(3).desired_width(f32::INFINITY));
                        ui.small("Protected exclusions cannot be removed.");
                    });
                    ui.separator();
                    ui.collapsing("Offline results", |ui| {
                        ui.checkbox(&mut self.draft.show_offline_results, "Show offline results");
                        ui.small("Embedding queries can include last-known matches from unavailable indexed folders. Results use a metadata list; reconnect and refresh before opening, copying or collecting them. Save preferences to apply.");
                    });
                    clip_ui::ui_ext::section_header(ui, "Indexed folders", palette);
                    if roots.is_empty() { ui.small("No enrolled folders"); }
                    for root in roots {
                        ui.push_id(root.id, |ui| {
                            ui.label(filesystem::display_path(&root.path));
                            ui.small(format!("{} · {} files · {} vectors", root.state, root.files, root.vectors));
                            if let Some(error) = &root.error { ui.small(error); }
                            ui.horizontal(|ui| {
                                if ui.add(ButtonRole::Secondary.button("Refresh index", palette)).clicked() { command = Some(Command::Rebuild(root.path.clone())); }
                                if ui.add(ButtonRole::Destructive.button("Remove indexed folder", palette)).clicked() { command = Some(Command::Remove(root.path.clone())); }
                            });
                        });
                    }
                    ui.collapsing("Index storage limits", |ui| {
                        ui.small("Soft limits for the database, WAL and pending writes. Model weights are separate. Reaching a limit pauses indexing and preserves existing data.");
                        ui.horizontal(|ui| { ui.label("MiB"); ui.add(egui::DragValue::new(&mut self.draft.limits.max_mib).range(16..=1_048_576)); });
                        ui.horizontal(|ui| { ui.label("Vectors"); ui.add(egui::DragValue::new(&mut self.draft.limits.max_vectors).range(1..=100_000_000)); });
                    });
                    ui.collapsing("Index maintenance", |ui| {
                        command = self.maintenance_ui(ui, busy, has_index, outcome, palette).or(command.take());
                    });
                });
                ui.separator();
                if let Some(error) = self.error.as_deref().or(error) {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                } else if !status.is_empty() {
                    ui.small(status);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(ButtonRole::Primary.button("Save preferences", palette))
                        .clicked()
                    {
                        self.draft.excluded_paths = self
                            .exclusions
                            .lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty())
                            .map(str::to_owned)
                            .collect();
                        self.draft.always_search = self
                            .locations
                            .lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty())
                            .map(str::to_owned)
                            .collect();
                        match validate(&self.draft) {
                            Ok(()) => {
                                self.error = None;
                                command = Some(Command::Preferences(self.draft.clone()));
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                    if ui
                        .add(ButtonRole::Secondary.button("Cancel", palette))
                        .clicked()
                    {
                        self.open = false;
                    }
                });
            });
        self.open &= open && !header_closed;
        command
    }
}

impl FileManager {
    pub(in crate::file_manager) fn open_search_settings(&mut self) {
        let error = self.search_service().err();
        let draft = self
            .search
            .service
            .as_ref()
            .map(|service| service.snapshot.lock().unwrap().settings.clone())
            .unwrap_or_else(|| self.search.settings.clone());
        self.search.preferences = Settings {
            open: true,
            locations: draft.always_search.join("\n"),
            exclusions: draft.excluded_paths.join("\n"),
            draft,
            error,
            backup_address: filesystem::display_path(
                &self.path().join("file-search-backup.sqlite"),
            ),
            clear_confirm: false,
            recover_confirm: false,
            restore_address: String::new(),
            restore_confirm: false,
            maintenance_pending: false,
        };
    }
    pub(in crate::file_manager) fn search_settings_ui(
        &mut self,
        ctx: &egui::Context,
        palette: &AppPalette,
    ) {
        if !self.search.preferences.open {
            return;
        }
        let state = self
            .search
            .service
            .as_ref()
            .map(|service| {
                let snapshot = service.snapshot.lock().unwrap();
                ViewState {
                    roots: snapshot.roots.clone(),
                    message: snapshot.message.clone(),
                    error: snapshot.capacity.clone().or_else(|| snapshot.error.clone()),
                    busy: snapshot.maintenance,
                    paused: snapshot.settings.paused,
                    has_index: snapshot.has_index,
                    outcome: snapshot.maintenance_outcome.clone(),
                }
            })
            .unwrap_or_default();
        if let Some(command) = self.search.preferences.show(ctx, &state, palette) {
            let maintenance = matches!(
                &command,
                Command::Restore(_) | Command::Clear | Command::Recover
            );
            match self
                .search_service()
                .and_then(|service| service.send(command))
            {
                Ok(()) => self.search.preferences.maintenance_pending |= maintenance,
                Err(error) => self.search.preferences.error = Some(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maintenance_completion_uses_acknowledged_pause_including_failure() {
        let context = egui::Context::default();
        let mut settings = Settings::default();
        for paused in [false, true] {
            settings.maintenance_pending = true;
            let busy = ViewState {
                busy: true,
                paused,
                ..Default::default()
            };
            let _ = clip_ui::test_support::run_frame(&context, Default::default(), |context| {
                settings.show(context, &busy, &AppPalette::default());
            });
            assert!(settings.maintenance_pending);
            let completed = ViewState {
                paused,
                ..Default::default()
            };
            let _ = clip_ui::test_support::run_frame(&context, Default::default(), |context| {
                settings.show(context, &completed, &AppPalette::default());
            });
            assert!(!settings.maintenance_pending);
            assert_eq!(settings.draft.paused, paused);
        }
    }

    #[test]
    fn preferences_cannot_opt_in_protected_locations_or_invalid_thresholds() {
        let mut config = FileSearchConfig::default();
        assert!(validate(&config).is_ok());
        for path in [
            "/proc",
            "/home/test/.ssh",
            "/home/test/project/.git",
            "relative",
        ] {
            config.always_search = vec![path.into()];
            assert!(validate(&config).is_err(), "{path}");
        }
        config.always_search = vec!["/home/test/Documents".into()];
        assert!(validate(&config).is_ok());
        for floor in [f32::NAN, f32::INFINITY, -1.1, 1.1] {
            config.semantic_floors.insert("text".into(), floor);
            assert!(validate(&config).is_err());
        }
        config.semantic_floors.clear();
        config.limits.max_vectors = 0;
        assert!(validate(&config).is_err());
        config.limits.max_vectors = 1;
        config.limits.max_mib = 15;
        assert!(validate(&config).is_err());
    }
}
