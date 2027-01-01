use std::path::PathBuf;

use super::{
    pdf_strip::focus_id as pdf_id, text_strip::selection::focus_id as minimap_id,
    video_timeline::selection::focus_id as timeline_id,
};
use egui::{Color32, FontId, Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};
use little_clip_core::palette::AppPalette;

use super::{FileManager, Navigation, display_path};
use crate::icons::Icon;
use crate::ui_appearance::WorkbenchColors;
use crate::ui_ext;

mod bookmarks;
mod columns;
pub(crate) mod gallery;
mod list;
mod mounts;
pub(super) mod music;
pub(super) mod video;

const ROW_HEIGHT: f32 = 28.0;
pub(super) const GROUP_HEADER_HEIGHT: f32 = 52.0;

#[derive(Clone, Debug)]
pub(super) struct ListAnchor {
    paths: Vec<PathBuf>,
    fallbacks: Vec<PathBuf>,
    within: f32,
    content_offset: f32,
    height: f32,
    masonry: bool,
}

impl ListAnchor {
    fn restored_within(
        &self,
        primary: bool,
        content_offset: f32,
        tile_y: Option<f32>,
        height: f32,
    ) -> f32 {
        if self.masonry || tile_y.is_some() {
            // Keep a partially visible header in place. An exact tile boundary
            // belongs to the image below it, including when toggling the grid.
            if primary && self.within < self.content_offset {
                return self.within.min(content_offset);
            }
            let delta = if primary {
                self.within - self.content_offset
            } else {
                0.0
            };
            return (content_offset + tile_y.unwrap_or_default() + delta).min(height);
        }
        if !primary {
            return 0.0;
        }
        if self.within > self.content_offset && (height - self.height).abs() > 0.5 {
            let remaining = (self.height - self.within).max(0.0);
            return (height - remaining).clamp(0.0, height);
        }
        self.within.min(height)
    }
}

impl PartialEq for ListAnchor {
    fn eq(&self, other: &Self) -> bool {
        self.paths == other.paths
            && self.within == other.within
            && self.content_offset == other.content_offset
            && self.height == other.height
            && self.masonry == other.masonry
    }
}

pub(super) fn address_id() -> Id {
    Id::unique("file_manager_address")
}
pub(super) fn list_id() -> Id {
    Id::unique("file_manager_list_focus")
}
fn tree_id() -> Id {
    Id::unique("file_manager_tree_focus")
}

fn strip_focus_ids() -> [Id; 6] {
    [
        music::waveform_id(),
        super::midi_strip::focus_id(),
        minimap_id(),
        timeline_id(),
        pdf_id(),
        super::scope_view::strip::focus_id(),
    ]
}

pub(super) fn key(ctx: &egui::Context, modifiers: Modifiers, key: Key) -> bool {
    ctx.input_mut(|input| input.consume_key(modifiers, key))
}

impl FileManager {
    pub(crate) fn handle_address_escape(&mut self, ctx: &egui::Context) {
        if self.edits.dialog.is_none()
            && !self.transfers_modal()
            && self.address_editing
            && key(ctx, Modifiers::NONE, Key::Escape)
        {
            self.address = self.location_label();
            ctx.memory_mut(|memory| memory.request_focus(list_id()));
        }
    }

