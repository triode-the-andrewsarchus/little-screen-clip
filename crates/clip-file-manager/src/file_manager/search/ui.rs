use crate::file_manager::{
    FileManager,
    ui::{key, list_id},
};
use clip_ui::buttons::ButtonRole;
use egui::{Id, Key, Modifiers, Ui};
use little_clip_core::palette::AppPalette;

pub(in crate::file_manager) fn input_id() -> Id {
    Id::unique("file_manager_search")
}
impl FileManager {
    pub(in crate::file_manager) fn search_columns(
        &mut self,
        ui: &mut Ui,
        header: egui::Rect,
        colors: crate::ui_appearance::WorkbenchColors,
    ) -> crate::file_manager::ui::ListColumns {
        use super::query::{Sort, SortField};
        use crate::file_manager::ui::{ListColumns, paint_text};
        let count = self.search.answers.count() + usize::from(self.search.images.active());
        let columns = if count == 1 {
            ListColumns::new(header).with_extra()
        } else {
            ListColumns::new(header).with_extras(count)
        };
        self.answer_headers(
            ui,
            header,
            columns,
            usize::from(self.search.images.active()),
            colors,
        );
        if !self.search.images.active() {
            return columns;
        }
        let Some(cell) = columns.extra_cell(header) else {
            return columns;
        };
        let field = if self.search.images.heading() == "Distance" {
            SortField::Similarity
        } else {
            SortField::Dhash
        };
        let active = self
            .search
            .applied
            .as_ref()
            .and_then(|query| query.sort)
            .filter(|sort| {
                sort.field == field
                    && self
                        .search
                        .answers
                        .current()
                        .is_none_or(|folder| folder.sort.is_none())
            });
        paint_text(
            ui,
            cell,
            0.0,
            cell.width(),
            self.search.images.heading(),
            if active.is_some() {
                colors.accent
            } else {
                colors.text_secondary
            },
        );
        if let Some(sort) = active {
            let icon = if sort.descending {
                crate::icons::Icon::ArrowDown
            } else {
                crate::icons::Icon::ArrowUp
            };
            icon.paint(
                ui.painter(),
                egui::Rect::from_center_size(
                    egui::pos2(cell.left() + 80.0, cell.center().y),
                    egui::vec2(14.0, 14.0),
                ),
                colors.accent,
            );
        }
        if ui
            .interact(cell, Id::unique("image_hash_sort"), egui::Sense::click())
            .on_hover_text("Sort by image hash/distance; click again to reverse")
            .clicked()
        {
            if let Some(folder) = self.search.answers.current_mut() {
                folder.sort = None;
            }
            if let Some(query) = &mut self.search.applied {
                query.sort = Some(Sort {
                    field,
                    descending: active.is_some_and(|sort| !sort.descending),
                });
            }
            self.rebuild_visible();
        }
        columns
    }
    pub(in crate::file_manager) fn search_navigation_keys(&mut self, ctx: &egui::Context) -> bool {
        // egui menu_button menus are separate from Memory's popup registry.
        // Leave Escape/Enter to the menu and its text fields while it is open.
        if self.search.controls.visible {
            return true;
        }
        let focused = ctx.memory(|memory| memory.focused());
        let find_target = [None, Some(list_id()), Some(input_id())].contains(&focused)
            && !egui::Popup::is_any_open(ctx);
        if find_target
            && (!self.is_photo_globe() || self.search.open)
            && key(ctx, Modifiers::CTRL, Key::F)
        {
            let literal = self.search.literal;
            self.search.open(self.search.draft.clone());
            self.search.literal = literal;
            self.type_navigation.clear();
            return true;
        }
        if self.search.open && find_target && key(ctx, Modifiers::NONE, Key::Escape) {
            self.close_search();
            ctx.memory_mut(|memory| memory.request_focus(list_id()));
            return true;
        }
        if self.search.focus || focused == Some(input_id()) {
            return true;
        }
        self.type_navigation_keys(ctx);
        self.search.focus
    }