    pub(crate) fn ui(&mut self, ui: &mut Ui, palette: &AppPalette) {
        self.drop_targets.clear();
        self.bookmark_drop_rect = None;
        self.shelf_collected_drop_rect = None;
        self.shelf_hand_drop_rects.clear();
        self.sync_preview_context();
        let settle_focus = self.sync_browser_focus(ui.ctx());
        let focus_handoff = self.focus_list;
        self.shortcuts(ui.ctx());
        if self.browser_modal() {
            ui.disable();
        }
        let colors = WorkbenchColors::from_palette(palette);
        let header = egui::Panel::top("file_manager_header")
            .show_separator_line(false)
            .frame(
                egui::Frame::NONE
                    .fill(colors.panel)
                    .inner_margin(egui::Margin::symmetric(8, 6)),
            )
            .show(ui, |ui| {
                self.toolbar(ui, palette);
                self.search_ui(ui, palette);
                self.answer_columns_ui(ui, palette);
                self.sync_preview_context();
                self.media_view_toolbar(ui, palette);
            });
        let hr = header.response.rect;
        ui.painter().line_segment(
            [hr.left_bottom(), hr.right_bottom()],
            egui::Stroke::new(1.0_f32, colors.border_subtle),
        );
        self.docked_panels(ui, palette);
        // A coalesced header click can also clear focus during the later list
        // background interaction. Restore it only after that interaction ends.
        if std::mem::take(&mut self.focus_list) && !self.browser_modal() && !popup_open(ui.ctx()) {
            let text_focus = ui
                .memory(|memory| memory.focused())
                .and_then(|id| egui::TextEdit::load_state(ui.ctx(), id))
                .is_some();
            if !text_focus {
                ui.memory_mut(|memory| memory.request_focus(list_id()));
                self.focus_list = settle_focus || !focus_handoff;
                if self.focus_list {
                    ui.ctx().request_repaint();
                }
            }
        }
        ui.memory_mut(|memory| {
            for id in [tree_id(), list_id()].into_iter().chain(strip_focus_ids()) {
                memory.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        escape: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            }
        });
        self.drive_windows(ui.ctx(), palette);
        self.naming_ui(ui.ctx(), palette);
        self.transfer_windows(ui.ctx(), palette);
        self.search_settings_ui(ui.ctx(), palette);
        self.large_video_copy_ui(ui.ctx(), palette);
        let file_clipboard = !self.browser_modal()
            && ui.memory(|memory| {
                memory.has_focus(list_id())
                    || memory
                        .focused()
                        .is_some_and(|id| strip_focus_ids().contains(&id))
            });
        let text_focus_shortcuts = if ui.memory(|memory| memory.has_focus(list_id())) {
            vec![egui::KeyboardShortcut::new(Modifiers::CTRL, Key::F)]
        } else {
            Vec::new()
        };
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                egui::Id::unique(egui_winit::CLIPBOARD_SHORTCUTS_AS_KEYS),
                file_clipboard,
            );
            data.insert_temp(
                egui::Id::unique(egui_winit::CLIPBOARD_TEXT_FOCUS_SHORTCUTS),
                text_focus_shortcuts,
            );
        });
    }

    pub(super) fn schedule_repaints(&self, ctx: &egui::Context) {
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        if let Some(last) = &self.last_status {
            let elapsed = last.timestamp.elapsed();
            if elapsed < super::STATUS_MIN_DURATION {
                ctx.request_repaint_after(super::STATUS_MIN_DURATION - elapsed);
            }
        }
        ctx.request_repaint_after(if self.shelf.open {
            std::time::Duration::from_millis(500)
        } else {
            std::time::Duration::from_secs(3)
        });
        if self.pending.is_some()
            || self.bookmarks.busy()
            || self.constellation.busy()
            || self.mounts.busy()
            || self.edit_busy()
            || self.fuse_mounts.busy()
            || self.transfers.needs_repaint()
            || self.shelf.busy()
            || self.archives.busy()
            || self.watch.is_some()
            || self.tree.branches.values().any(|branch| {
                branch.expanded && branch.directory.is_none() && branch.error.is_none()
            })
        {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    fn copy_strip_selection(&mut self, ctx: &egui::Context) {
        if ctx.memory(|memory| memory.has_focus(super::scope_view::strip::focus_id())) {
            if let Some(selection) = self.previews.scope_selection.clone() {
                let context = self.search_preview_context();
                self.preview_copies
                    .start(ctx, move |cancel| selection.export(&context, cancel));
            }
        } else if ctx.memory(|memory| memory.has_focus(super::midi_strip::focus_id())) {
            self.midi.copy_selection(ctx.input(|input| input.time));
        } else if ctx.memory(|memory| memory.has_focus(minimap_id())) {
            self.copy_text_range(ctx);
        } else if ctx.memory(|memory| memory.has_focus(pdf_id())) {
            self.copy_pdf_pages(ctx);
        } else if ctx.memory(|memory| memory.has_focus(timeline_id())) {
            self.copy_video_range(ctx, super::video_timeline::selection::CopyKind::Video);
        } else {
            self.copy_music_range();
        }
    }
    fn copy_text_range(&mut self, ctx: &egui::Context) {
        if let Some(selection) = self.previews.text_selection.range.clone() {
            self.preview_copies
                .start(ctx, move |cancel| selection.export(cancel));
        }
    }

    fn copy_pdf_pages(&mut self, ctx: &egui::Context) {
        let selection = &mut self.previews.pdf_pages.selection;
        if let Some(pages) = selection
            .requested
            .take()
            .or_else(|| selection.selected.clone())
        {
            let context = self.search_preview_context();
            self.preview_copies
                .start(ctx, move |cancel| pages.export(&context, cancel));
        }
    }

    fn docked_panels(&mut self, ui: &mut Ui, palette: &AppPalette) {
        let colors = WorkbenchColors::from_palette(palette);
        if self.shelf.open {
            let height = (ui.available_height() * 0.40)
                .clamp(196.0, 264.0)
                .min(ui.available_height());
            let shelf_panel = egui::Panel::bottom("file_manager_shelf")
                .default_size(height)
                .size_range(height.min(148.)..=(ui.available_height() * 0.65).max(height))
                .frame(egui::Frame::NONE.fill(colors.recessed).inner_margin(8.0))
                .show(ui, |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
                    self.shelf_ui(ui, palette);
                });
            let sr = shelf_panel.response.rect;
            ui.painter().line_segment(
                [sr.left_top(), sr.right_top()],
                egui::Stroke::new(1.0_f32, colors.border_subtle),
            );
        }
        self.status_overlay(ui, colors, palette);
        if !self.is_photo_globe() {
            let sidebar_panel = egui::Panel::left("file_manager_folders")
                .default_size(240.0)
                .size_range(150.0..=400.0)
                .resizable(true)
                .frame(
                    egui::Frame::NONE
                        .fill(colors.recessed)
                        .inner_margin(egui::Margin::same(6)),
                )
                .show(ui, |ui| self.sidebar_ui(ui, colors, palette));
            let lr = sidebar_panel.response.rect;
            ui.painter().line_segment(
                [lr.right_top(), lr.right_bottom()],
                egui::Stroke::new(1.0_f32, colors.border_subtle),
            );
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.inner_margin(
                if self.view == super::BrowserView::Constellation {
                    0.0
                } else {
                    8.0
                },
            ))
            .show(ui, |ui| self.folder_content(ui, colors, palette));
    }

    fn folder_content(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        use super::BrowserView;
        if ui.is_enabled() && matches!(self.view, BrowserView::List | BrowserView::Photos) {
            self.drop_targets.push((
                ui.available_rect_before_wrap().intersect(ui.clip_rect()),
                self.path().to_path_buf(),
            ));
        }
        match self.view {
            BrowserView::Columns => self.columns_ui(ui, colors, palette),
            BrowserView::Photos => self.gallery_ui(ui, colors, palette),
            BrowserView::Constellation => self.constellation_ui(ui, colors, palette),
            BrowserView::List => self.list_ui(ui, colors, palette),
        }
    }

    pub(super) fn constellation_ui(
        &mut self,
        ui: &mut Ui,
        _colors: WorkbenchColors,
        palette: &AppPalette,
    ) {
        let current_path = self.path().to_path_buf();
        self.constellation.check_and_load_folder(&current_path);

        let mut sample_to_play: Option<PathBuf> = None;
        let mut sample_to_select: Option<PathBuf> = None;

        self.constellation.render_ui(
            ui,
            &current_path,
            palette,
            &mut |path| {
                sample_to_play = Some(path.to_path_buf());
            },
            &mut |path| {
                sample_to_select = Some(path.to_path_buf());
            },
        );

        self.retire_constellation_audition();
        if let Some(p) = sample_to_play {
            let guard = self.search_source_guard(&p);
            self.music.play(&p, guard);
        }
        if let Some(p) = sample_to_select {
            self.select(p);
        }
    }

    pub(super) fn browser_modal(&self) -> bool {
        self.drives.modal()
            || self.edits.dialog.is_some()
            || self.transfers_modal()
            || self.search.preferences.open
            || self.large_video_copy.is_some()
    }

    fn sync_browser_focus(&mut self, ctx: &egui::Context) -> bool {
        let modal = self.browser_modal();
        let focused = ctx.memory(|memory| memory.focused());
        let default_list = matches!(
            self.view,
            super::BrowserView::List | super::BrowserView::Columns
        ) && focused.is_none();
        let requested = self.was_modal || self.focus_list || default_list;
        self.was_modal = modal;
        let owns_arrows =
            focused.is_some_and(|id| id == tree_id() || strip_focus_ids().contains(&id));
        // Explicit sidebar/strip focus, clicks and Tab choose their own target.
        if owns_arrows
            || ctx.input(|input| {
                input.pointer.any_down()
                    || input.pointer.any_released()
                    || input.key_pressed(Key::Tab)
            })
        {
            self.focus_list = false;
            return false;
        }
        if !modal && !popup_open(ctx) && requested {
            self.focus_list = true;
            ctx.memory_mut(|memory| memory.request_focus(list_id()));
            // egui installs a focus lock only after the target owned the
            // previous frame. Repaint until that handoff settles, retaining
            // arrows even if egui's pending directional focus runs meanwhile.
            return focused != Some(list_id())
                || ctx.input(|input| {
                    [
                        Key::ArrowUp,
                        Key::ArrowDown,
                        Key::ArrowLeft,
                        Key::ArrowRight,
                    ]
                    .into_iter()
                    .any(|key| input.key_pressed(key))
                });
        }
        false
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.browser_modal() {
            self.type_navigation.clear();
            return;
        }
        if self.view == super::BrowserView::Constellation {
            self.constellation_shortcuts(ctx);
            return;
        }
        self.navigation_shortcuts(ctx);
        if self.search_navigation_keys(ctx) {
            return;
        }
        if ctx.memory(|memory| memory.has_focus(address_id())) {
            return;
        }
        self.selection_shortcuts(ctx);
        if key(
            ctx,
            Modifiers {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            Key::N,
        ) {
            self.begin_naming(super::edits::NamingAction::Folder);
        }
        if ctx.memory(|memory| memory.has_focus(tree_id())) {
            self.tree_shortcuts(ctx);
        } else if let Some(id) = ctx
            .memory(|memory| memory.focused())
            .filter(|id| strip_focus_ids().contains(id))
        {
            self.strip_shortcuts(ctx, id);
        } else if ctx.memory(|memory| memory.has_focus(list_id())) {
            self.list_shortcuts(ctx);
            if self.edits.dialog.is_some() {
                return;
            }
            if key(ctx, Modifiers::NONE, Key::ArrowDown) {
                self.move_selection(true, false);
            }
            if key(ctx, Modifiers::NONE, Key::ArrowUp) {
                self.move_selection(false, false);
            }
            if key(ctx, Modifiers::NONE, Key::Enter) {
                self.open_selected();
            }
        }
    }

    fn strip_shortcuts(&mut self, ctx: &egui::Context, id: Id) {
        if [minimap_id(), timeline_id(), pdf_id()].contains(&id)
            && !popup_open(ctx)
            && key(ctx, Modifiers::NONE, Key::Escape)
        {
            self.previews.text_selection.range = None;
            self.video_previews.selection = None;
            self.previews.pdf_pages.selection.selected = None;
            self.focus_list = true;
        }
        if key(ctx, Modifiers::CTRL, Key::C) {
            self.copy_strip_selection(ctx);
        }
        if key(ctx, Modifiers::CTRL, Key::V) {
            self.paste_files();
        }
    }

    fn constellation_shortcuts(&mut self, ctx: &egui::Context) {
        self.type_navigation.clear();
        if key(ctx, Modifiers::CTRL, Key::F)
            || (!ctx.egui_wants_keyboard_input()
                && !self.constellation.uses_pad_key('/')
                && key(ctx, Modifiers::NONE, Key::Slash))
        {
            self.constellation.focus_search = true;
        }
        self.navigation_shortcuts(ctx);
    }

    fn navigation_shortcuts(&mut self, ctx: &egui::Context) {
        if key(ctx, Modifiers::CTRL, Key::L) {
            self.focus_address = true;
        }
        if key(ctx, Modifiers::ALT, Key::ArrowLeft)
            || (!popup_open(ctx)
                && ctx.input(|input| input.pointer.button_pressed(egui::PointerButton::Extra1)))
        {
            self.history_step(false);
        }
        if key(ctx, Modifiers::ALT, Key::ArrowRight)
            || (!popup_open(ctx)
                && ctx.input(|input| input.pointer.button_pressed(egui::PointerButton::Extra2)))
        {
            self.history_step(true);
        }
        if key(ctx, Modifiers::ALT, Key::ArrowUp) {
            self.parent();
        }
        if key(ctx, Modifiers::NONE, Key::F5) {
            self.refresh();
        }
        if key(ctx, Modifiers::CTRL, Key::H) {
            self.toggle_hidden();
        }
    }

    fn list_shortcuts(&mut self, ctx: &egui::Context) {
        self.column_shortcuts(ctx);
        if self.view == super::BrowserView::Photos {
            for (key_code, delta) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                if key(ctx, Modifiers::NONE, key_code) {
                    self.move_selection_by(delta, false);
                } else if key(ctx, Modifiers::SHIFT, key_code) {
                    self.move_selection_by(delta, true);
                }
            }
        } else if self.view == super::BrowserView::List && self.selected_in_side_by_side_row() {
            for (key_code, delta) in [(Key::ArrowLeft, -1), (Key::ArrowRight, 1)] {
                if key(ctx, Modifiers::NONE, key_code) {
                    self.move_side_by_side_selection(delta, false);
                } else if key(ctx, Modifiers::SHIFT, key_code) {
                    self.move_side_by_side_selection(delta, true);
                }
            }
        }
        self.transfer_shortcuts(ctx);
        if key(ctx, Modifiers::CTRL, Key::A) {
            self.select_all();
        }
        if key(ctx, Modifiers::NONE, Key::Escape)
            && (!self.is_photo_globe() || !self.photo_globe.close_stack())
        {
            self.clear_selection();
        }
        if key(ctx, Modifiers::NONE, Key::F2) {
            self.begin_rename();
        }
        if key(ctx, Modifiers::SHIFT, Key::ArrowDown) {
            self.move_selection(true, true);
        }
        if key(ctx, Modifiers::SHIFT, Key::ArrowUp) {
            self.move_selection(false, true);
        }
    }

    fn transfer_shortcuts(&mut self, ctx: &egui::Context) {
        if key(ctx, Modifiers::CTRL, Key::C) {
            self.copy_selection(false);
        }
        if key(ctx, Modifiers::CTRL, Key::X) {
            self.copy_selection(true);
        }
        if key(ctx, Modifiers::CTRL, Key::V) {
            self.paste_files();
        }
        if key(ctx, Modifiers::SHIFT, Key::Delete) {
            self.confirm_delete(true);
        }
        if key(ctx, Modifiers::NONE, Key::Delete) {
            self.confirm_delete(false);
        }
    }

    fn tree_shortcuts(&mut self, ctx: &egui::Context) {
        let rows = self.tree.rows(self.show_hidden);
        if rows.is_empty() {
            return;
        }
        let index = rows
            .iter()
            .position(|row| Some(&row.path) == self.tree.selected.as_ref())
            .unwrap_or(0);
        let target = if key(ctx, Modifiers::NONE, Key::ArrowDown) {
            Some((index + 1).min(rows.len() - 1))
        } else if key(ctx, Modifiers::NONE, Key::ArrowUp) {
            Some(index.saturating_sub(1))
        } else {
            None
        };
        if let Some(target) = target {
            self.tree.selected = Some(rows[target].path.clone());
            self.tree.reveal = true;
        }
        let path = self
            .tree
            .selected
            .clone()
            .unwrap_or_else(|| rows[0].path.clone());
        if key(ctx, Modifiers::NONE, Key::Enter) {
            self.navigate(path.clone(), Navigation::New);
        }
        let expanded = self
            .tree
            .branches
            .get(&path)
            .is_some_and(|branch| branch.expanded);
        if (key(ctx, Modifiers::NONE, Key::ArrowRight) && !expanded)
            || (key(ctx, Modifiers::NONE, Key::ArrowLeft) && expanded)
        {
            self.tree.toggle(path);
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ui.horizontal(|ui| {
            if nav_button(
                ui,
                Icon::ArrowLeft,
                "Back [Alt+Left]",
                self.index.is_some_and(|i| i > 0),
                palette,
            ) {
                self.history_step(false);
            }
            if nav_button(
                ui,
                Icon::ArrowRight,
                "Forward [Alt+Right]",
                self.index.is_some_and(|i| i + 1 < self.history.len()),
                palette,
            ) {
                self.history_step(true);
            }
            if nav_button(
                ui,
                Icon::ArrowUp,
                "Parent folder [Alt+Up]",
                self.path().parent().is_some(),
                palette,
            ) {
                self.parent();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let colors = WorkbenchColors::from_palette(palette);
                let hidden_tip = if self.show_hidden {
                    "Hide hidden files [Ctrl+H]"
                } else {
                    "Show hidden files [Ctrl+H]"
                };
                let hidden_response = ui
                    .add(ui_ext::icon_button(
                        Icon::Eye,
                        ui_ext::CONTROL_ICON_SIZE,
                        if self.show_hidden {
                            colors.accent
                        } else {
                            colors.panel
                        },
                        None,
                        palette,
                    ))
                    .on_hover_text(hidden_tip);
                hidden_response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        self.show_hidden,
                        "Hidden files",
                    )
                });
                if hidden_response.clicked() {
                    self.toggle_hidden();
                }
                if nav_button(ui, Icon::Repeat, "Refresh [F5]", true, palette) {
                    self.refresh();
                }
                self.index_ui(ui, palette);
                let address_outer = ui.available_width().max(80.0);
                let row_rect = Rect::from_min_size(
                    ui.available_rect_before_wrap().min,
                    vec2(address_outer, ui_ext::CONTROL_HEIGHT),
                );
                ui.allocate_ui_with_layout(
                    row_rect.size(),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        self.address_ui(ui, address_outer);
                    },
                );
            });
        });
    }

    pub(super) fn selection_summary(&self) -> String {
        if self.view == super::BrowserView::Constellation {
            return self.constellation.sample_count_label();
        }
        let selection = self
            .location()
            .map(|location| &location.selection)
            .filter(|paths| !paths.is_empty());
        let selected = selection.is_some();
        let entries = self
            .displayed_entries()
            .into_iter()
            .filter(|entry| selection.is_none_or(|paths| paths.contains(&entry.path)));
        let mut folders = 0;
        let mut files = 0;
        let mut bytes = 0_u64;
        for entry in entries {
            if entry.directory {
                folders += 1;
            } else {
                files += 1;
                bytes = bytes.saturating_add(entry.size_bytes);
            }
        }
        let mut parts = Vec::new();
        if folders > 0 {
            parts.push(format!(
                "{folders} {}",
                if folders == 1 { "folder" } else { "folders" }
            ));
        }
        if files > 0 {
            parts.push(format!(
                "{files} {} ({})",
                if files == 1 { "file" } else { "files" },
                super::filesystem::format_size(bytes)
            ));
        }
        if parts.is_empty() {
            if self.is_photo_globe() {
                return String::new();
            }
            return if self.search.applied.is_some() {
                "No matching files"
            } else {
                "Empty folder"
            }
            .into();
        }
        if selected && files == 0 {
            return format!(
                "{folders} {}",
                if folders == 1 { "Folder" } else { "Folders" }
            );
        }
        format!(
            "{}{}",
            if selected { "Selection: " } else { "" },
            parts.join(" | ")
        )
    }

    pub(crate) fn summary_busy_tooltip(&self) -> Option<&'static str> {
        if self.pending.is_some() {
            Some("Opening folder…")
        } else if self.fuse_mounts.busy() || self.mounts.busy() {
            Some("Updating mount…")
        } else if self.edit_busy() || self.transfers.busy() {
            Some("Applying file operation…")
        } else if self.shelf.busy() {
            Some("Updating shelf…")
        } else if self.music.busy() || self.music.copying() || self.preview_copies.busy() {
            Some("Preparing media preview or copy…")
        } else {
            None
        }
    }

    pub(crate) fn summary_status_text(
        &self,
        colors: WorkbenchColors,
    ) -> Option<(String, Color32, Option<String>)> {
        if let Some(error) = &self.music.error {
            return Some((error.clone(), colors.warning, Some(error.clone())));
        }
        if let Some(status) = self.archives.status(self.path()) {
            return Some((
                status.to_string(),
                colors.warning,
                Some("Temporary decompressed snapshot. Changes do not update the archive; save or copy files to an ordinary folder to keep them.".into()),
            ));
        }
        if let Some(clipboard) = &self.transfers.clipboard
            && !self.shelf.open
        {
            let text = format!(
                "{} {} held for {}",
                clipboard.paths.len(),
                if clipboard.paths.len() == 1 {
                    "file"
                } else {
                    "files"
                },
                if clipboard.cut { "moving" } else { "copying" }
            );
            return Some((text.clone(), colors.text_secondary, Some(text)));
        }
        if let Some(directory) = &self.directory
            && directory.skipped > 0
        {
            let text = format!(
                "{} unreadable entries · refresh to retry",
                directory.skipped
            );
            return Some((text.clone(), colors.warning, Some(text)));
        }
        let artifacts = self.transfer_artifact_count();
        if artifacts > 0 {
            let text = format!("{artifacts} staged transfer artifacts");
            return Some((
                text,
                colors.warning,
                Some("Enable hidden files to inspect staged copies or preserved originals.".into()),
            ));
        }
        if let Some(last) = &self.last_status
            && !last.is_error
            && last.is_active(super::STATUS_MIN_DURATION)
        {
            return Some((
                last.text.clone(),
                colors.text_secondary,
                Some(last.text.clone()),
            ));
        }
        None
    }

    fn pending_status_ui(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        show_pending: bool,
        mount_status: Option<&str>,
        show_mount: bool,
    ) {
        if !show_pending && !show_mount {
            return;
        }
        ui.horizontal(|ui| {
            if show_pending && let Some(request) = &self.pending {
                ui.spinner();
                ui.add(
                    egui::Label::new(format!("Opening {}…", display_path(&request.path)))
                        .truncate(),
                );
                if ui
                    .add(
                        clip_ui::buttons::ButtonRole::Secondary
                            .button("Cancel", palette)
                            .small(),
                    )
                    .clicked()
                {
                    self.pending = None;
                    self.address = self.location_label();
                    if self.directory.is_none() {
                        self.set_error("Opening cancelled. Enter another path or retry.");
                    }
                }
            }
            if show_mount && let Some(mount_status) = mount_status {
                ui.spinner();
                ui.add(egui::Label::new(mount_status).truncate());
            }
        });
    }

    fn drive_status_ui(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let Some((message, failed)) = &self.drives.notice else {
            return;
        };
        // Drive submissions belong to the daemon. Retrying navigation cannot
        // retry a failed submission and must never repeat an accepted write.
        let (icon, color) = if *failed {
            (Icon::Alert, colors.warning)
        } else {
            (Icon::Drive, colors.text_secondary)
        };
        let (jobs, dismiss) = status_notice(ui, icon, message, color, "Jobs…", palette);
        if jobs || dismiss {
            self.drives.notice = None;
        }
        if jobs {
            self.drives.open_details();
        }
    }

    fn error_status_ui(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let Some(error) = &self.error else {
            return;
        };
        if self.last_status.as_ref().map(|s| &s.text) != Some(error) {
            self.last_status = Some(super::LastStatus::new(Icon::Alert, error.clone(), true));
        }
        let (retry, dismiss) =
            status_notice(ui, Icon::Alert, error, colors.danger, "Retry", palette);
        if retry {
            self.retry();
        }
        if dismiss {
            self.clear_status();
        }
    }

    fn status_overlay(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let ctx = ui.ctx().clone();
        let pending_visible = clip_ui::ui_ext::debounced_busy(
            &ctx,
            Id::unique("fm_pending_overlay"),
            self.pending.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let mount_status = self
            .fuse_mounts
            .status_text()
            .or_else(|| self.mounts.status_text().map(str::to_owned));
        let mount_visible = clip_ui::ui_ext::debounced_busy(
            &ctx,
            Id::unique("fm_mount_overlay"),
            mount_status.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let edit_visible = clip_ui::ui_ext::debounced_busy(
            &ctx,
            Id::unique("fm_edit_overlay"),
            self.edit_busy(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let transfer_visible = self.transfers.overlay_visible(&ctx);

        if !(pending_visible
            || mount_visible
            || edit_visible
            || self.error.is_some()
            || self.edits.report.is_some()
            || self.drives.notice.is_some()
            || transfer_visible)
        {
            return;
        }

        let max_width = (ctx.content_rect().width() - 24.0).clamp(240.0, 480.0);
        let bottom_offset = -(clip_ui::ui_ext::COMPACT_CONTROL_HEIGHT + 18.0);
        let shadow = ctx
            .style_of(if palette.is_dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            })
            .visuals
            .popup_shadow;
        egui::Area::new(Id::unique("file_manager_status_overlay"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-12.0, bottom_offset))
            .show(&ctx, |ui| {
                egui::Frame::NONE
                    .fill(colors.panel)
                    .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
                    .corner_radius(egui::CornerRadius::from(
                        clip_ui::ui_ext::PANEL_CORNER_RADIUS,
                    ))
                    .shadow(shadow)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_max_width(max_width);
                        // The anchored area remembers its last height. Allow the scroll
                        // viewport to grow when a report opens, then shrink to the content.
                        let height =
                            (ctx.content_rect().height() + bottom_offset - 32.0).clamp(0.0, 160.0);
                        egui::ScrollArea::vertical()
                            .min_scrolled_height(height)
                            .max_height(height)
                            .show(ui, |ui| {
                                self.pending_status_ui(
                                    ui,
                                    palette,
                                    pending_visible,
                                    mount_status.as_deref(),
                                    mount_visible,
                                );
                                self.error_status_ui(ui, colors, palette);
                                self.drive_status_ui(ui, colors, palette);
                                self.edit_status(ui, colors, palette, edit_visible);
                                self.transfers.status(ui, colors, palette);
                            });
                    });
            });
    }

    fn finish_listing(
        &mut self,
        ui: &Ui,
        mut actions: ListActions,
        scroll: f32,
        background: &egui::Response,
    ) {
        if let Some(location) = self.location_mut() {
            location.scroll = scroll;
        }
        let anchor = self.list_anchor();
        if let Some(location) = self.location_mut() {
            location.scroll_anchor = anchor;
        }
        if actions.transfer.is_none() {
            actions.transfer = drop_files(ui, background, self.path());
        }
        if actions.shelf_drop.is_none() {
            actions.shelf_drop = drop_shelf(ui, background, self.path()).or_else(|| {
                (ui.is_enabled()
                    && ui.rect_contains_pointer(background.rect)
                    && ui.input(|input| input.pointer.any_released()))
                .then(|| {
                    egui::DragAndDrop::take_payload::<super::shelf::ShelfDrag>(ui.ctx())
                        .map(|drag| (drag.as_ref().clone(), self.path().into()))
                })
                .flatten()
            });
        }
        self.apply_list_actions(actions);
    }

    fn apply_list_actions(&mut self, actions: ListActions) {
        self.engineering_selection = actions.engineering_selection.or(self.engineering_selection);
        if let Some(path) = &actions.drive_policy {
            self.open_folder_drive_policy(path);
        }
        if actions.selection.is_some() || actions.clear {
            self.type_navigation.clear();
        }
        if let Some((paths, destination, moving)) = actions.transfer {
            self.queue_drag_transfer(paths, destination, moving);
        }
        if let Some((drag, destination)) = actions.shelf_drop {
            self.place_shelf_drag(drag, destination);
        }
        if let Some((path, additive, range)) = actions.selection {
            self.select_with(path, additive, range);
        } else if actions.clear {
            self.clear_selection();
        }
        if actions.open_trash {
            self.open_trash();
        }
        if actions.select_all {
            self.select_all();
        }
        if let Some(action) = actions.files {
            self.selection_action(action);
        }
        if let Some(action) = actions.naming {
            self.begin_naming(action);
        }
        if let Some(path) = actions.inspect {
            self.inspect_file = Some(path.clone());
            self.open_file = Some(path);
        }
        if let Some(path) = actions.open {
            self.document_start = actions
                .open_position
                .map(|position| (path.clone(), position));
            self.open_path(path);
        }
        if let Some(folder) = actions.navigate_folder {
            self.navigate(folder, Navigation::New);
        }
        if let Some((binary_path, writable)) = actions.mount_binary {
            let label = binary_path
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default();
            self.set_status(Icon::Hourglass, format!("Mounting '{label}'…"), false);
            self.fuse_mounts
                .request_mount(binary_path, writable, super::BackgroundJobs::global());
        }
        if let Some(mount_point) = actions.unmount_binary {
            self.set_status(Icon::Hourglass, "Unmounting binary contents…", false);
            self.fuse_mounts
                .request_unmount(mount_point, super::BackgroundJobs::global());
        }
        if let Some(path) = actions.search_similar {
            self.set_view(super::BrowserView::Photos);
            self.set_photo_mode(super::gallery::PhotoMode::Similarity);
            self.sync_similarity_canvas();
            self.similarity_canvas.search_from_photo(&path);
        }

        if let Some(path) = actions.external {
            self.external_file = Some(path);
        }
        if let Some(path) = actions.reveal {
            self.reveal_search_result(path, false);
        }
    }

    fn list_scroll(&mut self, ui: &Ui, row_height: f32) -> egui::ScrollArea {
        let salt = "file_manager_listing";
        let scroll = egui::ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink([false, false]);
        let current = self.location().map_or(0.0, |location| location.scroll);
        let reset_state = std::mem::take(&mut self.restore_scroll);
        let adjust_only = std::mem::take(&mut self.adjust_scroll);
        let mut target = (reset_state || adjust_only).then_some(current);
        let mut force_reset = reset_state;
        if self.reveal_selection {
            if let Some(index) = self.visible.iter().position(|i| {
                self.location()
                    .and_then(|location| location.selected.as_ref())
                    .zip(
                        self.directory
                            .as_ref()
                            .map(|directory| &directory.entries[*i]),
                    )
                    .is_some_and(|(selected, entry)| {
                        selected == &entry.path
                            || (entry.directory && selected.starts_with(&entry.path))
                    })
            }) {
                let offset = {
                    let visual_row = self.row_for_visible(index);
                    let base = self
                        .list_offsets
                        .get(visual_row)
                        .copied()
                        .unwrap_or(index as f32 * row_height);
                    let nested = self
                        .location()
                        .and_then(|location| location.selected.as_ref())
                        .zip(
                            self.directory
                                .as_ref()
                                .map(|directory| &directory.entries[self.visible[index]]),
                        )
                        .map_or(0.0, |(selected, entry)| {
                            self.containers
                                .selection_offset(entry, selected, self.show_hidden)
                        });
                    let row_ref = self.list_rows.get(visual_row);
                    let content_top = base + row_ref.map_or(0.0, |row| row.content_offset());
                    let row_bottom = self
                        .list_offsets
                        .get(visual_row + 1)
                        .copied()
                        .unwrap_or(content_top + row_height);
                    let (top, bottom) = if let Some(row) = row_ref.filter(|row| row.masonry) {
                        let local_idx = index.saturating_sub(row.entries.start);
                        let tile = self.inline_masonry.item_rect(local_idx);
                        (
                            content_top + tile.top() * self.inline_masonry_unit,
                            (content_top + tile.bottom() * self.inline_masonry_unit)
                                .min(row_bottom),
                        )
                    } else {
                        (content_top + nested, row_bottom)
                    };
                    let pinned = if self.grouped_by_type() {
                        GROUP_HEADER_HEIGHT
                    } else {
                        0.0
                    };
                    let height = (ui.available_height() - pinned).max(1.0);
                    // Reveal only the part outside the viewport. A selection
                    // change inside it must not evict and reload visible strips.
                    // Oversized rows align their top instead of oscillating.
                    let lower = (bottom.min(top + height) - height - pinned).max(0.0);
                    current.clamp(lower, (top - pinned).max(lower))
                };
                if offset != current {
                    target = Some(offset);
                    force_reset = true;
                }
            }
            self.reveal_selection = false;
        }
        let Some(target) = target else { return scroll };
        // Retire prior velocity/animation only when navigating or revealing a
        // selection; in-place height adjustments preserve wheel/drag momentum.
        if force_reset {
            let id = ui.make_persistent_id(egui::IdSalt::new(salt));
            egui::scroll_area::State::default().store(ui.ctx(), id);
        }
        let height = self.list_offsets.last().copied().unwrap_or_default();
        scroll.vertical_scroll_offset(target.clamp(0.0, (height - ui.available_height()).max(0.0)))
    }

    // At the very top a sort should reveal the first result, even when a
    // background probe moves the former first item into a different group.
    pub(super) fn sort_anchor(&self) -> Option<ListAnchor> {
        self.location().filter(|location| location.scroll > 0.0)?;
        self.list_anchor()
    }

    pub(super) fn list_anchor(&self) -> Option<ListAnchor> {
        let scroll = self.location()?.scroll;
        if self.list_rows.is_empty() {
            return None;
        }
        let visual_row = self
            .list_offsets
            .partition_point(|offset| *offset <= scroll)
            .saturating_sub(1)
            .min(self.list_rows.len() - 1);
        let row = self.list_rows.get(visual_row)?;
        let directory = self.directory.as_ref()?;
        let content_offset = row.content_offset();
        let height =
            (self.list_offsets.get(visual_row + 1)? - self.list_offsets[visual_row]).max(0.0);
        if row.masonry {
            let content_top = self.list_offsets[visual_row] + content_offset;
            let unit = self.inline_masonry_unit.max(1.0);
            let local_y = (scroll - content_top).max(0.0) / unit;
            let tile = self.inline_masonry.anchor(local_y);
            let primary = row.entries.start + tile.item?;
            let within = if scroll < content_top {
                scroll - self.list_offsets[visual_row]
            } else {
                content_offset + tile.delta * unit
            };
            return Some(ListAnchor {
                paths: vec![directory.entries[*self.visible.get(primary)?].path.clone()],
                fallbacks: self.visible[primary + 1..row.entries.end]
                    .iter()
                    .take(3)
                    .map(|&idx| directory.entries[idx].path.clone())
                    .collect(),
                within,
                content_offset,
                height,
                masonry: true,
            });
        }
        let paths = row
            .entries
            .clone()
            .filter_map(|vis_idx| {
                self.visible
                    .get(vis_idx)
                    .map(|&idx| directory.entries[idx].path.clone())
            })
            .collect::<Vec<_>>();
        if paths.is_empty() {
            return None;
        }
        let fallbacks = self
            .list_rows
            .iter()
            .skip(visual_row + 1)
            .take(8)
            .filter_map(|next| self.visible.get(next.entries.start))
            .map(|&idx| directory.entries[idx].path.clone())
            .collect();
        Some(ListAnchor {
            paths,
            fallbacks,
            within: scroll - self.list_offsets[visual_row],
            content_offset,
            height,
            masonry: false,
        })
    }
    pub(super) fn restore_list_anchor(&mut self, anchor: Option<ListAnchor>) {
        self.restore_list_anchor_with(anchor, false);
    }
    pub(super) fn restore_list_anchor_smooth(&mut self, anchor: Option<ListAnchor>) {
        self.restore_list_anchor_with(anchor, true);
    }
    fn restore_list_anchor_with(&mut self, anchor: Option<ListAnchor>, smooth: bool) {
        let Some(anchor) = anchor else { return };
        let Some(directory) = &self.directory else {
            return;
        };
        let mut matched_primary = true;
        let visible_idx = anchor
            .paths
            .iter()
            .find_map(|path| {
                self.visible
                    .iter()
                    .position(|&index| directory.entries[index].path == *path)
            })
            .or_else(|| {
                matched_primary = false;
                anchor.fallbacks.iter().find_map(|fallback| {
                    self.visible
                        .iter()
                        .position(|&index| directory.entries[index].path == *fallback)
                })
            });
        let Some(visible_idx) = visible_idx else {
            let max_scroll = self.list_offsets.last().copied().unwrap_or(0.0);
            if let Some(location) = self.location_mut()
                && location.scroll > max_scroll
            {
                location.scroll = max_scroll;
                if smooth {
                    self.adjust_scroll = true;
                } else {
                    self.restore_scroll = true;
                }
            }
            return;
        };
        let visual_row = self.row_for_visible(visible_idx);
        if visual_row + 1 >= self.list_offsets.len() {
            return;
        }
        let start = self.list_offsets[visual_row];
        let new_height = (self.list_offsets[visual_row + 1] - start).max(0.0);
        let row = &self.list_rows[visual_row];
        let tile_y = row.masonry.then(|| {
            self.inline_masonry
                .item_offset(visible_idx - row.entries.start)
                * self.inline_masonry_unit
        });
        let within =
            anchor.restored_within(matched_primary, row.content_offset(), tile_y, new_height);
        let offset = start + within;
        if let Some(location) = self.location_mut()
            && location.scroll != offset
        {
            location.scroll = offset;
            if smooth {
                self.adjust_scroll = true;
            } else {
                self.restore_scroll = true;
            }
        }
    }
    fn selected_in_side_by_side_row(&self) -> bool {
        let Some(selected) = self
            .location()
            .and_then(|location| location.selected.as_ref())
        else {
            return false;
        };
        let Some(directory) = &self.directory else {
            return false;
        };
        self.visible
            .iter()
            .position(|&idx| &directory.entries[idx].path == selected)
            .and_then(|vis_idx| self.list_rows.get(self.row_for_visible(vis_idx)))
            .is_some_and(|row| row.side_by_side || row.masonry)
    }
    fn move_side_by_side_selection(&mut self, delta: isize, extend: bool) {
        let Some(selected) = self
            .location()
            .and_then(|location| location.selected.as_ref())
        else {
            return;
        };
        let Some(directory) = &self.directory else {
            return;
        };
        let Some(visible_idx) = self
            .visible
            .iter()
            .position(|&idx| &directory.entries[idx].path == selected)
        else {
            return;
        };
        let visual_row = self.row_for_visible(visible_idx);
        let Some(row) = self.list_rows.get(visual_row) else {
            return;
        };
        if !(row.side_by_side || row.masonry) {
            return;
        }
        let target = visible_idx
            .saturating_add_signed(delta)
            .clamp(row.entries.start, row.entries.end - 1);
        if target == visible_idx {
            return;
        }
        let path = directory.entries[self.visible[target]].path.clone();
        self.select_with(path, false, extend);
        self.reveal_selection = true;
    }
    fn tree_ui(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        ui_ext::section_header(ui, "Folders", palette);
        let rows = self.tree.rows(self.show_hidden);
        let salt = "file_manager_tree";
        let mut scroll = egui::ScrollArea::both()
            .min_scrolled_height(0.0)
            .id_salt(salt)
            .auto_shrink([false, false]);
        if self.tree.reveal
            && let Some(index) = rows
                .iter()
                .position(|row| Some(&row.path) == self.tree.selected.as_ref())
        {
            self.tree.reveal = false;
            let id = ui.make_persistent_id(egui::IdSalt::new(salt));
            let state = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
            let current = state.clamped_offset();
            let spacing = ui.spacing().item_spacing.y;
            let stride = ROW_HEIGHT + spacing;
            let height = ui.available_height();
            let top = index as f32 * stride;
            let max = (rows.len() as f32 * stride - spacing - height).max(0.0);
            let target = current
                .y
                .clamp((top + ROW_HEIGHT - height).max(0.0).min(top), top)
                .min(max);
            if target != state.unclamped_offset().y {
                egui::scroll_area::State::default().store(ui.ctx(), id);
                scroll = scroll.scroll_offset(vec2(current.x, target));
            }
        }
        let mut action = None;
        let focus = ui.interact(ui.available_rect_before_wrap(), tree_id(), Sense::click());
        if focus.clicked() {
            focus.request_focus();
            ui.ctx().request_repaint();
        }
        scroll.show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
            for index in range {
                if let Some(row_action) = self.tree_row(ui, &rows[index], index, colors) {
                    action = Some(row_action);
                }
            }
        });
        match action {
            Some(TreeAction::Toggle(path)) => self.tree.toggle(path),
            Some(TreeAction::Open(path)) => {
                self.tree.selected = Some(path.clone());
                self.navigate(path, Navigation::New);
            }
            Some(TreeAction::Transfer(paths, destination, moving)) => {
                self.queue_drag_transfer(paths, destination, moving)
            }
            Some(TreeAction::ShelfDrop(drag, destination)) => {
                self.place_shelf_drag(drag, destination)
            }
            None => {}
        }
    }
    fn tree_row(
        &mut self,
        ui: &mut Ui,
        row: &super::tree::TreeRow,
        index: usize,
        colors: WorkbenchColors,
    ) -> Option<TreeAction> {
        if ui.is_enabled() {
            self.drop_targets.push((
                Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), ROW_HEIGHT))
                    .intersect(ui.clip_rect()),
                row.path.clone(),
            ));
        }
        let branch = self.tree.branches.get(&row.path);
        let expanded = branch.is_some_and(|branch| branch.expanded);
        let indent = row.depth as f32 * 16.0;
        let (rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width().max(indent + 180.0), ROW_HEIGHT),
            Sense::hover(),
        );
        let arrow_rect = Rect::from_min_size(rect.min + vec2(indent, 0.0), vec2(26.0, ROW_HEIGHT));
        let arrow = ui.interact(
            arrow_rect,
            Id::unique(("file_tree_arrow", index)),
            Sense::click(),
        );
        let body = Rect::from_min_max(pos2(arrow_rect.max.x, rect.min.y), rect.max);
        let response = ui.interact(body, Id::unique(("file_tree_row", index)), Sense::click());
        row_background(
            ui,
            rect,
            row.path == self.path(),
            response.hovered(),
            colors,
        );
        if self.tree.selected.as_ref() == Some(&row.path)
            && ui.memory(|memory| memory.has_focus(tree_id()))
        {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                3.0,
                egui::Stroke::new(1.0_f32, colors.focus),
                egui::StrokeKind::Middle,
            );
        }
        (if expanded {
            Icon::ArrowDown
        } else {
            Icon::ArrowRight
        })
        .paint(
            ui.painter(),
            arrow_rect.shrink2(vec2(5.0, 6.0)),
            colors.text_secondary,
        );
        Icon::Folder.paint(
            ui.painter(),
            Rect::from_min_size(body.min + vec2(0.0, 5.0), vec2(18.0, 18.0)),
            colors.text_secondary,
        );
        let label = if row.home {
            "Home".into()
        } else if row.path.parent().is_none() {
            "Filesystem /".into()
        } else {
            display_path(std::path::Path::new(
                row.path.file_name().unwrap_or_default(),
            ))
        };
        paint_text(
            ui,
            body,
            24.0,
            body.width() - 24.0,
            &label,
            colors.text_primary,
        );
        if let Some(branch) = branch {
            let detail =
                branch
                    .error
                    .as_deref()
                    .unwrap_or(if expanded && branch.directory.is_none() {
                        "Loading folder…"
                    } else {
                        ""
                    });
            if !popup_open(ui.ctx()) {
                let tooltip = if detail.is_empty() {
                    display_path(&row.path)
                } else {
                    format!("{}\n{detail}", display_path(&row.path))
                };
                response.clone().on_hover_text(tooltip);
            }
            if branch.error.is_some() {
                Icon::Alert.paint(
                    ui.painter(),
                    Rect::from_min_size(rect.max - vec2(20.0, 23.0), vec2(16.0, 16.0)),
                    colors.danger,
                );
            }
        }
        if let Some((paths, destination, moving)) = drop_files(ui, &response, &row.path) {
            return Some(TreeAction::Transfer(paths, destination, moving));
        }
        if let Some((drag, destination)) = drop_shelf(ui, &response, &row.path) {
            return Some(TreeAction::ShelfDrop(drag, destination));
        }
        if arrow.clicked() {
            return Some(TreeAction::Toggle(row.path.clone()));
        }
        if response.clicked() || response.double_clicked() {
            ui.memory_mut(|memory| memory.request_focus(tree_id()));
            ui.ctx().request_repaint();
            return Some(TreeAction::Open(row.path.clone()));
        }
        None
    }
}

fn status_notice(
    ui: &mut Ui,
    icon: Icon,
    text: &str,
    color: Color32,
    action: &str,
    palette: &AppPalette,
) -> (bool, bool) {
    ui.horizontal_top(|ui| {
        icon.ui(ui, clip_ui::ui_ext::CONTROL_ICON_SIZE, color);
        // Reserve controls before wrapping. Each message line stays to the right
        // of the icon, and long paths cannot push the actions out of view.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::TOP), |ui| {
            let button = |label| {
                clip_ui::buttons::ButtonRole::Secondary
                    .button(label, palette)
                    .small()
            };
            let dismiss = ui.add(button("Dismiss")).clicked();
            let result = (ui.add(button(action)).clicked(), dismiss);
            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
            });
            result
        })
        .inner
    })
    .inner
}

fn nav_button(ui: &mut Ui, icon: Icon, tooltip: &str, enabled: bool, palette: &AppPalette) -> bool {
    ui.add_enabled(
        enabled,
        ui_ext::icon_button(
            icon,
            ui_ext::CONTROL_ICON_SIZE,
            WorkbenchColors::from_palette(palette).panel,
            None,
            palette,
        ),
    )
    .on_hover_text(tooltip)
    .clicked()
}

pub(super) fn entry_icon(entry: &super::filesystem::Entry) -> Icon {
    if matches!(
        entry.catalog_status,
        Some(little_clip_core::catalog_metadata::CatalogEntryStatus::MetadataOnly(_))
    ) {
        Icon::Info
    } else if entry.directory {
        Icon::Folder
    } else if entry.is_brush() {
        Icon::Brush
    } else if entry.is_spreadsheet() {
        Icon::Spreadsheet
    } else if entry.is_eda() {
        Icon::Layers
    } else if super::container_preview::inventory::archive(&entry.path) {
        Icon::FolderZip
    } else if entry.is_audio() {
        Icon::Audio
    } else if entry.is_video() {
        Icon::Film
    } else {
        Icon::Text
    }
}