    pub(in crate::file_manager) fn search_ui(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if !self.search.open {
            return;
        }
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let mut submit = false;
        let mut close = false;
        self.search.completion.keys(
            ui.ctx(),
            input_id(),
            &mut self.search.draft,
            self.search.literal,
        );
        ui.add_space(crate::ui_ext::SPACE_XS);
        let edit_output = ui
            .horizontal(|ui| {
                crate::icons::Icon::Search.ui(ui, crate::ui_ext::CONTROL_ICON_SIZE, colors.accent);
let label = ui.label("Find");
if self.search.automatic { label.clone().on_hover_text("Search as you type in the automatic scope"); }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    close = ui.add(ButtonRole::Secondary.button("Close", palette)).clicked();
                    submit |= ui.add(ButtonRole::Primary.button("Search", palette)).clicked();
                    let mut options_visible = false;
                    ui.menu_button("Options", |ui| {
                        options_visible = true;
                        if let Some(command) = self.search.controls.ui(
                            ui,
                            &self.search.draft,
                            self.search.literal,
                            palette,
                        ) {
                            self.search.draft = command;
                            self.search.literal = false;
                            self.search.automatic = false;
                            self.search.edit_at = None;
                            self.search.error = None;
                            self.search.focus = true;
                            ui.close();
                        }
                    });
                    self.search.controls.visible = options_visible;
                    if clip_ui::buttons::toggle(ui, &mut self.search.literal, "Literal")
                        .on_hover_text(
                            "Treat the whole input as a filename, including a leading colon. Changes apply when you press Search.",
                        )
                        .changed()
                    {
                        self.search.focus = true;
                        self.search.automatic = false;
                        self.search.edit_at = None;
                    }
                    let focus_input = self.search.focus;
                    if focus_input {
                        self.search.focus = false;
                        // Apply pending focus before TextEdit consumes this frame's
                        // events, including paste/Enter queued with Ctrl+F.
                        ui.memory_mut(|memory| memory.request_focus(input_id()));
                    }
                    let mut output = egui::TextEdit::singleline(&mut self.search.draft)
                        .id(input_id())
                        .hint_text(":image,10kb..2MB name  ·  :emb:\"description\"")
                        .desired_width(ui.available_width().max(80.0))
                        .show(ui);
                    output.response.response = output.response.response.labelled_by(label.id);
                    if self.search.automatic && output.response.changed() {
                        self.search.edited(ui.input(|input| input.time));
                    }
                    // lost_focus only recognizes a field focused in the previous
                    // frame, so also accept Enter with this frame's explicit Ctrl+F.
                    submit |= (focus_input || output.response.lost_focus())
                        && ui.input(|input| input.key_pressed(Key::Enter));
                    output
                })
                .inner
            })
            .inner;
        self.search.completion.ui(
            ui,
            &mut self.search.draft,
            self.search.literal,
            &edit_output,
        );
        let live = self.search.live_submission(ui.ctx()) && !submit;
        submit |= live;
        self.search_status(ui, palette);
        if submit {
            ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
            self.search.edit_at = None;
            self.apply_search();
            if !live {
                ui.memory_mut(|memory| memory.request_focus(list_id()));
            }
        }
        if close {
            self.close_search();
            ui.memory_mut(|memory| memory.request_focus(list_id()));
        }
        if let Some(service) = &self.search.service {
            let notify = self.search.notifier.get_or_insert_with(|| {
                let ctx = ui.ctx().clone();
                std::sync::Arc::new(move || ctx.request_repaint_of(egui::ViewportId::ROOT))
            });
            service.set_notifier(notify.clone());
        }
    }

    fn search_status(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let row_height = ui
            .text_style_height(&egui::TextStyle::Small)
            .max(clip_ui::ui_ext::COMPACT_CONTROL_HEIGHT);
        let is_busy =
            self.search.edit_at.is_some() || self.search.pending || self.search.images.active();
        let checked = if self.search.pending {
            self.search
                .service
                .as_ref()
                .and_then(|service| service.snapshot().checked_segments(self.search.request_id))
        } else {
            None
        };
        let busy_visible = checked.is_some()
            || clip_ui::ui_ext::debounced_busy(
                ui.ctx(),
                Id::unique("fm_search_status_busy"),
                is_busy,
                clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
            );
        if is_busy {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }

        let load_more_visible =
            self.search.applied.is_some() && self.visible.len() < self.search.matching_count;
        let date_summary = self
            .search
            .applied
            .as_ref()
            .and_then(super::query::Query::date_summary);

        let row_size = egui::vec2(ui.available_width(), row_height);
        ui.allocate_ui_with_layout(
            row_size,
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_size(row_size);
                ui.set_max_height(row_height);
                ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                if load_more_visible {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(ButtonRole::Secondary.button("Load more", palette).compact())
                            .clicked()
                        {
                            self.search.result_pages = self.search.result_pages.saturating_add(1);
                            self.rebuild_visible();
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            self.render_search_status_text(
                                ui,
                                colors,
                                busy_visible,
                                checked,
                                date_summary.as_deref(),
                            );
                        });
                    });
                } else {
                    self.render_search_status_text(
                        ui,
                        colors,
                        busy_visible,
                        checked,
                        date_summary.as_deref(),
                    );
                }
            },
        );
    }

    fn render_search_status_text(
        &self,
        ui: &mut Ui,
        colors: crate::ui_appearance::WorkbenchColors,
        busy_visible: bool,
        checked: Option<u64>,
        date_summary: Option<&str>,
    ) {
        if let Some(error) = &self.search.error {
            crate::icons::Icon::Alert.ui(ui, clip_ui::ui_ext::CONTROL_ICON_SIZE, colors.danger);
            ui.add(
                egui::Label::new(egui::RichText::new(error).small().color(colors.danger))
                    .truncate(),
            )
            .on_hover_text(error);
            return;
        }
        if busy_visible {
            let status_text = if self.search.edit_at.is_some() {
                "Updating filename search…".to_string()
            } else if self.search.pending {
                if let Some(checked) = checked {
                    format!("Searching · {checked} indexed parts checked…")
                } else if self.search.automatic {
                    "No local matches · searching subtree and configured locations…".to_string()
                } else {
                    "Searching…".to_string()
                }
            } else if let Some(directory) = &self.directory {
                self.search.images.status(directory, &self.visible)
            } else {
                "Searching…".to_string()
            };
            ui.add(egui::Spinner::new().size(clip_ui::ui_ext::CONTROL_ICON_SIZE));
            ui.add(egui::Label::new(egui::RichText::new(&status_text).small()).truncate())
                .on_hover_text(status_text);
            return;
        }
        if self.search.applied.is_some() {
            let scope = if self.search.message.is_empty() {
                "Current folder"
            } else {
                &self.search.message
            };
            let text = match date_summary {
                Some(summary) if !summary.is_empty() => format!(
                    "{} of {} matching entries · {scope} · {summary}",
                    self.visible.len(),
                    self.search.matching_count
                ),
                _ => format!(
                    "{} of {} matching entries · {scope}",
                    self.visible.len(),
                    self.search.matching_count
                ),
            };
            ui.add(egui::Label::new(egui::RichText::new(&text).small()).truncate())
                .on_hover_text(text);
        }
    }

    pub(in crate::file_manager) fn index_ui(
        &mut self,
        ui: &mut Ui,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        use super::{policy, service::Command};
        let path = self.path().to_path_buf();
        let (roots, message, error, backend) = self
            .search
            .service
            .as_ref()
            .map(|service| {
                let snapshot = service.snapshot();
                (
                    snapshot.roots.clone(),
                    snapshot.message.clone(),
                    snapshot.capacity.clone().or_else(|| snapshot.error.clone()),
                    snapshot.backend.clone(),
                )
            })
            .unwrap_or_default();
        let mount = self
            .directory
            .as_ref()
            .filter(|directory| directory.path == path)
            .and_then(|directory| directory.mount);
        let root = roots
            .iter()
            .filter(|root| root.covers(&path, mount))
            .max_by_key(|root| root.path.components().count());
        let user_excluded = policy::exclusions(&self.search.settings.excluded_paths)
            .map_or(true, |exclusions| {
                policy::matches_exclusion(&path, &exclusions)
            });
        let blocked = self
            .drives
            .index_exclusion(&path)
            .or_else(|| policy::excluded_by_name(&path))
            .or(user_excluded.then_some("Excluded in Search settings"));
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
        let semantic = match root
            .filter(|_| blocked.is_none())
            .map(|root| root.state.as_str())
        {
            Some("ready") if mount.is_some() && root.is_some_and(|root| root.mount == mount) => {
                colors.success
            }
            Some(_) => colors.warning,
            None => colors.danger,
        };
        let color = clip_ui::ui_ext::contrast_text_c32(colors.raised, Some(semantic), palette);
        let tooltip = blocked.map(str::to_owned).unwrap_or_else(|| match root {
            None => "Not indexed. Click to enroll this folder and its eligible subfolders.".into(),
            Some(root) => [
                format!(
                    "{} · {} files · {} indexed items",
                    root.state, root.files, root.vectors
                ),
                root.error.clone().unwrap_or_default(),
                message.clone(),
            ]
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        });
        let response = ui
            .add_enabled(
                blocked.is_none(),
                ButtonRole::Secondary
                    .button("Index", palette)
                    .stroke(egui::Stroke::new(1.0, color)),
            )
            .on_hover_text(tooltip);
        let popup = ui.make_persistent_id("folder_index_settings");
        let mut command = None;
        if response.clicked() && root.is_none() {
            command = Some(Command::Enroll(path.clone()));
        }
        egui::Popup::from_toggle_button_response(&response)
            .id(popup)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                command = index_menu(
                    ui,
                    palette,
                    root,
                    &message,
                    error.as_deref(),
                    backend.as_deref(),
                )
                .or(command.take());
            });
        if let Some(command) = command
            && let Err(error) = self
                .search_service()
                .and_then(|service| service.send(command))
        {
            self.search.error = Some(error);
        }
        if self.search.pending
            || roots
                .iter()
                .any(|root| matches!(root.state.as_str(), "checking" | "building"))
        {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

impl super::image_order::ImageOrder {
    pub(in crate::file_manager) fn paint_cell(
        &self,
        ui: &Ui,
        columns: crate::file_manager::ui::ListColumns,
        row: egui::Rect,
        entry: &crate::file_manager::filesystem::Entry,
        colors: crate::ui_appearance::WorkbenchColors,
    ) {
        if !self.active() {
            return;
        }
        if let Some(cell) = columns.extra_cell(row) {
            crate::file_manager::ui::paint_text(
                ui,
                cell,
                0.0,
                cell.width() - 8.0,
                &self.cell(entry),
                colors.text_secondary,
            );
        }
    }
}

fn index_menu(
    ui: &mut Ui,
    palette: &little_clip_core::palette::AppPalette,
    root: Option<&super::store::RootState>,
    message: &str,
    error: Option<&str>,
    backend: Option<&str>,
) -> Option<super::service::Command> {
    use super::service::Command;
    let mut command = None;
    ui.set_max_width(380.0);
    ui.label("Local semantic search");
    if let Some(backend) = backend {
        ui.small(format!("Processing on {backend}"));
    }
    if !message.is_empty() {
        ui.small(message);
    }
    if let Some(error) = error {
        ui.colored_label(ui.visuals().error_fg_color, error);
    }
    ui.separator();
    if let Some(root) = root {
        ui.label(format!(
            "{} files · {} indexed items",
            root.files, root.vectors
        ));
        if ui
            .add(ButtonRole::Secondary.button("Rebuild index", palette))
            .clicked()
        {
            command = Some(Command::Rebuild(root.path.clone()));
            ui.close();
        }
        if ui
            .add(ButtonRole::Secondary.button("Remove indexed folder", palette))
            .clicked()
        {
            command = Some(Command::Remove(root.path.clone()));
            ui.close();
        }
    }
    if ui
        .add(ButtonRole::Secondary.button("Install semantic search", palette))
        .on_hover_text("Downloads about 865 MB and sets up local search.")
        .clicked()
    {
        command = Some(Command::Setup);
        ui.close();
    }
    if ui
        .add(ButtonRole::Secondary.button("Install answer model", palette))
        .on_hover_text(
            "Downloads about 10.7 GB for local answers, plus 865 MB if semantic search is missing.",
        )
        .clicked()
    {
        command = Some(Command::SetupAnswer);
        ui.close();
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::search::query::Query;
    use little_clip_core::config::WorkbenchAppearance;

    #[test]
    fn search_header_keeps_constant_height_across_idle_busy_and_results() {
        let mut manager = FileManager::default();
        manager.search.open(String::new());
        manager.search.focus = false;
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);

        let measure = |browser: &mut FileManager, time: f64| -> (f32, Vec<String>) {
            let mut height = 0.0;
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(720.0, 240.0),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            let start = ui.cursor().top();
                            browser.search_ui(ui, &palette);
                            height = ui.cursor().top() - start;
                        });
                    });
                },
            );
            let texts = output
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) => Some(text.galley.text().to_owned()),
                    _ => None,
                })
                .collect();
            (height, texts)
        };

        let (idle_h, _) = measure(&mut manager, 1.0);
        manager.search.pending = true;
        let (early_busy_h, early_texts) = measure(&mut manager, 1.05);
        assert_eq!(early_busy_h, idle_h);
        assert!(
            !early_texts.iter().any(|t| t.contains("Searching")),
            "sub-180ms search should not flash busy text: {early_texts:?}"
        );

        let (late_busy_h, late_texts) = measure(&mut manager, 1.3);
        assert_eq!(late_busy_h, idle_h);
        assert!(late_texts.iter().any(|t| t.contains("Searching")));

        manager.search.pending = false;
        manager.search.applied = Some(Query::parse("after:2025-01-01 report").unwrap());
        manager.search.matching_count = 42;
        let (results_h, result_texts) = measure(&mut manager, 1.5);
        assert_eq!(results_h, idle_h);
        assert!(result_texts.iter().any(|t| t == "Load more"));

        manager.search.error = Some("Search failed".into());
        let (error_h, _) = measure(&mut manager, 1.7);
        assert_eq!(error_h, idle_h);
    }
}