fn current_selection(
    history: &[super::Location],
    index: Option<usize>,
) -> Option<&std::collections::BTreeSet<PathBuf>> {
    index
        .and_then(|index| history.get(index))
        .map(|location| &location.selection)
}

fn file_row_response(
    ui: &mut Ui,
    rect: Rect,
    entry: &super::filesystem::Entry,
    selected: bool,
    colors: WorkbenchColors,
) -> egui::Response {
    // Menus retain this path's identity when notices or preceding previews change.
    ui.advance_cursor_after_rect(rect);
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("file_row", &entry.path)),
        Sense::click_and_drag(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::ListItem,
            response.enabled(),
            selected,
            &entry.name,
        )
    });
    row_background(ui, rect, selected, response.hovered(), colors);
    response
}

fn row_background(ui: &Ui, rect: Rect, selected: bool, hovered: bool, colors: WorkbenchColors) {
    if selected || hovered {
        ui.painter().rect_filled(
            rect,
            3.0,
            if selected {
                colors.accent.gamma_multiply(0.2)
            } else {
                colors.raised
            },
        );
    }
}

/// Fits a scene thumbnail into its box, with the shared model icon as fallback.
pub(super) fn model_thumbnail(
    ui: &Ui,
    rect: Rect,
    texture: Option<&egui::TextureHandle>,
    colors: WorkbenchColors,
) {
    ui.painter().rect_filled(rect, 3.0, colors.recessed);
    if let Some(texture) = texture {
        let size = texture.resolution_vec2();
        let scale = (rect.width() / size.x).min(rect.height() / size.y);
        ui.painter().image(
            texture.id(),
            Rect::from_center_size(rect.center(), size * scale),
            Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        Icon::Model3d.paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), vec2(32.0, 32.0)),
            colors.text_secondary,
        );
    }
}

pub(super) use clip_ui::ui_ext::{popup_open, preview_hovered};

/// Brush and material libraries share the row header, icon gutter and status area.
pub(super) fn library_strip(
    ui: &Ui,
    row: Rect,
    entry: &super::filesystem::Entry,
    columns: Option<ListColumns>,
    icon: Icon,
    summary: String,
    colors: WorkbenchColors,
) -> Rect {
    media_header(
        ui,
        Rect::from_min_size(row.min + vec2(6.0, 0.0), vec2(row.width() - 12.0, 24.0)),
        entry,
        Some(summary),
        columns,
        colors,
    );
    strip_body(ui, row, icon, colors)
}

pub(super) fn strip_notice(ui: &Ui, body: Rect, message: &str, colors: WorkbenchColors) {
    ui.painter_at(body).text(
        body.left_center(),
        egui::Align2::LEFT_CENTER,
        message,
        FontId::proportional(13.0),
        colors.text_secondary,
    );
}

/// Paints a file-type icon and reserves the shared strip area beside it.
pub(super) fn strip_body(ui: &Ui, row: Rect, icon: Icon, colors: WorkbenchColors) -> Rect {
    let thumbnail = Rect::from_min_size(row.min + vec2(6.0, 32.0), vec2(64.0, 66.0));
    let symbol = thumbnail.shrink(18.0).intersect(row);
    if symbol.is_positive() {
        icon.paint(ui.painter(), symbol, colors.text_secondary);
    }
    Rect::from_min_max(
        pos2(thumbnail.right() + 8.0, thumbnail.top()),
        row.max - vec2(6.0, 10.0),
    )
}

/// Keep the thumbnail column aligned even when the name or details wrap.
/// Panoramas lose height, portraits lose width, and narrow rows keep the image.
pub(super) fn split_image_strip(body: Rect) -> (Rect, Rect) {
    let width = (body.height() * 16. / 9.).min(body.width());
    let (thumb, mut detail) = body.split_left_right_at_x(body.left() + width);
    detail.min.x = (detail.min.x + 8.).min(detail.max.x);
    (thumb, detail)
}

pub(super) fn fitted_preview_size(
    bounds: egui::Vec2,
    source: egui::Vec2,
    upscale: bool,
) -> Option<egui::Vec2> {
    if !bounds.is_finite()
        || !source.is_finite()
        || bounds.min_elem() <= 0.0
        || source.min_elem() <= 0.0
    {
        return None;
    }
    let scale = (bounds.x / source.x).min(bounds.y / source.y);
    let size = source * if upscale { scale } else { scale.min(1.0) };
    (size.is_finite() && size.min_elem() > 0.0).then_some(size)
}

/// Lays out numbered strip items and paints omitted middle items consistently.
pub(super) fn strip_cells(
    ui: &Ui,
    strip: Rect,
    slots: Vec<Option<usize>>,
    width: f32,
    colors: WorkbenchColors,
) -> Vec<(usize, Rect)> {
    if !strip.is_positive() || !width.is_finite() || width <= 0.0 {
        return Vec::new();
    }
    slots
        .into_iter()
        .enumerate()
        .filter_map(|(position, ordinal)| {
            let cell = Rect::from_min_size(
                strip.min + vec2(position as f32 * width, 0.0),
                vec2(width, strip.height()),
            );
            match ordinal {
                Some(ordinal) => Some((ordinal, cell)),
                None => {
                    ui.painter().text(
                        cell.center(),
                        egui::Align2::CENTER_CENTER,
                        "…",
                        FontId::proportional(20.0),
                        colors.text_secondary,
                    );
                    None
                }
            }
        })
        .collect()
}

/// Absolute table positions shared by the header and every mixed List row.
#[derive(Clone, Copy)]
pub(super) struct ListColumns {
    canvas: bool,
    left: f32,
    size: f32,
    modified: f32,
    right: f32,
    extra: Option<f32>,
    extra_count: usize,
    metadata: Option<MetadataColumns>,
}

#[derive(Clone, Copy)]
struct MetadataColumns {
    left: f32,
    width_per_unit: f32,
    fields: [super::metadata::Field; super::sorting::Category::MAX_FIELDS],
    first: usize,
    end: usize,
    total: usize,
}

impl MetadataColumns {
    // Keep whole fields together. A field anchor survives width changes as well
    // as empty columns disappearing when the last record finishes loading.
    fn fit(
        family: super::sorting::Category,
        metadata: &super::metadata::Metadata,
        left: f32,
        right: f32,
    ) -> Option<Self> {
        use super::metadata::Field;
        let mut fields = [Field::Filename; super::sorting::Category::MAX_FIELDS];
        let mut total = 0;
        for field in metadata.visible_fields(family) {
            fields[total] = field;
            total += 1;
        }
        let available = right - left;
        if total == 0 || available <= 120.0 {
            return None;
        }
        let index_of = |&field: &Field| fields[..total].iter().position(|f| *f == field);
        let anchor = metadata
            .column_focus
            .get(&family)
            .and_then(index_of)
            .or_else(|| {
                metadata
                    .sort(family)
                    .and_then(|(field, _)| index_of(&field))
            })
            .unwrap_or(0);
        let reserved = (available * 0.25).clamp(132.0, 250.0);
        let budget = (available - reserved).max(available * 0.40);
        let mut first = 0;
        let mut end = 0;
        let mut width = 0.0;
        for (i, field) in fields[..total].iter().enumerate() {
            if i != first && width + field.width() > budget {
                if i > anchor {
                    break;
                }
                first = i;
                width = 0.0;
            }
            width += field.width();
            end += 1;
        }
        let used = if first == 0 && end == total {
            budget.min(width * 1.5)
        } else {
            budget
        };
        Some(Self {
            left: right - used,
            width_per_unit: used / width,
            fields,
            first,
            end,
            total,
        })
    }
}

impl ListColumns {
    pub(super) fn new(header: Rect) -> Self {
        let (size, modified) = if header.width() < 950.0 {
            (92.0, 136.0)
        } else {
            (120.0, 155.0)
        };
        let name_width = (header.width() - size - modified).max(header.width() * 0.4);
        Self {
            canvas: false,
            left: header.left(),
            size: header.left() + name_width,
            modified: header.left() + name_width + size,
            right: header.right(),
            extra: None,
            extra_count: 0,
            metadata: None,
        }
    }
    pub(super) fn canvas(rect: Rect) -> Self {
        Self {
            canvas: true,
            ..Self::new(rect)
        }
    }
    pub(super) fn with_extra(mut self) -> Self {
        self.extra = Some(self.size - 145.0);
        self.extra_count = 1;
        self
    }
    pub(super) fn with_extras(mut self, count: usize) -> Self {
        if count > 0 {
            self.extra = Some(self.size - count as f32 * 145.0);
        }
        self.extra_count = count;
        self
    }
    pub(super) fn for_family(
        mut self,
        family: Option<super::sorting::Category>,
        metadata: &super::metadata::Metadata,
    ) -> Self {
        self.metadata = family.and_then(|f| {
            MetadataColumns::fit(f, metadata, self.left, self.extra.unwrap_or(self.size))
        });
        self
    }
    pub(super) fn metadata_fields(&self) -> &[super::metadata::Field] {
        self.metadata
            .as_ref()
            .map_or(&[], |meta| &meta.fields[meta.first..meta.end])
    }
    pub(super) fn metadata_cell(&self, row: Rect, index: usize) -> Option<Rect> {
        let meta = self.metadata.as_ref()?;
        let fields = self.metadata_fields();
        let field = fields.get(index)?;
        let x = fields[..index].iter().map(|f| f.width()).sum::<f32>();
        let left = meta.left + x * meta.width_per_unit;
        let right =
            (left + field.width() * meta.width_per_unit).min(self.extra.unwrap_or(self.size));
        Some(Rect::from_min_max(
            pos2(left, row.top()),
            pos2(right, row.top() + ROW_HEIGHT),
        ))
    }
    fn name_end(self) -> f32 {
        self.metadata
            .map_or_else(|| self.extra.unwrap_or(self.size), |range| range.left)
    }
    pub(super) fn extra_cell(self, row: Rect) -> Option<Rect> {
        self.extra_cell_at(row, 0)
    }
    pub(super) fn extra_cell_at(self, row: Rect, index: usize) -> Option<Rect> {
        if index >= self.extra_count {
            return None;
        }
        let left = self.extra? + index as f32 * 145.0;
        Some(Rect::from_min_max(
            pos2(left, row.top()),
            pos2(left + 145.0, row.top() + ROW_HEIGHT),
        ))
    }

    fn paint(&self, ui: &Ui, row: Rect, size: &str, modified: &str, color: Color32) {
        paint_text(
            ui,
            row,
            self.size - row.left() + 5.0,
            self.modified - self.size - 10.0,
            size,
            color,
        );
        paint_text(
            ui,
            row,
            self.modified - row.left() + 5.0,
            self.right - self.modified - 10.0,
            modified,
            color,
        );
    }

    fn sort_header(
        &self,
        ui: &mut Ui,
        header: Rect,
        sort: Option<super::sorting::Sort>,
        colors: WorkbenchColors,
        show_type: bool,
    ) -> Option<super::sorting::Column> {
        use super::sorting::Column;
        let mut clicked = None;
        for (column, label, left, right) in [
            (
                Column::Type,
                "Type",
                header.left() + 8.0,
                header.left() + 64.0,
            ),
            (
                Column::Name,
                "Name",
                header.left() + if show_type { 64.0 } else { 8.0 },
                self.name_end(),
            ),
            (Column::Size, "Size", self.size, self.modified),
            (Column::Modified, "Modified", self.modified, self.right),
        ]
        .into_iter()
        .filter(|(column, ..)| show_type || *column != Column::Type)
        {
            let cell = Rect::from_min_max(pos2(left, header.top()), pos2(right, header.bottom()));
            let active = sort
                .filter(|sort| sort.column == column)
                .map(|sort| sort.descending);
            let response = sort_heading(
                ui,
                cell,
                ui.make_persistent_id(("files_sort", column)),
                label,
                active,
                true,
                colors,
            )
            .on_hover_text(format!("Sort by {label}. Click again to reverse."));
            if response.clicked() {
                clicked = Some(column);
            }
        }
        clicked
    }
}

/// Shared fixed-rectangle sort header; text clipping never grows the table layout.
pub(super) fn sort_heading(
    ui: &mut Ui,
    cell: Rect,
    id: Id,
    label: &str,
    active: Option<bool>,
    sortable: bool,
    colors: WorkbenchColors,
) -> egui::Response {
    let sense = if sortable {
        // Keep a header click from dragging the surrounding scroll area.
        Sense::click_and_drag()
    } else {
        Sense::hover()
    };
    let mut response = ui.interact(cell, id, sense);
    if sortable {
        response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), label)
        });
        if response.hovered() {
            ui.painter().rect_filled(cell, 0.0, colors.recessed);
        }
    }
    let color = if active.is_some() {
        colors.accent
    } else if sortable {
        colors.text_primary
    } else {
        colors.text_secondary
    };
    let icon_space = if active.is_some() || sortable {
        22.0
    } else {
        5.0
    };
    let text = paint_text(ui, cell, 5.0, cell.width() - icon_space, label, color);
    let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
    let center = pos2(
        (text.right() + 11.0).min(cell.right() - 10.0),
        cell.center().y,
    );
    if let Some(descending) = active {
        let icon = if descending {
            Icon::ArrowDown
        } else {
            Icon::ArrowUp
        };
        icon.paint(
            &painter,
            Rect::from_center_size(center, vec2(13.0, 13.0)),
            color,
        );
    } else if sortable {
        for (icon, y) in [(Icon::ArrowUp, -4.0), (Icon::ArrowDown, 4.0)] {
            icon.paint(
                &painter,
                Rect::from_center_size(center + vec2(0.0, y), vec2(8.0, 8.0)),
                colors.text_muted,
            );
        }
    }
    response
}

pub(super) fn media_header(
    ui: &Ui,
    mut header: Rect,
    entry: &super::filesystem::Entry,
    details: Option<String>,
    columns: Option<ListColumns>,
    colors: WorkbenchColors,
) {
    if !header.is_positive() {
        return;
    }
    if let Some(columns) = columns {
        columns.paint(
            ui,
            header,
            &entry.size,
            &entry.modified,
            colors.text_secondary,
        );
        header.max.x = (columns.name_end() - 8.0).max(header.left());
    }
    // Optional summaries yield to the filename, including in narrow typed
    // columns. Match paint_text's font and retain a small glyph-edge margin.
    let filename_width = ui
        .painter()
        .layout_no_wrap(
            entry.name.clone(),
            FontId::proportional(14.0),
            colors.text_primary,
        )
        .size()
        .x
        .ceil()
        + 2.0;
    let details_budget = (header.width() - filename_width - 12.0).max(0.0);
    let details_width = details.as_ref().map_or(0.0, |details| {
        let width = ui
            .painter()
            .layout_no_wrap(
                details.clone(),
                FontId::proportional(14.0),
                colors.text_secondary,
            )
            .size()
            .x;
        if width <= details_budget { width } else { 0.0 }
    });
    let gap = if details_width > 0.0 { 12.0 } else { 0.0 };
    let name_width = (header.width() - details_width - gap).max(0.0);
    paint_text(
        ui,
        header,
        0.0,
        name_width,
        &entry.name,
        colors.text_primary,
    );
    if let Some(details) = details.as_ref().filter(|_| details_width > 0.0) {
        paint_text(
            ui,
            header,
            header.width() - details_width,
            details_width,
            details,
            colors.text_secondary,
        );
    }
    if !popup_open(ui.ctx()) {
        ui.interact(
            header,
            Id::unique(("media_metadata", &entry.path)),
            Sense::hover(),
        )
        .on_hover_text(details.map_or_else(
            || entry.name.clone(),
            |details| format!("{}\n{}", entry.name, details),
        ));
    }
}

pub(super) fn paint_text(
    ui: &Ui,
    rect: Rect,
    x: f32,
    width: f32,
    text: &str,
    color: Color32,
) -> Rect {
    let clip = Rect::from_min_max(
        rect.min + vec2(x, 0.0),
        pos2(rect.min.x + x + width.max(0.0), rect.max.y),
    );
    ui.painter()
        .with_clip_rect(clip.intersect(ui.clip_rect()))
        .text(
            pos2(clip.min.x, rect.center().y),
            egui::Align2::LEFT_CENTER,
            text,
            FontId::proportional(14.0),
            color,
        )
        .intersect(clip)
}

fn file_row(
    ui: &mut Ui,
    rect: Rect,
    entry: &super::filesystem::Entry,
    selected: bool,
    columns: ListColumns,
    count: Option<String>,
    colors: WorkbenchColors,
) -> egui::Response {
    let response = file_row_response(ui, rect, entry, selected, colors);
    let response = if rect.height() <= ROW_HEIGHT && !popup_open(ui.ctx()) {
        response.on_hover_text(format!(
            "{}{}{}",
            display_path(&entry.path),
            entry
                .catalog_status
                .map(|status| format!("\n{}: {}", status.label(), status.explanation()))
                .unwrap_or_default(),
            entry
                .warning
                .as_ref()
                .map(|warning| format!("\nMetadata unavailable: {warning}"))
                .unwrap_or_default()
        ))
    } else {
        response
    };
    let rect = Rect::from_min_size(rect.min, vec2(rect.width(), ROW_HEIGHT));
    let name_width = columns.name_end() - rect.left();
    let count = count.filter(|_| name_width >= 260.0);
    let icon = if entry.symlink {
        Icon::Link
    } else if entry.directory {
        Icon::Folder
    } else {
        Icon::Text
    };
    if entry.directory {
        icon.paint(
            ui.painter(),
            Rect::from_min_size(rect.min + vec2(6.0, 5.0), vec2(18.0, 18.0)),
            colors.text_secondary,
        );
    }
    paint_text(
        ui,
        rect,
        32.0,
        name_width - 38.0 - if count.is_some() { 108.0 } else { 0.0 },
        &entry.name,
        colors.text_primary,
    );
    if let Some(count) = count {
        paint_text(
            ui,
            rect,
            name_width - 112.0,
            104.0,
            &count,
            colors.text_secondary,
        );
    }
    columns.paint(
        ui,
        rect,
        &entry.size,
        &entry.modified,
        colors.text_secondary,
    );
    response
}

enum TreeAction {
    Toggle(std::path::PathBuf),
    Open(std::path::PathBuf),
    Transfer(super::transfers::FileDrag, PathBuf, bool),
    ShelfDrop(super::shelf::ShelfDrag, PathBuf),
}

// Collect row events before mutating browser state, so virtual rendering borrows
// the directory only once and all selection decisions use the same snapshot.
#[derive(Default)]
struct ListActions {
    additive: bool,
    selection: Option<(PathBuf, bool, bool)>,
    open: Option<PathBuf>,
    open_position: Option<super::DocumentPosition>,
    navigate_folder: Option<PathBuf>,
    reveal: Option<PathBuf>,
    external: Option<PathBuf>,
    search_results: bool,
    context: super::search::PreviewContext,
    metadata_only: bool,
    copy_only: bool,
    inspect: Option<PathBuf>,
    naming: Option<super::edits::NamingAction>,
    files: Option<super::transfers::ui::SelectionAction>,
    select_all: bool,
    open_trash: bool,
    clear: bool,
    transfer: Option<(super::transfers::FileDrag, PathBuf, bool)>,
    shelf_drop: Option<(super::shelf::ShelfDrag, PathBuf)>,
    mount_binary: Option<(PathBuf, bool)>,
    unmount_binary: Option<PathBuf>,
    search_similar: Option<PathBuf>,
    can_compare: bool,
    engineering_selection: Option<super::EngineeringAction>,
    analyze_selection: bool,
    drive_policy: Option<PathBuf>,
    drive_roots: std::sync::Arc<[PathBuf]>,
}

impl ListActions {
    fn for_browser(browser: &FileManager) -> Self {
        Self {
            analyze_selection: browser.can_analyze_selection(),
            drive_roots: browser.drives.mount_roots.clone(),
            search_results: browser.search.has_result_sources(),
            metadata_only: browser.search.has_offline_results(),
            context: browser.search_preview_context(),
            copy_only: browser.archive_context().is_some(),
            can_compare: browser.comparable_selection().is_some(),
            ..Self::default()
        }
    }

    fn background(&mut self, ui: &mut Ui, can_edit: bool, selected: bool) -> egui::Response {
        let focus = ui.interact(ui.available_rect_before_wrap(), list_id(), Sense::click());
        // Enter returning focus from a text field is not a background click.
        if focus.clicked_by(egui::PointerButton::Primary) {
            focus.request_focus();
            ui.ctx().request_repaint();
            self.clear = true;
        }
        focus.context_menu(|ui| {
            self.naming = super::edit_ui::naming_buttons(ui, can_edit, None);
            self.files = super::transfers::ui::selection_buttons(
                ui,
                selected,
                can_edit,
                can_edit,
                self.can_compare,
            );
            self.select_all = ui.button("Select all").clicked();
            self.open_trash = ui.button("Open Trash…").clicked();
            if self.naming.is_some() || self.files.is_some() || self.select_all || self.open_trash {
                ui.close();
            }
        });
        focus
    }

    fn drag(
        &mut self,
        response: &egui::Response,
        path: &PathBuf,
        selected: Option<&std::collections::BTreeSet<PathBuf>>,
    ) {
        if self.metadata_only || !response.drag_started_by(egui::PointerButton::Primary) {
            return;
        }
        let marked = selected.is_some_and(|paths| paths.contains(path));
        let paths = if marked {
            selected
                .map(|paths| paths.iter().cloned().collect())
                .unwrap_or_default()
        } else {
            vec![path.clone()]
        };
        response.dnd_set_drag_payload(super::transfers::FileDrag {
            paths,
            copy_only: self.copy_only,
            context: self.context.clone(),
        });
        if !marked {
            self.selection = Some((path.clone(), false, false));
        }
    }

    // Selection and focus share the same input policy across lists and photo tiles.
    fn row_selection(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        entry: &super::filesystem::Entry,
        selected: Option<&std::collections::BTreeSet<PathBuf>>,
    ) -> bool {
        let marked = selected.is_some_and(|paths| paths.contains(&entry.path));
        self.drag(response, &entry.path, selected);
        if response.clicked() || response.double_clicked() {
            let modifiers = ui.input(|input| input.modifiers);
            self.selection = Some((
                entry.path.clone(),
                self.additive || modifiers.ctrl || modifiers.command,
                modifiers.shift,
            ));
            ui.memory_mut(|memory| memory.request_focus(list_id()));
            ui.ctx().request_repaint();
        }
        if response.secondary_clicked() && !marked {
            self.selection = Some((entry.path.clone(), false, false));
            ui.memory_mut(|memory| memory.request_focus(list_id()));
        }
        marked
    }

    fn row(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        entry: &super::filesystem::Entry,
        selected: Option<&std::collections::BTreeSet<PathBuf>>,
        can_edit: bool,
        selection_count: usize,
    ) {
        let marked = self.row_selection(ui, response, entry, selected);
        if entry.directory {
            if let Some(transfer) = drop_files(ui, response, &entry.path) {
                self.transfer = Some(transfer);
            }
            if let Some(shelf_drop) = drop_shelf(ui, response, &entry.path) {
                self.shelf_drop = Some(shelf_drop);
            }
        }
        let rename = (!marked || selection_count == 1).then_some(entry.path.as_path());
        self.row_context_menu(
            response,
            entry,
            can_edit,
            rename,
            marked && self.can_compare,
            marked.then_some(selection_count),
        );
        self.row_activation(ui, response, entry);
    }

    fn unavailable_row(
        &mut self,
        ui: &mut Ui,
        response: &egui::Response,
        entry: &super::filesystem::Entry,
        selected: Option<&std::collections::BTreeSet<PathBuf>>,
    ) {
        self.row_selection(ui, response, entry, selected);
        response.context_menu(|ui| {
            ui.label(
                "Unavailable last-known result. Reconnect and refresh before using this file.",
            );
        });
        if response.double_clicked() {
            self.open = Some(entry.path.clone());
        }
    }

    fn video_audio_menu(&mut self, ui: &mut Ui, entry: &super::filesystem::Entry) {
        if !entry.directory
            && entry.system.is_none()
            && little_clip_core::animation::is_video_path(&entry.path)
            && ui.button("Edit Audio Track").clicked()
        {
            self.open = Some(entry.path.clone());
            self.open_position = Some(super::DocumentPosition::VideoAudioTrack);
            ui.close();
        }
    }

    fn raw_iq_menu(&mut self, ui: &mut Ui, entry: &super::filesystem::Entry) {
        // Recording suffixes already open the I/Q viewer. Arbitrary binary
        // files still need a deliberate choice before interpreting samples.
        let candidate = entry
            .path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("bin"));
        if entry.regular_file && candidate && ui.button("Open as raw I/Q").clicked() {
            self.open = Some(entry.path.clone());
            self.open_position = Some(super::DocumentPosition::RawIq {
                revision: entry.revision,
            });
            ui.close();
        }
    }

    fn comparison_menu(
        &mut self,
        ui: &mut Ui,
        entry: &super::filesystem::Entry,
        count: usize,
        has_visual_comparison: bool,
    ) {
        use super::EngineeringAction;
        if !entry.regular_file || self.search_results || self.copy_only {
            return;
        }
        let may_compare = !has_visual_comparison
            && (2..=super::engineering_compare::MAX_SOURCES).contains(&count);
        for (available, label, action) in [
            (
                self.analyze_selection,
                "Analyze recordings",
                EngineeringAction::Analyze,
            ),
            (
                may_compare,
                "Compare selected files",
                EngineeringAction::Compare,
            ),
        ] {
            if available && ui.button(label).clicked() {
                self.engineering_selection = Some(action);
                ui.close();
                break;
            }
        }
    }

    fn row_context_menu(
        &mut self,
        response: &egui::Response,
        entry: &super::filesystem::Entry,
        can_edit: bool,
        rename: Option<&std::path::Path>,
        can_compare: bool,
        marked_selection: Option<usize>,
    ) {
        response.context_menu(|ui| {
            if let Some(path) = inspection_button(ui, entry) {
                self.inspect = Some(path);
                ui.close();
            }

            if ui
                .button(if entry.directory {
                    "Open folder"
                } else {
                    "Open in Files"
                })
                .clicked()
            {
                self.open = Some(entry.path.clone());
                ui.close();
            }
            if self.search_results && ui.button("Reveal in folder").clicked() {
                self.reveal = Some(entry.path.clone());
                ui.close();
            }
            if !entry.directory && entry.system.is_none() && ui.button("Open externally").clicked()
            {
                self.external = Some(entry.path.clone());
                ui.close();
            }

            if entry.directory
                && self
                    .drive_roots
                    .iter()
                    .any(|root| entry.path.starts_with(root))
                && ui.button("Catalog / indexing policy…").clicked()
            {
                self.drive_policy = Some(entry.path.clone());
                ui.close();
            }
            self.video_audio_menu(ui, entry);
            self.raw_iq_menu(ui, entry);

            if let Some(count) = marked_selection {
                self.comparison_menu(ui, entry, count, can_compare);
            }

            if entry.is_photo() && ui.button("Find similar photos in canvas").clicked() {
                self.search_similar = Some(entry.path.clone());
                ui.close();
            }

            let mounts = super::fuse_binwalk::cached_mount_table();
            if super::fuse_binwalk::is_mountable_binary(entry) {
                let mount_point = super::fuse_binwalk::mount_point_for_binary(&entry.path);
                let shift = ui.input(|i| i.modifiers.shift);
                if let Some(mode) = mounts.status(&mount_point) {
                    if ui.button("Open mounted binary contents").clicked() {
                        self.navigate_folder = Some(mount_point.clone());
                        ui.close();
                    }
                    if shift
                        && mode == super::fuse_binwalk::MountMode::ReadOnly
                        && ui
                            .button(super::fuse_binwalk::remount_writable_menu_label())
                            .clicked()
                    {
                        self.mount_binary = Some((entry.path.clone(), true));
                        ui.close();
                    }
                    if ui.button("Unmount binary contents").clicked() {
                        self.unmount_binary = Some(mount_point);
                        ui.close();
                    }
                } else {
                    let label = super::fuse_binwalk::mount_menu_label(shift);
                    if ui.button(label).clicked() {
                        self.mount_binary = Some((entry.path.clone(), shift));
                        ui.close();
                    }
                }
            }
            if let Some(mount_root) = mounts.enclosing_mount_point(&entry.path)
                && ui.button("Unmount binary contents").clicked()
            {
                self.unmount_binary = Some(mount_root);
                ui.close();
            }
            ui.separator();
            self.naming =
                super::edit_ui::naming_buttons(ui, can_edit && entry.system.is_none(), rename);
            self.files = super::transfers::ui::selection_buttons(
                ui,
                true,
                can_edit,
                can_edit && entry.system.is_none(),
                can_compare,
            );
            if self.naming.is_some() || self.files.is_some() {
                ui.close();
            }
        });
    }

    fn row_activation(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        entry: &super::filesystem::Entry,
    ) {
        let modifiers = ui.input(|input| input.modifiers);
        if self.additive || modifiers.ctrl || modifiers.command || modifiers.shift {
            return;
        }
        let icon = Rect::from_min_size(
            response.rect.min + vec2(6.0, 32.0),
            vec2(response.rect.height() - 42.0, response.rect.height() - 42.0),
        );
        let inspect_icon = entry.system.is_some()
            && ui
                .ctx()
                .pointer_interact_pos()
                .is_some_and(|point| icon.intersect(ui.clip_rect()).contains(point));
        if (response.clicked() || response.double_clicked()) && inspect_icon {
            self.inspect = Some(entry.path.clone());
        } else if response.double_clicked() {
            self.open = Some(entry.path.clone());
        }
    }
}

/// Offers the appropriate explicit metadata inspection without changing normal opening.
fn inspection_button(ui: &mut Ui, entry: &super::filesystem::Entry) -> Option<PathBuf> {
    let label = match (entry.system.is_some(), entry.regular_file) {
        (true, _) => "Inspect system object",
        (false, true) => "Inspect loop associations",
        _ => return None,
    };
    ui.add(egui::Button::new(label).wrap_mode(egui::TextWrapMode::Extend))
        .clicked()
        .then(|| entry.path.clone())
}

pub(super) use clip_ui::ui_ext::focus_text;

fn drop_files(
    ui: &Ui,
    response: &egui::Response,
    destination: &std::path::Path,
) -> Option<(super::transfers::FileDrag, PathBuf, bool)> {
    if !ui.is_enabled()
        || !egui::DragAndDrop::has_payload_of_type::<super::transfers::FileDrag>(ui.ctx())
    {
        return None;
    }
    response
        .dnd_release_payload::<super::transfers::FileDrag>()
        .map(|drag| {
            (
                drag.as_ref().clone(),
                destination.into(),
                !drag.copy_only && !ui.input(|i| i.modifiers.ctrl),
            )
        })
}

fn drop_shelf(
    ui: &Ui,
    response: &egui::Response,
    destination: &std::path::Path,
) -> Option<(super::shelf::ShelfDrag, PathBuf)> {
    if !ui.is_enabled()
        || !egui::DragAndDrop::has_payload_of_type::<super::shelf::ShelfDrag>(ui.ctx())
    {
        return None;
    }
    response
        .dnd_release_payload::<super::shelf::ShelfDrag>()
        .map(|drag| (drag.as_ref().clone(), destination.into()))
}

impl FileManager {
    pub(super) fn place_shelf_drag(&mut self, drag: super::shelf::ShelfDrag, destination: PathBuf) {
        if self.directory.is_none() {
            return;
        }
        if self.archives.context(&destination).is_some() {
            self.set_error(
                "Archive snapshots are read-only; copy files to an ordinary folder first",
            );
            return;
        }
        match drag {
            super::shelf::ShelfDrag::Collected { payload, .. } => {
                self.place_shelf_payload(payload, destination);
            }
            super::shelf::ShelfDrag::Slot { slot, item_id, .. } => {
                self.shelf.place_slot(slot, item_id, destination);
            }
        }
    }

    pub(super) fn place_shelf_payload(
        &mut self,
        payload: super::content::Payload,
        destination: PathBuf,
    ) {
        if self.directory.is_none() {
            return;
        }
        if self.archives.context(&destination).is_some() {
            self.set_error(
                "Archive snapshots are read-only; copy files to an ordinary folder first",
            );
            return;
        }
        match payload {
            super::content::Payload::Files { paths, cut } => {
                self.queue_transfer(paths, destination, cut);
            }
            super::content::Payload::Content(content) => {
                self.name_content(content, destination);
            }
        }
    }
}

// File, music, and video rows share variable-height virtualization.
fn visible_media_rows(offsets: &[f32], offset: f32, height: f32) -> std::ops::Range<usize> {
    let first = offsets.partition_point(|y| *y <= offset).saturating_sub(1);
    let end = offsets
        .partition_point(|y| *y <= offset + height)
        .min(offsets.len().saturating_sub(1));
    first..end
}
fn media_rows<R>(
    ui: &mut Ui,
    scroll: egui::ScrollArea,
    offsets: &[f32],
    groups: &[(usize, super::sorting::Category)],
    mut header: impl FnMut(&mut Ui, Rect, super::sorting::Category) -> Option<R>,
    mut row: impl FnMut(&mut Ui, usize, Rect) -> Option<R>,
) -> egui::scroll_area::ScrollAreaOutput<Option<R>> {
    scroll.show_viewport(ui, |ui, viewport| {
        ui.set_min_height(offsets.last().copied().unwrap_or(0.0));
        let origin = ui.min_rect().min;
        let mut clicked = None;
        let group = groups
            .partition_point(|(index, _)| offsets[*index] <= viewport.min.y)
            .saturating_sub(1);
        if let Some(&(_, family)) = groups.get(group) {
            let next = groups
                .get(group + 1)
                .map_or(f32::INFINITY, |(index, _)| offsets[*index]);
            let push = (next - viewport.min.y - GROUP_HEADER_HEIGHT).min(0.0);
            let pinned = Rect::from_min_size(
                origin + vec2(0.0, viewport.min.y + push),
                vec2(ui.available_width(), GROUP_HEADER_HEIGHT),
            );
            clicked = header(ui, pinned, family);
            // Clip both painting and hit testing below the pinned header, so
            // preview clicks, selection and drop targets cannot pass through it.
            let mut clip = ui.clip_rect();
            clip.min.y = clip.min.y.max(pinned.bottom());
            ui.set_clip_rect(clip);
        }
        for index in visible_media_rows(offsets, viewport.min.y, viewport.height()) {
            let rect = Rect::from_min_size(
                origin + vec2(0.0, offsets[index]),
                vec2(ui.available_width(), offsets[index + 1] - offsets[index]),
            );
            clicked = row(ui, index, rect).or(clicked);
        }
        clicked
    })
}

const PREVIEW_GAP: f32 = 6.0;

pub(super) fn preview_popup_bounds(ui: &Ui, anchor: Rect) -> egui::Vec2 {
    let screen = ui.ctx().content_rect().shrink(ui_ext::SPACE_SM);
    let above = anchor.top() - screen.top();
    let below = screen.bottom() - anchor.bottom();
    let margin = egui::Frame::popup(ui.style()).total_margin().sum();
    (vec2(screen.width(), above.max(below) - PREVIEW_GAP) - margin).max(egui::Vec2::ZERO)
}

/// Paints a passive image beside a row without intercepting file-list input.
pub(super) fn preview_popup_with_overlay(
    ui: &Ui,
    id: Id,
    anchor: Rect,
    size: egui::Vec2,
    texture: Option<&egui::TextureHandle>,
    overlay: Option<(&egui::TextureHandle, Color32)>,
    message: Option<&str>,
) {
    if popup_open(ui.ctx()) {
        return;
    }
    let screen = ui.ctx().content_rect().shrink(ui_ext::SPACE_SM);
    let frame = egui::Frame::popup(ui.style());
    let bounds = preview_popup_bounds(ui, anchor);
    let caption = message.map(|text| {
        ui.painter().layout(
            text.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
            bounds.x,
        )
    });
    let caption_size = caption
        .as_ref()
        .map_or(egui::Vec2::ZERO, |text| text.size());
    let gap = if caption.is_some() && texture.is_some() {
        ui.spacing().item_spacing.y
    } else {
        0.0
    };
    let image_bounds = vec2(bounds.x, bounds.y - caption_size.y - gap);
    let size = texture
        .and_then(|_| fitted_preview_size(image_bounds, size, false))
        .unwrap_or_default();
    let inner = vec2(size.x.max(caption_size.x), size.y + gap + caption_size.y);
    if inner.min_elem() <= 0.0 {
        return;
    }
    let outer = inner + frame.total_margin().sum();
    let below = anchor.bottom() + PREVIEW_GAP;
    let top = if below + outer.y <= screen.bottom() {
        below
    } else {
        anchor.top() - PREVIEW_GAP - outer.y
    };
    let popup = ui_ext::clamp_overlay_rect(pos2(anchor.left(), top), outer, screen);
    egui::Area::new(id)
        .order(egui::Order::Tooltip)
        .fixed_pos(popup.min)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            frame.show(ui, |ui| {
                ui.set_width(inner.x);
                if let Some(texture) = texture {
                    let (rect, _response) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().image(
                        texture.id(),
                        rect,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if let Some((overlay, tint)) = overlay {
                        ui.painter().image(
                            overlay.id(),
                            rect,
                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                            tint,
                        );
                    }
                }
                if let Some(caption) = caption {
                    let (rect, _) = ui.allocate_exact_size(caption.size(), Sense::hover());
                    ui.painter().galley(rect.min, caption, Color32::PLACEHOLDER);
                }
            });
        });
}

/// Shows a framed preview below the row when it fits, or above it otherwise.
pub(super) fn preview_popup(
    ui: &Ui,
    id: Id,
    anchor: Rect,
    size: egui::Vec2,
    texture: Option<&egui::TextureHandle>,
    message: Option<&str>,
) {
    preview_popup_with_overlay(ui, id, anchor, size, texture, None, message);
}

/// Common header and body geometry for passive information strips.
pub(super) fn information_strip(
    ui: &mut Ui,
    row: Rect,
    entry: &super::filesystem::Entry,
    detail: &str,
    columns: Option<ListColumns>,
    colors: WorkbenchColors,
) -> Rect {
    // Board tiles already have a filename caption. Keep the domain detail
    // and give the remaining space to the same renderer used by list rows.
    if columns.is_some_and(|layout| layout.canvas) {
        if row.height() < 84. {
            return row;
        }
        ui.painter_at(row).text(
            row.min,
            egui::Align2::LEFT_TOP,
            detail,
            egui::FontId::proportional(13.),
            colors.text_secondary,
        );
        return Rect::from_min_max(row.min + vec2(0., 22.), row.max);
    }
    media_header(
        ui,
        Rect::from_min_size(row.min + vec2(6.0, 0.0), vec2(row.width() - 12.0, 24.0)),
        entry,
        Some(detail.into()),
        columns,
        colors,
    );
    Rect::from_min_max(row.min + vec2(6.0, 32.0), row.max - vec2(6.0, 10.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_strip_column_uses_height_for_wide_rows_and_clamps_narrow_rows() {
        for width in [50., 128., 650., 1200.] {
            let row = Rect::from_min_size(pos2(127., 32.), vec2(width, 72.));
            let (thumb, details) = split_image_strip(row);
            assert_eq!(thumb.min, row.min);
            assert_eq!(thumb.size(), vec2(width.min(128.), 72.));
            assert_eq!(details.min.x, (thumb.right() + 8.).min(row.right()));
            assert_eq!(details.max, row.max);
        }
    }

    #[test]
    fn preview_fit_requires_positive_finite_geometry_and_preserves_aspect_ratio() {
        let bounds = vec2(50.0, 50.0);
        let source = vec2(20.0, 10.0);
        for invalid in [
            vec2(0.0, 1.0),
            vec2(1.0, -1.0),
            vec2(f32::NAN, 1.0),
            vec2(1.0, f32::INFINITY),
        ] {
            assert_eq!(fitted_preview_size(bounds, invalid, true), None);
            assert_eq!(fitted_preview_size(invalid, source, true), None);
        }
        assert_eq!(fitted_preview_size(bounds, source, false), Some(source));
        assert_eq!(
            fitted_preview_size(bounds, source, true),
            Some(vec2(50.0, 25.0))
        );
        assert_eq!(
            fitted_preview_size(vec2(5.0, 50.0), source, false),
            Some(vec2(5.0, 2.5))
        );
    }

    #[test]
    fn folder_tree_reveal_does_not_scroll_an_already_visible_folder() {
        let root = tempfile::tempdir().unwrap();
        let engineering = root.path().join("Engineering");
        let child = engineering.join("RF measurements");
        std::fs::create_dir_all(&child).unwrap();
        let mut browser = FileManager::new(root.path().to_owned());
        browser.tree = super::super::tree::FolderTree::new(root.path().to_owned());
        let cancel = std::sync::atomic::AtomicBool::new(false);
        browser
            .tree
            .branches
            .entry(engineering.clone())
            .or_default()
            .directory =
            Some(super::super::filesystem::read_directory(&engineering, &cancel).unwrap());
        let palette = AppPalette::default();
        let colors = WorkbenchColors::from_palette(&palette);
        let ctx = egui::Context::default();
        let mut draw = |path: &std::path::Path| {
            browser.tree.reveal(path);
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 400.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default()
                            .show(ui, |ui| browser.tree_ui(ui, colors, &palette))
                    });
                },
            )
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "Engineering" => Some(text.pos.y),
                _ => None,
            })
            .expect("Engineering stays visible")
        };
        let before = draw(&engineering);
        assert_eq!(draw(&child), before);
        assert_eq!(draw(&engineering), before);
    }

    #[test]
    fn long_sort_labels_keep_fixed_bounds_in_narrow_cells() {
        let ctx = egui::Context::default();
        let colors = WorkbenchColors::from_palette(&AppPalette::default());
        for width in [28.0, 60.0, 160.0] {
            let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let (cell, _) =
                            ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
                        let before = ui.min_rect();
                        let response = sort_heading(
                            ui,
                            cell,
                            Id::unique("bounded_header"),
                            "Megapixels",
                            Some(false),
                            true,
                            colors,
                        );
                        assert_eq!(response.rect, cell);
                        assert_eq!(ui.min_rect(), before);
                    })
                });
            });
        }
    }

    #[test]
    fn an_empty_list_pass_preserves_the_pending_external_open() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("photo.jpg");
        let mut browser = FileManager::new(temp.path().into());
        browser.apply_list_actions(ListActions {
            external: Some(path.clone()),
            ..Default::default()
        });
        browser.apply_list_actions(ListActions::default());
        assert_eq!(browser.external_file.take(), Some(path));
    }

    #[test]
    fn explicit_inspection_preserves_request_mode_for_ordinary_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("image.img");
        let mut browser = FileManager::new(temp.path().into());
        browser.apply_list_actions(ListActions {
            inspect: Some(path.clone()),
            ..Default::default()
        });
        assert_eq!(browser.open_file.take(), Some(path.clone()));
        assert_eq!(browser.inspect_file.take(), Some(path.clone()));
        browser.apply_list_actions(ListActions {
            open: Some(path.clone()),
            ..Default::default()
        });
        assert_eq!(browser.open_file.take(), Some(path));
        assert!(browser.inspect_file.is_none());
    }

    #[test]
    fn mouse_back_and_forward_buttons_step_navigation_history() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let second = temp.path().join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();

        let mut browser = FileManager::new(temp.path().into());
        browser.history = vec![
            super::super::Location {
                path: first.clone(),
                selected: None,
                selection: Default::default(),
                anchor: None,
                selection_undo: None,
                scroll: 0.0,
                scroll_anchor: None,
                manual_view: None,
            },
            super::super::Location {
                path: second.clone(),
                selected: None,
                selection: Default::default(),
                anchor: None,
                selection_undo: None,
                scroll: 0.0,
                scroll_anchor: None,
                manual_view: None,
            },
        ];
        browser.index = Some(1);

        let ctx = egui::Context::default();
        let test_nav = |browser: &mut FileManager, button: egui::PointerButton| {
            let mut raw = egui::RawInput::default();
            raw.events.push(egui::Event::PointerButton {
                pos: pos2(20.0, 20.0),
                button,
                pressed: true,
                modifiers: Modifiers::NONE,
            });
            let _ = clip_ui::test_support::run_frame(&ctx, raw, |ctx| {
                browser.navigation_shortcuts(ctx);
            });
        };

        test_nav(&mut browser, egui::PointerButton::Extra1);
        assert_eq!(
            browser.pending.as_ref().map(|req| &req.path),
            Some(&first),
            "mouse Back (Extra1) should step back in history"
        );
        browser.index = Some(0);
        browser.pending = None;

        test_nav(&mut browser, egui::PointerButton::Extra2);
        assert_eq!(
            browser.pending.as_ref().map(|req| &req.path),
            Some(&second),
            "mouse Forward (Extra2) should step forward in history"
        );
    }

    #[test]
    fn hover_preview_flips_above_bottom_row_with_frame_inside_window() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(420.0, 300.0));
        let anchor = Rect::from_min_size(pos2(370.0, 268.0), vec2(42.0, 30.0));
        let id = Id::unique("bottom_hover");
        let texture = ctx.load_texture(
            "sample",
            egui::ColorImage::filled([8, 8], Color32::WHITE),
            Default::default(),
        );
        for _ in 0..2 {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        assert!(preview_popup_bounds(ui, anchor).y > 180.0);
                        preview_popup(
                            ui,
                            id,
                            anchor,
                            vec2(300.0, 180.0),
                            Some(&texture),
                            Some("Scene preview"),
                        );
                    });
                },
            );
        }
        let popup = ctx.memory(|memory| memory.area_rect(id)).unwrap();
        assert!(screen.contains_rect(popup));
        assert!(popup.bottom() <= anchor.top());
        assert!(popup.width() > 300.0 && popup.height() > 180.0);
    }

    #[test]
    fn folder_policy_menu_survives_status_dock_removal() {
        use egui_kittest::{Harness, kittest::Queryable};

        #[derive(Default)]
        struct State {
            notice: bool,
            row: Option<Id>,
            policy: Option<PathBuf>,
            open: Option<PathBuf>,
        }
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("portable-folder")).unwrap();
        let directory = super::super::filesystem::read_directory(
            root.path(),
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap();
        let entry = &directory.entries[0];
        let colors = WorkbenchColors::from_palette(&AppPalette::default());
        let row = Rect::from_min_size(pos2(20.0, 50.0), vec2(700.0, ROW_HEIGHT));
        let mut harness = Harness::builder().with_size([800.0, 600.0]).build_ui_state(
            |ui, state: &mut State| {
                if state.notice {
                    egui::Panel::bottom("file_manager_status").show(ui, |ui| {
                        ui.label("Backup directory configured");
                    });
                }
                egui::CentralPanel::default().show(ui, |ui| {
                    let response =
                        file_row(ui, row, entry, false, ListColumns::new(row), None, colors);
                    state.row = Some(response.id);
                    let mut actions = ListActions {
                        drive_roots: [root.path().into()].into(),
                        ..Default::default()
                    };
                    actions.row(ui, &response, entry, None, true, 0);
                    // Retain delivered actions while the harness settles later frames.
                    state.policy = actions.drive_policy.or(state.policy.take());
                    state.open = actions.open.or(state.open.take());
                });
            },
            State {
                notice: true,
                ..Default::default()
            },
        );
        harness.run();
        let initial = harness.state().row;
        harness.get_by_label("portable-folder").click_secondary();
        harness.run();
        harness.get_by_label("Catalog / indexing policy…");
        harness.state_mut().notice = false;
        harness.run();
        assert_eq!(
            initial,
            harness.state().row,
            "Notice expiry must retain the row identity"
        );
        harness.get_by_label("Catalog / indexing policy…").click();
        harness.run();
        assert_eq!(harness.state().policy.as_ref(), Some(&entry.path));
        assert!(
            harness.state().open.is_none(),
            "The click must not open the folder instead"
        );
    }

    #[test]
    fn context_menu_suppresses_preview_hover_and_popup() {
        let ctx = egui::Context::default();
        let target_rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(200.0, 60.0));
        let hover_pos = pos2(40.0, 30.0);

        // Frame 1: ordinary hover without context menu.
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::PointerMoved(hover_pos));
        let mut hovered_without_menu = false;
        let _ = clip_ui::test_support::run_frame(&ctx, raw, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let response = ui.allocate_rect(target_rect, Sense::click());
                    hovered_without_menu = preview_hovered(ui, target_rect);
                    response.context_menu(|ui| {
                        let _ = ui.button("Open in Files");
                    });
                })
            });
        });
        assert!(hovered_without_menu);

        // Frame 2: right-click opens context menu; hover is suppressed immediately.
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::PointerMoved(hover_pos));
        raw.events.push(egui::Event::PointerButton {
            pos: hover_pos,
            button: egui::PointerButton::Secondary,
            pressed: true,
            modifiers: Modifiers::NONE,
        });
        raw.events.push(egui::Event::PointerButton {
            pos: hover_pos,
            button: egui::PointerButton::Secondary,
            pressed: false,
            modifiers: Modifiers::NONE,
        });
        let mut hovered_on_open = true;
        let _ = clip_ui::test_support::run_frame(&ctx, raw, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let response = ui.allocate_rect(target_rect, Sense::click());
                    hovered_on_open = preview_hovered(ui, target_rect);
                    response.context_menu(|ui| {
                        let _ = ui.button("Open in Files");
                    });
                })
            });
        });
        assert!(!hovered_on_open);

        // Frame 3: while context menu stays open, hover remains suppressed even away from menu box.
        let mut raw = egui::RawInput::default();
        raw.events
            .push(egui::Event::PointerMoved(pos2(180.0, 50.0)));
        let mut hovered_while_open = true;
        let _ = clip_ui::test_support::run_frame(&ctx, raw, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let response = ui.allocate_rect(target_rect, Sense::click());
                    hovered_while_open = preview_hovered(ui, target_rect);
                    response.context_menu(|ui| {
                        let _ = ui.button("Open in Files");
                    });
                })
            });
        });
        assert!(!hovered_while_open);
    }

    #[test]
    fn shelf_drag_dropped_on_browser_folder_queues_transfer() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("sample.txt");
        let target = dir.path().join("dest");
        std::fs::write(&src, b"data").unwrap();
        std::fs::create_dir(&target).unwrap();

        let mut manager = FileManager::default();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        manager.directory =
            Some(super::super::filesystem::read_directory(dir.path(), &cancel).unwrap());
        manager.pending = None;

        manager.place_shelf_drag(
            super::super::shelf::ShelfDrag::Collected {
                id: uuid::Uuid::new_v4(),
                label: "Group".into(),
                payload: super::super::content::Payload::Files {
                    paths: vec![src.clone()],
                    cut: false,
                },
            },
            target,
        );
        assert!(
            manager.transfers.busy(),
            "Placing a Collected file group in a folder should queue a transfer"
        );
    }

    #[test]
    fn browser_header_spans_full_width_and_toolbar_fills_right_edge() {
        let dir = tempfile::tempdir().unwrap();
        let mut manager = FileManager::default();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        manager.directory =
            Some(super::super::filesystem::read_directory(dir.path(), &cancel).unwrap());
        manager.pending = None;
        manager.shelf.open = false;

        let palette = little_clip_core::config::WorkbenchAppearance::Dark;
        let palette = crate::ui_appearance::palette(palette);
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);

        let window_width = 960.0_f32;
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(window_width, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE.fill(colors.canvas))
                        .show(ui, |ui| {
                            manager.ui(ui, &palette);
                        });
                });
            },
        );

        let header_bg = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::epaint::Shape::Rect(rect_shape)
                    if rect_shape.fill == colors.panel && rect_shape.rect.top() <= 1.0 =>
                {
                    Some(rect_shape.rect)
                }
                _ => None,
            })
            .max_by(|a, b| a.width().total_cmp(&b.width()))
            .expect("header background painted");
        assert!(
            header_bg.left() <= 0.1 && (header_bg.right() - window_width).abs() <= 0.5,
            "file manager header bar should span edge-to-edge (0..{window_width}): {header_bg:?}"
        );

        let address_resp = ctx
            .read_response(address_id())
            .expect("address TextEdit rendered");
        assert!(
            address_resp.rect.width() > 400.0,
            "address input should expand cleanly across available width: {:?}",
            address_resp.rect
        );
    }

    #[test]
    fn browser_viewport_stays_fixed_across_status_toast_and_error_overlays() {
        let dir = tempfile::tempdir().unwrap();
        let mut manager = FileManager::default();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        manager.directory =
            Some(super::super::filesystem::read_directory(dir.path(), &cancel).unwrap());
        manager.pending = None;
        manager.shelf.open = false;

        let palette =
            crate::ui_appearance::palette(little_clip_core::config::WorkbenchAppearance::Dark);
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&palette);
        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);

        let render = |browser: &mut FileManager, time: f64| -> (Rect, egui::FullOutput) {
            let mut list_area = Rect::NOTHING;
            let output = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 600.0))),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE.fill(colors.canvas))
                            .show(ui, |ui| {
                                browser.ui(ui, &palette);
                                list_area = ui
                                    .ctx()
                                    .read_response(list_id())
                                    .map_or(Rect::NOTHING, |r| r.rect);
                            });
                    });
                },
            );
            (list_area, output)
        };

        let (idle_rect, _) = render(&mut manager, 1.0);
        assert!(idle_rect.height() > 300.0, "idle list rect: {idle_rect:?}");

        manager.set_status(Icon::Info, "Mounted media", false);
        let (toast_rect, _) = render(&mut manager, 1.5);
        assert_eq!(toast_rect, idle_rect, "status notice must not bounce list");

        manager.set_error("Simulated mount failure");
        let _ = render(&mut manager, 2.0);
        let (error_rect, error_output) = render(&mut manager, 2.1);
        assert_eq!(
            error_rect, idle_rect,
            "floating error overlay must not shrink browser viewport"
        );
        assert!(
            error_output.shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Text(text) if text.galley.text().contains("Simulated mount failure"))
            }),
            "floating error overlay should render error message"
        );
    }
}
