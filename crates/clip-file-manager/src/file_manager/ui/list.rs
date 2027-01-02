//! Mixed List rows share image, text, music, video, MIDI, and PDF previews.
use super::super::{filesystem::Entry, previews::EntryPreviews, video_timeline};
use super::*;

struct ListPreviews<'a> {
    columns: ListColumns,
    selected: Option<&'a std::collections::BTreeSet<PathBuf>>,
    can_edit: bool,
    selection_count: usize,
    child_targets: Vec<(Rect, PathBuf)>,
    containers: &'a mut super::super::container_preview::Previews,
    container_paths: std::collections::BTreeSet<PathBuf>,
    hidden: bool,
    metadata_only: bool,
    files: &'a mut EntryPreviews,
    music: &'a mut EntryPreviews,
    videos: &'a mut video_timeline::Previews,
    midi: &'a mut super::super::midi_strip::Preview,
    selection: &'a mut Option<music::MusicRange>,
    playback: &'a super::super::music::Music,
    video_start: &'a mut Option<(PathBuf, f64)>,
    decimation: u8,
    can_request: bool,
    paths: std::collections::BTreeSet<PathBuf>,
    music_paths: std::collections::BTreeSet<PathBuf>,
    visible_videos: Vec<(&'a Entry, Option<video_timeline::StripLayout>)>,
    hovered_video: bool,
    play: Option<(PathBuf, f32)>,
}
impl<'a> ListPreviews<'a> {
    fn response(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entry: &Entry,
        marked: bool,
        colors: WorkbenchColors,
    ) -> egui::Response {
        if entry.system.is_some()
            || entry.has_content_strip()
            || (rect.height() > ROW_HEIGHT
                && (self.files.license(entry).is_some() || self.files.has_workflow(entry)))
            || self
                .files
                .cached(entry)
                .is_some_and(|ready| ready.data.reference().is_some())
            || self.files.is_binary(entry)
            || self.files.is_multisample(entry)
            || self.files.solar_trajectory(entry).is_some()
        {
            file_row_response(ui, rect, entry, marked, colors)
        } else {
            let lines = (!entry.directory)
                .then(|| self.files.listing(entry))
                .flatten()
                .and_then(|ready| {
                    ready
                        .data
                        .document
                        .as_ref()
                        .map(|doc| {
                            format!(
                                "{} {}",
                                doc.lines,
                                if doc.lines == 1 { "line" } else { "lines" }
                            )
                        })
                        .or_else(|| {
                            ready
                                .data
                                .pdf_info()
                                .map(|info| format!("{} pages", info.page_count))
                        })
                });
            file_row(ui, rect, entry, marked, self.columns, lines, colors)
        }
    }
    fn register_video(
        &mut self,
        ui: &Ui,
        rect: Rect,
        entry: &'a Entry,
    ) -> video_timeline::StripLayout {
        let layout = video_timeline::StripLayout {
            width: (rect.width() - 20.0).max(1.0),
            height: (rect.height() - 42.0).max(1.0),
            pixels_per_point: ui.ctx().pixels_per_point(),
            decimation: self.decimation,
        };
        self.visible_videos.push((
            entry,
            (ui.is_enabled() && self.can_request).then_some(layout),
        ));
        self.paths.insert(entry.path.clone());
        layout
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Drawing keeps target, geometry, content and palette explicit at the rendering boundary"
    )]
    fn row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entry: &'a Entry,
        marked: bool,
        colors: WorkbenchColors,
        palette: &AppPalette,
        actions: &mut ListActions,
    ) -> (egui::Response, bool) {
        if self.metadata_only {
            return (
                file_row(ui, rect, entry, marked, self.columns, None, colors),
                false,
            );
        }
        if !actions.context.active() && super::super::container_preview::candidate(entry) {
            return (
                self.container_row(ui, rect, entry, marked, colors, palette, actions),
                false,
            );
        }
        let is_audio = entry.is_audio();
        let mut response = self.response(ui, rect, entry, marked, colors);
        let engaged;
        if entry.regular_file && super::super::midi_strip::is_midi(&entry.path) {
            self.paths.insert(entry.path.clone());
            engaged = super::super::midi_strip::show(
                ui,
                rect,
                entry,
                Some(self.columns),
                self.files,
                self.midi,
                &mut response,
                colors,
                palette,
            );
        } else if is_audio {
            self.music_paths.insert(entry.path.clone());
            let pixel_width = (rect.width() * ui.ctx().pixels_per_point()).ceil() as u32;
            let ready = self.music.music(entry, pixel_width);
            let (active, time) = music::preview_row(
                ui,
                rect,
                entry,
                Some(self.columns),
                ready,
                &mut response,
                self.selection,
                self.playback,
                colors,
            );
            engaged = active;
            if let Some(time) = time {
                self.play = Some((entry.path.clone(), time));
            }
        } else if entry.is_video() {
            let layout = self.register_video(ui, rect, entry);
            let (time, active) = video::preview_row(
                ui,
                rect,
                entry,
                Some(self.columns),
                self.files,
                self.videos,
                layout,
                colors,
                &mut response,
                actions,
            );
            engaged = active;
            self.hovered_video |= time.is_some();
            actions.video_click(ui, &response, entry, time, self.video_start);
        } else if entry.is_document_package() || entry.is_minecraft() {
            self.package_or_map(ui, rect, entry, colors, actions);
            engaged = false;
        } else {
            let (position, active) =
                self.passive_row(ui, rect, entry, colors, palette, &mut response);
            engaged = active;
            if response.double_clicked() {
                actions.open_position = position;
            }
        }
        (response, engaged)
    }
    fn side_by_side_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entries: &'a [Entry],
        visible_indices: &[usize],
        colors: WorkbenchColors,
        actions: &mut ListActions,
    ) {
        if visible_indices.is_empty() || !rect.is_positive() {
            return;
        }
        let area = Rect::from_min_max(rect.min + vec2(4.0, 4.0), rect.max - vec2(4.0, 4.0));
        if !area.is_positive() {
            return;
        }
        let count = visible_indices.len();
        let gap = super::super::strip_height::CARD_GAP;
        let card_width =
            ((area.width() - gap * (count.saturating_sub(1) as f32)) / count as f32).max(1.0);
        ui.advance_cursor_after_rect(rect);
        let _gap_absorber = ui.interact(
            rect,
            ui.make_persistent_id(("side_row_gap", &entries[visible_indices[0]].path)),
            Sense::click(),
        );
        for (slot, &entry_idx) in visible_indices.iter().enumerate() {
            let entry = &entries[entry_idx];
            let left = area.left() + slot as f32 * (card_width + gap);
            let card = Rect::from_min_size(pos2(left, area.top()), vec2(card_width, area.height()));
            let marked = self
                .selected
                .is_some_and(|paths| paths.contains(&entry.path));
            let response = ui.interact(
                card,
                ui.make_persistent_id(("file_row", &entry.path)),
                Sense::click_and_drag(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::ListItem,
                    response.enabled(),
                    marked,
                    &entry.name,
                )
            });
            let hovered = response.hovered();
            let fill = if marked {
                colors.accent.gamma_multiply(0.18)
            } else if hovered {
                colors.raised
            } else {
                colors.panel
            };
            let stroke = if marked {
                egui::Stroke::new(1.5, colors.accent)
            } else if hovered {
                egui::Stroke::new(1.0, colors.accent.gamma_multiply(0.55))
            } else {
                egui::Stroke::new(1.0, colors.border)
            };
            ui.painter()
                .rect(card, 6.0, fill, stroke, egui::StrokeKind::Inside);
            let header = Rect::from_min_size(card.min, vec2(card.width(), 28.0));
            ui.painter().hline(
                card.left() + 1.0..=card.right() - 1.0,
                header.bottom(),
                egui::Stroke::new(1.0, colors.border),
            );
            let icon_rect = Rect::from_center_size(
                pos2(header.left() + 15.0, header.center().y),
                vec2(14.0, 14.0),
            );
            Icon::Text.paint(ui.painter(), icon_rect, colors.text_secondary);

            let body = Rect::from_min_max(
                pos2(card.left() + 6.0, header.bottom() + 6.0),
                card.max - vec2(6.0, 6.0),
            );
            let detail = if !entry.directory && self.paths.len() < 128 {
                self.paths.insert(entry.path.clone());
                self.files.show_diagram_card(ui, body, entry, colors)
            } else {
                None
            };

            let right_text = if header.width() >= 240.0 {
                detail
                    .as_deref()
                    .map_or_else(|| entry.size.clone(), |d| format!("{d} · {}", entry.size))
            } else {
                entry.size.clone()
            };
            let right_width = ui
                .painter()
                .layout_no_wrap(
                    right_text.clone(),
                    egui::FontId::proportional(12.0),
                    colors.text_secondary,
                )
                .size()
                .x
                .ceil()
                + 4.0;
            let name_left = 28.0;
            let name_budget = (header.width() - name_left - right_width - 14.0).max(0.0);
            paint_text(
                ui,
                header,
                name_left,
                name_budget,
                &entry.name,
                colors.text_primary,
            );
            if !right_text.is_empty() && header.width() > name_left + right_width + 24.0 {
                let right_rect = Rect::from_min_max(
                    pos2(header.right() - right_width - 8.0, header.top()),
                    pos2(header.right() - 8.0, header.bottom()),
                );
                ui.painter()
                    .with_clip_rect(right_rect.intersect(ui.clip_rect()))
                    .text(
                        pos2(right_rect.right(), right_rect.center().y),
                        egui::Align2::RIGHT_CENTER,
                        &right_text,
                        egui::FontId::proportional(12.0),
                        colors.text_secondary,
                    );
            }
            if response.hovered()
                && !popup_open(ui.ctx())
                && ui
                    .ctx()
                    .pointer_hover_pos()
                    .is_some_and(|point| header.contains(point))
            {
                let tooltip = format!(
                    "{}\n{}{}{}{}",
                    entry.name,
                    detail
                        .as_deref()
                        .map_or_else(|| entry.size.clone(), |d| format!("{d} · {}", entry.size)),
                    format_args!("\n{}", entry.modified),
                    entry
                        .catalog_status
                        .map(|status| format!("\n{}: {}", status.label(), status.explanation()))
                        .unwrap_or_default(),
                    entry
                        .warning
                        .as_ref()
                        .map(|warning| format!("\nMetadata unavailable: {warning}"))
                        .unwrap_or_default(),
                );
                egui::Tooltip::always_open(
                    ui.ctx().clone(),
                    ui.layer_id(),
                    Id::unique(("side_card_header", &entry.path)),
                    egui::PopupAnchor::Pointer,
                )
                .show(|ui| {
                    ui.label(tooltip);
                });
            }
            actions.row(
                ui,
                &response,
                entry,
                self.selected,
                self.can_edit,
                self.selection_count,
            );
        }
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "Shared row painting boundary keeps selection and palette explicit"
    )]
    fn container_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entry: &Entry,
        marked: bool,
        colors: WorkbenchColors,
        palette: &AppPalette,
        actions: &mut ListActions,
    ) -> egui::Response {
        self.container_paths.insert(entry.path.clone());
        if self.can_request {
            self.containers.request(entry);
        }
        let header = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 28.0));
        let response = file_row(ui, header, entry, marked, self.columns, None, colors);
        self.containers.show(
            ui,
            rect,
            entry,
            self.files,
            &mut self.paths,
            self.hidden,
            colors,
            palette,
            self.selected,
            self.can_request,
            |ui, child, target| {
                let response = match target {
                    super::super::container_preview::Target::Member(response, ordinal) => {
                        if response.clicked() {
                            actions.selection = Some((child.path.clone(), false, false));
                            actions.open = Some(child.path.clone());
                            actions.open_position =
                                Some(super::super::DocumentPosition::ArchiveMember(
                                    ordinal,
                                    child.revision,
                                ));
                        }
                        return;
                    }
                    super::super::container_preview::Target::Enter(response) => {
                        if child.directory && ui.is_enabled() {
                            self.child_targets.push((
                                response.rect.intersect(ui.clip_rect()),
                                child.path.clone(),
                            ));
                        }
                        actions.row(
                            ui,
                            response,
                            child,
                            self.selected,
                            self.can_edit,
                            self.selection_count,
                        );
                        if response.clicked() {
                            actions.open = Some(child.path.clone());
                        }
                        return;
                    }
                    super::super::container_preview::Target::Card(response) => response.clone(),
                };
                if child.directory && ui.is_enabled() {
                    self.child_targets
                        .push((response.rect.intersect(ui.clip_rect()), child.path.clone()));
                }
                actions.row(
                    ui,
                    &response,
                    child,
                    self.selected,
                    self.can_edit,
                    self.selection_count,
                );
            },
        );
        response
    }
    fn package_or_map(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entry: &Entry,
        colors: WorkbenchColors,
        actions: &mut ListActions,
    ) {
        use super::super::{DocumentPosition, container_preview, minecraft, reference};

        self.paths.insert(entry.path.clone());
        let ready = self.files.listing(entry);
        let fallback = if entry.is_minecraft() {
            "Minecraft map"
        } else {
            "Document package"
        };
        let mut body = super::information_strip(
            ui,
            rect,
            entry,
            ready.map_or(fallback, |r| &r.data.detail),
            Some(self.columns),
            colors,
        );
        if entry.directory {
            // Keep the same left-hand folder target as ordinary folder strips.
            // The remainder is a separate preview hit target, even for a world.
            let folder = container_preview::enter_button(ui, rect, entry, colors);
            body.min.x = (folder.rect.right() + 10.0).min(body.max.x);
            if folder.clicked() {
                actions.selection = Some((entry.path.clone(), false, false));
                actions.open = Some(entry.path.clone());
                actions.open_position = None;
                return;
            }
        }
        if !body.is_positive() {
            return;
        }
        let open = if entry.is_minecraft() {
            minecraft::show_strip(ui, body, entry, ready, colors)
                .then_some(DocumentPosition::MinecraftMap)
        } else if let Some(ready) = ready {
            reference::paint(ui, body, ready, colors);
            let response = ui.interact(
                body,
                ui.scope_id().with(("document-package", &entry.path)),
                egui::Sense::click(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::accesskit::Role::Button,
                    ui.is_enabled(),
                    "Open document preview",
                )
            });
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Open document preview")
                .clicked()
                .then_some(DocumentPosition::DocumentPackage)
        } else {
            None
        };
        if open.is_some() {
            actions.selection = Some((entry.path.clone(), false, false));
            actions.open = Some(entry.path.clone());
            actions.open_position = open;
        }
    }

    fn passive_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entry: &Entry,
        colors: WorkbenchColors,
        palette: &AppPalette,
        response: &mut egui::Response,
    ) -> (Option<super::super::DocumentPosition>, bool) {
        if self.files.is_multisample(entry)
            && preview_hovered(ui, rect)
            && ui.input(|i| i.pointer.any_pressed())
        {
            self.files.multisample.focus(entry);
        }
        if entry.system.is_some() {
            self.paths.insert(entry.path.clone());
            self.files
                .show_visual(ui, rect, entry, Some(self.columns), colors, palette);
        } else if entry.is_scene() && !entry.is_blend() {
            self.paths.insert(entry.path.clone());
            self.files
                .show_scene(ui, rect, entry, Some(self.columns), colors, palette);
        } else if entry.is_photo()
            || entry.is_brush()
            || entry.is_material()
            || entry.is_blend()
            || (entry.regular_file && super::super::font_strip::known(&entry.path))
        {
            self.paths.insert(entry.path.clone());
            self.files
                .show_visual(ui, rect, entry, Some(self.columns), colors, palette);
        } else if !entry.directory && self.paths.len() < 128 {
            self.paths.insert(entry.path.clone());
            return self.files.show_document(
                ui,
                rect,
                entry,
                self.columns,
                colors,
                palette,
                response,
            );
        }
        (None, false)
    }
}

/// Only the desktop host applies these effects. A documentation frame can
/// exercise the same row widgets without sending commands to the desktop.
pub(in crate::file_manager) struct ListOutput {
    actions: ListActions,
    background: egui::Response,
    pub(in crate::file_manager) offset: f32,
    #[cfg(feature = "docs")]
    pub(in crate::file_manager) onscreen: Vec<usize>,
    targets: Vec<(Rect, PathBuf)>,
    play: Option<(PathBuf, f32)>,
    sort: Option<GroupSort>,
}

impl FileManager {
    pub(super) fn list_ui(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let count = self.search.answers.count();
        if count == 0 && ui.available_width() >= 510.0 {
            self.list_contents(ui, colors, palette);
            return;
        }
        egui::ScrollArea::horizontal()
            .id_salt("answer_columns_horizontal")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let extras = count + usize::from(self.search.images.active());
                let minimum = if extras == 0 {
                    510.0
                } else {
                    600.0 + 145.0 * extras as f32
                };
                ui.set_min_width(minimum.max(ui.available_width()));
                self.list_contents(ui, colors, palette);
            });
    }
    fn list_header(&mut self, ui: &mut Ui, colors: WorkbenchColors) -> ListColumns {
        let family = self.single_family;
        let height = family.map_or(ROW_HEIGHT, |_| GROUP_HEADER_HEIGHT);
        let (header, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let fields = Rect::from_min_max(
            pos2(header.left(), header.bottom() - ROW_HEIGHT),
            header.max,
        );
        let columns = self
            .search_columns(ui, fields, colors)
            .for_family(family, &self.metadata);
        let sort = self.list_sort();
        let clicked = if family.is_some() {
            group_header(
                ui,
                header,
                family,
                columns,
                sort,
                None,
                &self.metadata,
                colors,
                "top",
            )
            .1
        } else {
            columns
                .sort_header(ui, fields, sort, colors, true)
                .map(GroupSort::File)
        };
        if let Some(column) = clicked {
            column.apply(self);
            self.focus_list = true;
        }
        ui.separator();
        columns
    }
    fn list_contents(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let Some(output) = self.draw_list(ui, colors, palette) else {
            return;
        };
        self.drop_targets.extend(output.targets);
        self.finish_listing(ui, output.actions, output.offset, &output.background);
        self.list_audio(output.play);
        self.list_copy_requests(ui.ctx());
        if let Some(column) = output.sort {
            column.apply(self);
            self.focus_list = true;
        }
    }

    // Apply measurements and worker results before virtualization. Anchor
    // correction must use the old row offsets even when both change together.
    fn prepare_list_viewport(&mut self, ui: &Ui) {
        let viewport = ui.available_size();
        let mut layout_changed = false;
        if viewport.x > 0.0 && viewport.y > 0.0 {
            let next = super::super::strip_height::ListLayoutMetrics::from_viewport(
                viewport,
                self.grouped_by_type(),
            );
            layout_changed = next != self.list_layout;
            self.list_layout = next;
        }
        let masonry_width = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(1.0);
        if (masonry_width - self.inline_masonry_width).abs() > 0.5 {
            self.inline_masonry_width = masonry_width;
            layout_changed |= self.inline_image_masonry_active();
        }
        let anchor = self.list_anchor();
        if self.inline_image_masonry_active() {
            self.gallery_previews.poll(ui.ctx());
            self.gallery_hover.poll(ui.ctx());
            if let Some((row_idx, row)) = self
                .list_rows
                .iter()
                .enumerate()
                .find(|(_, row)| row.masonry)
            {
                let content_top = self.list_offsets[row_idx] + row.content_offset();
                let scroll_y = self.location().map_or(0.0, |location| location.scroll);
                let unit = self.inline_masonry_unit.max(1.0);
                let local_offset = (scroll_y - content_top).max(0.0) / unit;
                let local_extent = ui.available_height().max(1.0) / unit;
                let prev_h = self.inline_masonry.height();
                let corrected = self
                    .inline_masonry
                    .prepare(ui.ctx(), local_offset, local_extent);
                layout_changed |=
                    corrected.is_some() || (self.inline_masonry.height() - prev_h).abs() > 0.01;
            }
        }
        if self.containers.poll(ui.ctx()) | self.previews.poll(ui.ctx()) | layout_changed {
            self.reconcile_selection();
            self.rebuild_list_offsets();
            self.restore_list_anchor_smooth(anchor);
        }
    }

    pub(in crate::file_manager) fn draw_list(
        &mut self,
        ui: &mut Ui,
        colors: WorkbenchColors,
        palette: &AppPalette,
    ) -> Option<ListOutput> {
        self.tick_metadata(ui.ctx());
        let columns = self.list_header(ui, colors);
        self.midi.render_feedback(ui, palette);
        self.prepare_list_viewport(ui);
        self.music_previews.poll(ui.ctx());
        self.video_previews.poll(ui.ctx());
        for id in strip_focus_ids() {
            ui.interact(
                ui.available_rect_before_wrap(),
                id,
                Sense::focusable_noninteractive(),
            );
        }
        let scroll = self.list_scroll(ui, ROW_HEIGHT);
        let Some(directory) = &self.directory else {
            let loading_visible = clip_ui::ui_ext::debounced_busy(
                ui.ctx(),
                Id::unique("fm_list_dir_loading"),
                self.pending.is_some(),
                clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
            );
            ui.allocate_ui_with_layout(
                ui.available_size().max(vec2(1.0, 120.0)),
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    if self.pending.is_some() {
                        if loading_visible {
                            ui.vertical_centered(|ui| {
                                ui.add(egui::Spinner::new().size(20.0));
                                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                                ui.label("Loading folder…");
                            });
                        }
                    } else {
                        clip_ui::ui_ext::empty_state(
                            ui,
                            Icon::Folder,
                            "Choose a folder or enter a path.",
                            None,
                            palette,
                        );
                    }
                },
            );
            return None;
        };
        let selected = self
            .index
            .and_then(|index| self.history.get(index))
            .map(|location| &location.selection);
        let mut actions = ListActions::for_browser(self);
        let can_edit = self.can_edit();
        let selection_count = self.selection_count();
        let background = actions.background(ui, can_edit, selection_count > 0);
        if self.visible.is_empty() {
            let (title, subtitle) = if self.search.applied.is_some() {
                ("No matching files.", None)
            } else if directory.entries.is_empty() {
                ("This folder is empty.", None)
            } else {
                (
                    "No visible items.",
                    Some("Enable hidden files to see this folder's contents."),
                )
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(background.rect), |ui| {
                clip_ui::ui_ext::empty_state(ui, Icon::Folder, title, subtitle, palette);
            });
        }
        let mut targets = Vec::new();
        #[cfg(feature = "docs")]
        let mut onscreen = Vec::new();
        let preview_paths = std::collections::BTreeSet::new();
        self.containers.protect(selected);
        let sort = self.list_sort();
        let grouped = self.grouped_by_type();
        let inline_masonry_active = self.inline_image_masonry_active();
        let masonry_unit = self.inline_masonry_unit.max(1.0);
        let check_color = crate::ui_ext::contrast_text_c32(colors.accent, None, palette);
        let mut previews = ListPreviews {
            selected,
            can_edit,
            selection_count,
            child_targets: Vec::new(),
            containers: &mut self.containers,
            container_paths: Default::default(),
            hidden: self.show_hidden,
            columns,
            midi: &mut self.midi,
            metadata_only: self.search.has_offline_results(),
            files: &mut self.previews,
            music: &mut self.music_previews,
            videos: &mut self.video_previews,
            selection: &mut self.music_selection,
            playback: &self.music,
            video_start: &mut self.video_start,
            decimation: self.video_timeline_decimation,
            can_request: self.pending.is_none(),
            paths: preview_paths,
            music_paths: Default::default(),
            visible_videos: Vec::new(),
            hovered_video: false,
            play: None,
        };
        let mut hash_priority = Vec::new();
        let metadata = &self.metadata;
        let search = &self.search;
        let group_sorts = &self.group_sorts;
        let images = &self.search.images;
        let answers = &self.search.answers;
        let mut answer_priority = Vec::new();
        let list_rows = &self.list_rows;
        let visible = &self.visible;
        let inline_masonry = &self.inline_masonry;
        let gallery_previews = &mut self.gallery_previews;
        let gallery_hover = &mut self.gallery_hover;
        let gallery_last_scroll_y = &mut self.gallery_last_scroll_y;
        let gallery_last_scroll_time = &mut self.gallery_last_scroll_time;
        let mut masonry_rendered = false;
        let mut masonry_retain_paths = std::collections::BTreeSet::new();
        let mut masonry_hovered_path = None;
        let output = media_rows(
            ui,
            scroll,
            &self.list_offsets,
            &self.list_groups,
            |ui, rect, family| {
                group_header(
                    ui,
                    rect,
                    Some(family),
                    columns.for_family(Some(family), metadata),
                    sort,
                    Some(group_sorts),
                    metadata,
                    colors,
                    "pinned",
                )
                .1
            },
            |ui, visual_index, rect| {
                let list_row = &list_rows[visual_index];
                let index = list_row.entries.start;
                let entry = &directory.entries[visible[index]];
                // A single family already has its columns set by list_header.
                let columns = if grouped {
                    columns.for_family(metadata.families.get(visible[index]).copied(), metadata)
                } else {
                    columns
                };
                previews.columns = columns;
                let (rect, clicked) = group_header(
                    ui,
                    rect,
                    list_row.group,
                    columns,
                    sort,
                    Some(group_sorts),
                    metadata,
                    colors,
                    "inline",
                );
                if list_row.masonry {
                    let grid_origin = pos2(
                        rect.left(),
                        rect.top() + super::super::strip_height::INLINE_MASONRY_PAD,
                    );
                    let visible_rect = rect.intersect(ui.clip_rect());
                    let min_units =
                        ((visible_rect.min.y - grid_origin.y) / masonry_unit - 2.0).max(0.0);
                    let max_units =
                        ((visible_rect.max.y - grid_origin.y) / masonry_unit + 2.0).max(min_units);
                    let tiles = inline_masonry.placements(min_units, max_units);
                    let retain_tiles =
                        inline_masonry.placements((min_units - 20.0).max(0.0), max_units + 20.0);
                    let mut priority: Vec<_> = tiles.iter().collect();
                    let center_y = visible_rect.center().y;
                    priority.sort_by(|a, b| {
                        let dist = |t: &&super::super::gallery::Placement| {
                            (grid_origin.y + t.y * masonry_unit - center_y).abs()
                        };
                        dist(a).total_cmp(&dist(b))
                    });
                    let paths: std::collections::BTreeSet<PathBuf> = priority
                        .iter()
                        .filter_map(|tile| {
                            visible
                                .get(list_row.entries.start + tile.index)
                                .map(|&i| directory.entries[i].path.clone())
                        })
                        .collect();
                    masonry_retain_paths = retain_tiles
                        .iter()
                        .filter_map(|tile| {
                            visible
                                .get(list_row.entries.start + tile.index)
                                .map(|&i| directory.entries[i].path.clone())
                        })
                        .collect();
                    masonry_rendered = true;
                    gallery_previews.retain(&masonry_retain_paths);

                    let current_scroll_y = visible_rect.min.y - grid_origin.y;
                    let now = ui.input(|i| i.time);
                    if (current_scroll_y - *gallery_last_scroll_y).abs() > 1.0 {
                        *gallery_last_scroll_y = current_scroll_y;
                        *gallery_last_scroll_time = now;
                    }
                    let dpi = ui.ctx().pixels_per_point();
                    let requests: Vec<_> = priority
                        .iter()
                        .filter_map(|tile| {
                            let idx = *visible.get(list_row.entries.start + tile.index)?;
                            super::gallery::thumbnails::Request::from_tile(
                                tile,
                                &directory.entries[idx],
                                masonry_unit,
                                dpi,
                            )
                        })
                        .collect();
                    let mut neighbors: Vec<_> = retain_tiles
                        .iter()
                        .filter(|tile| {
                            visible
                                .get(list_row.entries.start + tile.index)
                                .is_some_and(|&i| !paths.contains(&directory.entries[i].path))
                        })
                        .collect();
                    neighbors.sort_by(|a, b| {
                        let dist = |t: &&super::super::gallery::Placement| {
                            (grid_origin.y + t.y * masonry_unit - center_y).abs()
                        };
                        dist(a).total_cmp(&dist(b))
                    });
                    let neighbors: Vec<_> = neighbors
                        .into_iter()
                        .filter_map(|tile| {
                            let idx = *visible.get(list_row.entries.start + tile.index)?;
                            super::gallery::thumbnails::Request::from_tile(
                                tile,
                                &directory.entries[idx],
                                masonry_unit,
                                dpi,
                            )
                        })
                        .collect();
                    super::gallery::thumbnails::schedule(
                        gallery_previews,
                        ui.ctx(),
                        &requests,
                        &neighbors,
                        now - *gallery_last_scroll_time,
                    );

                    for tile in &tiles {
                        let Some(&entry_idx) = visible.get(list_row.entries.start + tile.index)
                        else {
                            continue;
                        };
                        let entry = &directory.entries[entry_idx];
                        let tile_rect = Rect::from_min_size(
                            grid_origin + vec2(tile.x as f32 * masonry_unit, tile.y * masonry_unit),
                            vec2(
                                (tile.width as f32 * masonry_unit - 2.0).max(1.0),
                                (tile.height as f32 * masonry_unit - 2.0).max(1.0),
                            ),
                        );
                        let response = ui.interact(
                            tile_rect,
                            Id::unique(("inline_masonry_tile", &entry.path)),
                            Sense::click_and_drag(),
                        );
                        let marked = selected.is_some_and(|s| s.contains(&entry.path));
                        let preview =
                            if entry.is_photo() && masonry_retain_paths.contains(&entry.path) {
                                Some(&mut *gallery_previews)
                            } else {
                                None
                            };
                        super::gallery::paint_gallery_tile(
                            ui,
                            &response,
                            entry,
                            marked,
                            colors,
                            check_color,
                            preview,
                            Some(&mut *gallery_hover),
                            &mut masonry_hovered_path,
                        );
                        if !super::popup_open(ui.ctx()) {
                            search.result_hover(&response, entry);
                        }
                        actions.row(ui, &response, entry, selected, can_edit, selection_count);
                    }
                    return clicked;
                }
                if list_row.side_by_side {
                    previews.side_by_side_row(
                        ui,
                        rect,
                        &directory.entries,
                        &visible[list_row.entries.clone()],
                        colors,
                        &mut actions,
                    );
                    return clicked;
                }
                let marked = selected.is_some_and(|paths| paths.contains(&entry.path));
                let (rect, detail) = search.result_row(ui, rect, entry, colors);
                let (mut response, engaged) =
                    previews.row(ui, rect, entry, marked, colors, palette, &mut actions);
                if let Some(detail) = detail {
                    response = response.union(detail);
                }
                metadata.paint_cells(ui, columns, rect, entry, colors);
                hash_priority.push(entry.path.clone());
                images.paint_cell(ui, columns, rect, entry, colors);
                answers.paint_cells(
                    ui,
                    columns,
                    rect,
                    entry,
                    usize::from(images.active()),
                    colors,
                );
                answer_priority.push(visible[index]);
                #[cfg(feature = "docs")]
                if ui.clip_rect().intersects(rect) {
                    onscreen.push(visible[index]);
                }
                if entry.directory && ui.is_enabled() {
                    targets.push((response.rect.intersect(ui.clip_rect()), entry.path.clone()));
                }
                if engaged {
                    actions.selection = Some((entry.path.clone(), false, false));
                } else if search.is_offline(&entry.path) {
                    actions.unavailable_row(ui, &response, entry, selected);
                } else {
                    actions.row(ui, &response, entry, selected, can_edit, selection_count);
                }
                clicked
            },
        );
        self.search.images.prioritize(hash_priority);
        self.search.answers.priority = answer_priority;
        if masonry_rendered {
            self.gallery_previews.retain(&masonry_retain_paths);
            self.gallery_hover.retain(masonry_hovered_path.as_deref());
        } else if inline_masonry_active {
            self.gallery_previews
                .retain(&std::collections::BTreeSet::new());
            self.gallery_hover.retain(None);
        } else {
            self.gallery_previews.retire();
            self.gallery_hover.retain(None);
        }
        if previews.paths.is_empty() {
            previews.files.retire();
        } else {
            previews.files.retain(&previews.paths);
        }
        previews.music.finish_music(&previews.music_paths);
        previews
            .videos
            .finish_frame(&previews.visible_videos, previews.hovered_video, ui.ctx());
        previews
            .containers
            .finish_frame(&mut previews.container_paths);
        let play = previews.play.take();
        targets.append(&mut previews.child_targets);
        Some(ListOutput {
            actions,
            background,
            offset: output.state.clamped_offset().y,
            #[cfg(feature = "docs")]
            onscreen,
            targets,
            play,
            sort: output.inner,
        })
    }

    fn list_copy_requests(&mut self, ctx: &egui::Context) {
        if let Some(kind) = self.video_previews.copy_clip.take() {
            self.copy_video_range(ctx, kind);
        }
        if let Some(frame) = self.video_previews.copy_frame.take() {
            self.preview_copies
                .start(ctx, move |cancel| frame.copy(cancel));
        }
        if std::mem::take(&mut self.previews.text_selection.copy) {
            self.copy_text_range(ctx);
        }
        if self.previews.pdf_pages.selection.requested.is_some() {
            self.copy_pdf_pages(ctx);
        }
    }

    fn list_audio(&mut self, play: Option<(PathBuf, f32)>) {
        if std::mem::take(&mut self.previews.multisample.started) {
            self.music.stop();
            self.midi.stop();
        }
        if let Some((path, revision, document, time)) = self.midi.queued.take() {
            self.previews.multisample.clear();
            self.music.stop();
            self.midi.play(path, revision, document, time, None);
        }
        if let Some((path, time)) = play {
            self.previews.multisample.clear();
            self.midi.stop();
            let guard = self.search_source_guard(&path);
            self.music.play_from(path, guard, time);
        }
    }
}

#[derive(Clone, Copy)]
enum GroupSort {
    Page(
        super::super::sorting::Category,
        super::super::metadata::Field,
    ),
    Columns(
        super::super::sorting::Category,
        super::super::metadata::ColumnEdit,
    ),
    File(super::super::sorting::Column),
    GroupFile(
        super::super::sorting::Category,
        super::super::sorting::Column,
    ),
    Metadata(
        super::super::sorting::Category,
        super::super::metadata::Field,
    ),
}
impl GroupSort {
    fn apply(self, manager: &mut FileManager) {
        let scroll = manager.location().map_or(0.0, |location| location.scroll);
        let anchor = if matches!(self, Self::File(_)) {
            manager.sort_anchor()
        } else {
            None
        };
        let was_grouped = manager.grouped_by_type();
        let group_family = match self {
            Self::GroupFile(family, _) | Self::Metadata(family, _) => Some(family),
            Self::Page(..) | Self::Columns(..) | Self::File(_) => None,
        };
        let header_before = group_family.and_then(|family| manager.group_offset(family));
        match self {
            Self::Page(family, field) => {
                manager.metadata.column_focus.insert(family, field);
                return;
            }
            Self::Columns(family, edit) => return manager.edit_columns(family, edit),
            Self::File(column) => manager.sort_by(column),
            Self::GroupFile(family, column) => manager.sort_group_by(family, column),
            Self::Metadata(family, field) => {
                manager.group_sorts.remove(&family);
                manager.metadata.toggle_sort(family, field);
                if field == super::super::metadata::Field::Filename {
                    // The menu always selects ascending Name, even when the
                    // group's default is extension order.
                    if manager.single_family.is_some() {
                        manager.sort = Default::default();
                    } else {
                        manager.group_sorts.insert(family, Default::default());
                    }
                }
                manager.finish_sort();
            }
        }
        // Preserve viewport anchoring when switching Name <-> Type, keep clicked
        // group headers aligned under the pointer when group sizes shift, and
        // preserve raw scroll otherwise. Never jump to reveal offscreen selection.
        if matches!(self, Self::File(_)) && was_grouped != manager.grouped_by_type() {
            if let Some(location) = manager.location_mut() {
                location.scroll = scroll;
            }
            manager.restore_list_anchor(anchor);
            manager.restore_scroll = true;
        } else if let (Some(before), Some(after)) = (
            header_before,
            group_family.and_then(|family| manager.group_offset(family)),
        ) {
            if let Some(location) = manager.location_mut() {
                location.scroll = (scroll + (after - before)).max(0.0);
            }
        } else if let Some(location) = manager.location_mut() {
            location.scroll = scroll;
        }
        manager.reveal_selection = false;
    }
}
impl MetadataColumns {
    fn pager(
        &self,
        ui: &mut Ui,
        rect: Rect,
        colors: WorkbenchColors,
    ) -> Option<super::super::metadata::Field> {
        let fields = &self.fields[..self.total];
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            format!("{}–{} / {}", self.first + 1, self.end, self.total),
            FontId::proportional(13.0),
            colors.text_secondary,
        );
        let mut clicked = None;
        for (x, icon, label, field) in [
            (
                rect.left() + 14.0,
                Icon::ArrowLeft,
                "Previous columns",
                fields[..self.first].last(),
            ),
            (
                rect.right() - 14.0,
                Icon::ArrowRight,
                "Next columns",
                fields.get(self.end),
            ),
        ] {
            let center = pos2(x, rect.center().y);
            let Some(&field) = field else {
                icon.paint(
                    ui.painter(),
                    Rect::from_center_size(center, vec2(13.0, 13.0)),
                    colors.text_muted,
                );
                continue;
            };
            let button = egui::Button::image(icon.image(14.0).alt_text(label))
                .small()
                .image_tint_follows_text_color(true);
            let response = ui
                .push_id(label, |ui| {
                    ui.place(Rect::from_center_size(center, vec2(26.0, 22.0)), button)
                })
                .inner;
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            if response.on_hover_text(label).clicked() {
                clicked = Some(field);
            }
        }
        clicked
    }
}

fn group_title(
    ui: &mut Ui,
    title: Rect,
    family: super::super::sorting::Category,
    columns: ListColumns,
    metadata: &super::super::metadata::Metadata,
    colors: WorkbenchColors,
) -> Option<GroupSort> {
    let menu = Rect::from_min_max(
        pos2(title.right() - 96.0, title.top()),
        title.right_bottom(),
    );
    let mut end = menu.left();
    use super::super::metadata::ColumnAction;
    let mut action = metadata
        .column_menu(ui, menu, family)
        .map(|action| match action {
            ColumnAction::Edit(edit) => GroupSort::Columns(family, edit),
            ColumnAction::Sort(field) => GroupSort::Metadata(family, field),
        });
    if let Some(page) = columns.metadata.filter(|m| m.first > 0 || m.end < m.total) {
        let pager = Rect::from_min_max(
            pos2(end - 140.0, title.top()),
            menu.left_bottom() - vec2(8.0, 0.0),
        );
        end = pager.left();
        if let Some(field) = page.pager(ui, pager, colors) {
            action = Some(GroupSort::Page(family, field));
        }
    }
    let mut label = family.label().to_owned();
    if let Some((field, descending)) = metadata.sort(family)
        && !columns.metadata_fields().contains(&field)
    {
        label.push_str(&format!(
            " · {} {}",
            field.label(),
            if descending { "↓" } else { "↑" }
        ));
    }
    if metadata.has_progress(family) {
        label.push_str(" · ");
        label.push_str(&metadata.status(family));
    }
    paint_text(
        ui,
        title,
        8.0,
        end - title.left() - 14.0,
        &label,
        colors.text_primary,
    );
    action
}

#[expect(
    clippy::too_many_arguments,
    reason = "Group header renderer receives geometry, family, columns, sort state, and theme context explicitly"
)]
fn group_header(
    ui: &mut Ui,
    rect: Rect,
    family: Option<super::super::sorting::Category>,
    columns: ListColumns,
    sort: Option<super::super::sorting::Sort>,
    group_sorts: Option<
        &std::collections::HashMap<super::super::sorting::Category, super::super::sorting::Sort>,
    >,
    metadata: &super::super::metadata::Metadata,
    colors: WorkbenchColors,
    id_salt: &'static str,
) -> (Rect, Option<GroupSort>) {
    let Some(family) = family else {
        return (rect, None);
    };
    let content = Rect::from_min_max(
        pos2(rect.left(), rect.top() + GROUP_HEADER_HEIGHT),
        rect.max,
    );
    let rect = Rect::from_min_max(rect.min, pos2(rect.right(), content.top()));
    if !rect.intersect(ui.clip_rect()).is_positive() {
        return (content, None);
    }
    ui.painter().rect_filled(rect, 0.0, colors.recessed);
    let title = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 24.0));
    let header = Rect::from_min_max(pos2(rect.left(), title.bottom()), rect.max);
    let file_sort = if let Some(group_sorts) = group_sorts {
        metadata.sort(family).map_or_else(
            || {
                Some(
                    group_sorts
                        .get(&family)
                        .copied()
                        .unwrap_or_else(|| super::super::sorting::default_group_sort(family)),
                )
            },
            |_| None,
        )
    } else {
        metadata.sort(family).map_or(sort, |_| None)
    };
    let show_type = group_sorts.is_some() && family != super::super::sorting::Category::Folder;
    let clicked = ui
        .push_id(("family_header", family, id_salt), |ui| {
            let action = group_title(ui, title, family, columns, metadata, colors);
            let file = columns
                .sort_header(ui, header, file_sort, colors, show_type)
                .map(|column| {
                    if group_sorts.is_some() {
                        GroupSort::GroupFile(family, column)
                    } else {
                        GroupSort::File(column)
                    }
                });
            metadata
                .paint_header(ui, columns, header, family, colors)
                .map(|field| GroupSort::Metadata(family, field))
                .or(file)
                .or(action)
        })
        .inner;
    (content, clicked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::{
        BrowserView, Navigation, filesystem,
        metadata::Field,
        sorting::{Category, Column},
    };

    fn list_frame(
        manager: &mut FileManager,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        clip_ui::test_support::run_frame(
            ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 400.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        manager.list_contents(
                            ui,
                            WorkbenchColors::from_palette(&AppPalette::default()),
                            &AppPalette::default(),
                        )
                    })
                });
            },
        )
    }

    fn click(
        manager: &mut FileManager,
        ctx: &egui::Context,
        point: egui::Pos2,
        button: egui::PointerButton,
    ) {
        for pressed in [true, false] {
            list_frame(
                manager,
                ctx,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
    }

    fn heading_position(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text)
                    if text.galley.text().starts_with(label)
                        && shape.clip_rect.contains(text.pos) =>
                {
                    Some(text.pos)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing visible heading {label}"))
    }

    #[test]
    fn ungrouped_list_draws_without_classifying_preview_fixtures() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("preview.txt"), "one line").unwrap();
        let mut manager = FileManager {
            pending: None,
            directory: Some(filesystem::read_directory(root.path(), &false.into()).unwrap()),
            visible: vec![0],
            ..Default::default()
        };
        // Documentation strips and benchmarks provide the entries in display
        // order. There is no type sort or metadata lookup before drawing.
        manager.rebuild_list_offsets();
        let output = list_frame(&mut manager, &egui::Context::default(), vec![]);
        assert!(manager.metadata.families.is_empty());
        heading_position(&output, "preview.txt");
    }

    #[test]
    fn package_and_world_folder_targets_browse_without_opening_the_viewer() {
        for (name, marker) in [
            ("World", "level.dat"),
            ("Art.pxd", "metadata.info"),
            ("Art.pxm", "document/info"),
            ("Array.zarr", ".zarray"),
        ] {
            let root = tempfile::tempdir().unwrap();
            let path = root.path().join(name);
            let marker = path.join(marker);
            std::fs::create_dir_all(marker.parent().unwrap()).unwrap();
            std::fs::write(&marker, b"{}").unwrap();
            if name == "World" {
                std::fs::create_dir(path.join("region")).unwrap();
            }
            let mut manager = FileManager {
                pending: None,
                ..Default::default()
            };
            let dir =
                filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                    .unwrap();
            assert!(
                dir.entries[0].is_document_package() || dir.entries[0].is_minecraft(),
                "{name}"
            );
            manager.commit(dir, Navigation::New);
            let ctx = egui::Context::default();
            let output = list_frame(&mut manager, &ctx, vec![]);
            let point = heading_position(&output, "Open folder") + vec2(9., 4.);
            click(&mut manager, &ctx, point, egui::PointerButton::Primary);
            assert_eq!(
                manager.pending.as_ref().map(|r| &r.path),
                Some(&path),
                "{name}"
            );
            assert!(manager.open_file.is_none() && manager.document_start.is_none());
        }
    }

    #[test]
    fn compare_context_menu_uses_both_selected_file_rows() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("base.svg");
        let revised = root.path().join("revised.svgz");
        std::fs::write(&base, b"placeholder").unwrap();
        std::fs::write(&revised, b"placeholder").unwrap();
        let mut manager = FileManager {
            pending: None,
            ..FileManager::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.select(base.clone());
        assert!(manager.comparable_selection().is_none());
        manager.select_with(revised.clone(), true, false);

        let ctx = egui::Context::default();
        let output = list_frame(&mut manager, &ctx, Vec::new());
        let row = heading_position(&output, "base.svg") + vec2(4.0, 6.0);
        click(&mut manager, &ctx, row, egui::PointerButton::Secondary);
        let output = list_frame(&mut manager, &ctx, Vec::new());
        let action = heading_position(&output, "Compare") + vec2(8.0, 7.0);
        click(&mut manager, &ctx, action, egui::PointerButton::Primary);

        assert_eq!(
            manager.compare_files.take(),
            Some([base.clone(), revised.clone()])
        );
        assert_eq!(manager.selected_paths(), [base, revised]);
        assert!(manager.open_file.is_none());
    }

    #[test]
    fn returning_from_a_short_folder_restores_list_offset_on_the_first_frame() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Engineering");
        let rf = path.join("RF measurements");
        let packets = path.join("Packet captures");
        std::fs::create_dir_all(&rf).unwrap();
        std::fs::create_dir_all(&packets).unwrap();
        for index in 0..40 {
            std::fs::create_dir(path.join(format!("folder-{index:02}"))).unwrap();
        }
        for child in [&rf, &packets] {
            for index in 0..5 {
                std::fs::create_dir(child.join(format!("child-{index}"))).unwrap();
            }
        }
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let read = |path: &std::path::Path| filesystem::read_directory(path, &cancel).unwrap();
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        let ctx = egui::Context::default();
        manager.commit(read(&path), Navigation::New);
        manager.location_mut().unwrap().scroll = 420.0;
        let parent = list_frame(&mut manager, &ctx, vec![]);
        let before = heading_position(&parent, "folder-05");
        for child in [&rf, &packets] {
            manager.commit(read(child), Navigation::New);
            list_frame(&mut manager, &ctx, vec![]);
            manager.commit(read(&path), Navigation::History(0));
            for _ in 0..3 {
                let restored = list_frame(&mut manager, &ctx, vec![]);
                assert_eq!(heading_position(&restored, "folder-05"), before);
                assert_eq!(manager.location().unwrap().scroll, 420.0);
            }
        }
    }

    #[test]
    fn brush_family_shows_and_sorts_library_counts() {
        use std::io::Write;
        use std::time::{Duration, Instant};

        const VBR: &[u8] = b"GIMP-VBR\n1.0\nRound\n10\n20\n0.7\n1\n0\n";
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        std::fs::write(path.join("zulu.vbr"), VBR).unwrap();
        std::fs::write(path.join("broken.afbrushes"), b"invalid brush pack").unwrap();
        let mut bundle =
            zip::ZipWriter::new(std::fs::File::create(path.join("alpha.bundle")).unwrap());
        for name in ["first.vbr", "second.vbr"] {
            bundle
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            bundle.write_all(VBR).unwrap();
        }
        bundle.finish().unwrap();
        std::fs::write(path.join("notes.txt"), "Mixed listing").unwrap();

        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(path, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
            Navigation::New,
        );
        manager.sort_by(Column::Type);
        assert!(
            manager
                .list_groups
                .iter()
                .any(|(_, family)| *family == Category::Brushes)
        );

        let ctx = egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(5);
        let output = loop {
            let output = list_frame(&mut manager, &ctx, vec![]);
            if manager
                .metadata
                .status(Category::Brushes)
                .starts_with("Metadata 3/3")
            {
                break output;
            }
            assert!(Instant::now() < deadline, "brush counts did not complete");
            std::thread::sleep(Duration::from_millis(5));
        };
        heading_position(&output, "Brushes");
        let point = heading_position(&output, "Brush count") + vec2(10.0, 7.0);
        click(&mut manager, &ctx, point, egui::PointerButton::Primary);
        assert_eq!(
            manager.metadata.sort(Category::Brushes),
            Some((Field::BrushCount, false))
        );
        let entries = &manager.directory.as_ref().unwrap().entries;
        let brush_cells: Vec<_> = manager
            .visible
            .iter()
            .map(|&index| &entries[index])
            .filter(|entry| entry.is_brush())
            .map(|entry| {
                (
                    entry.name.as_str(),
                    manager.metadata.cell(entry, Field::BrushCount),
                )
            })
            .collect();
        assert_eq!(
            brush_cells,
            [
                ("zulu.vbr", "1"),
                ("alpha.bundle", "2"),
                ("broken.afbrushes", "Unavailable"),
            ]
        );
    }

    #[test]
    fn family_headers_stick_switch_and_remain_clickable_without_sorting_type_in_single_family() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..20 {
            std::fs::write(root.path().join(format!("track-{index:02}.wav")), "fixture").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        assert_eq!(manager.single_family, Some(Category::Audio));
        let ctx = egui::Context::default();
        for view in [BrowserView::List, BrowserView::Columns] {
            manager.set_view(view);
            manager.location_mut().unwrap().scroll = 450.0;
            manager.restore_scroll = true;
            let output = list_frame(&mut manager, &ctx, vec![]);
            assert!(manager.list_groups.is_empty());
            let names = output.shapes.iter().filter(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Name")).count();
            assert_eq!(
                names, 1,
                "one header replaces the generic and family header pair"
            );
            assert!(!output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Type")));
            heading_position(&output, "Audio");
            let point = heading_position(&output, "Duration") + vec2(10.0, 7.0);
            let before = manager.location().unwrap().scroll;
            click(&mut manager, &ctx, point, egui::PointerButton::Primary);
            assert_eq!(
                manager.metadata.sort(Category::Audio).map(|sort| sort.0),
                Some(Field::Duration)
            );
            assert_eq!(manager.location().unwrap().scroll, before);
        }
        for index in 0..20 {
            std::fs::write(root.path().join(format!("photo-{index:02}.png")), "fixture").unwrap();
        }
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::Refresh,
        );
        manager.sort_by(Column::Type);
        assert_eq!(manager.single_family, None);
        assert_eq!(manager.list_groups.len(), 2);
        manager.location_mut().unwrap().scroll = manager.list_offsets[5] + 13.0;
        manager.restore_scroll = true;
        let output = list_frame(&mut manager, &ctx, vec![]);
        let before = manager.metadata.sort(Category::Audio);
        let offset = manager.location().unwrap().scroll;
        let point = heading_position(&output, "Duration") + vec2(10.0, 7.0);
        click(&mut manager, &ctx, point, egui::PointerButton::Primary);
        assert_ne!(
            manager.metadata.sort(Category::Audio),
            before,
            "pinned header must receive the sort click"
        );
        assert_eq!(manager.location().unwrap().scroll, offset);
        assert_eq!(
            manager.selection_count(),
            0,
            "header clicks must not select the covered row"
        );
        let mut previous_top = None;
        for (index, label) in [(5, "Audio"), (10, "Audio"), (25, "Images")] {
            manager.location_mut().unwrap().scroll = manager.list_offsets[index] + 13.0;
            manager.restore_scroll = true;
            let output = list_frame(&mut manager, &ctx, vec![]);
            let top = heading_position(&output, label).y;
            if let Some(previous) = previous_top {
                assert_eq!(top, previous);
            }
            previous_top = Some(top);
        }
    }

    #[test]
    fn metadata_pages_keep_filename_and_all_sort_labels_readable() {
        let ctx = egui::Context::default();
        let _ = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                use crate::file_manager::metadata::{Choices, ColumnEdit, Field, Metadata};
                let mut metadata = Metadata::default();
                let mut choices = Choices::default();
                for &family in Category::ALL {
                    for &field in family
                        .fields()
                        .iter()
                        .chain(Field::UNIVERSAL)
                        .filter(|f| f.opt_in())
                    {
                        choices.edit(family, ColumnEdit::Show(field, true));
                    }
                }
                metadata.set_choices(&choices);
                for family in Category::ALL
                    .iter()
                    .copied()
                    .filter(|f| !f.fields().is_empty())
                {
                    let visible = metadata.visible_fields(family).collect::<Vec<_>>();
                    for width in [510.0, 635.0, 844.0, 1120.0, 1900.0, 3640.0] {
                        let header = Rect::from_min_size(pos2(8.0, 40.0), vec2(width, ROW_HEIGHT));
                        let plain = ListColumns::new(header);
                        let mut offset = 0;
                        while offset < visible.len() {
                            metadata.column_focus.insert(family, visible[offset]);
                            let columns = plain.for_family(Some(family), &metadata);
                            let page = columns.metadata.unwrap();
                            assert_eq!(page.first, offset);
                            assert!(page.end > offset);
                            assert!(columns.name_end() - header.left() >= 130.0);
                            for (index, field) in columns.metadata_fields().iter().enumerate() {
                                let cell = columns.metadata_cell(header, index).unwrap();
                                let label = ui
                                    .painter()
                                    .layout_no_wrap(
                                        field.label().to_owned(),
                                        FontId::proportional(14.0),
                                        Color32::WHITE,
                                    )
                                    .size()
                                    .x;
                                assert!(
                                    cell.width() >= label + 22.0,
                                    "{family:?} {field:?} at {width} needs {}, has {}",
                                    label + 22.0,
                                    cell.width()
                                );
                                assert!(cell.right() <= columns.size);
                            }
                            offset = page.end;
                        }
                    }
                }
            })
        });
    }

    fn group_harness(
        name: &str,
        family: Category,
    ) -> (
        tempfile::TempDir,
        egui_kittest::Harness<'static, FileManager>,
    ) {
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(name), "fixture").unwrap();
        manager.commit(
            filesystem::read_directory(root.path(), &false.into()).unwrap(),
            Navigation::New,
        );
        assert_eq!(manager.single_family, Some(family));
        let harness = egui_kittest::Harness::builder()
            .with_context_setup(clip_ui::ui_ext::configure_workbench_style)
            .with_size([540.0, 340.0])
            .build_ui_state(
                |ui, manager: &mut FileManager| {
                    manager.list_header(ui, WorkbenchColors::from_palette(&AppPalette::default()));
                },
                manager,
            );
        (root, harness)
    }

    #[test]
    fn paging_a_narrow_group_keeps_sort_and_does_not_change_preferences() {
        use egui_kittest::kittest::Queryable;
        let family = Category::VectorDesign;
        let (_root, mut ui) = group_harness("design.eps", family);
        ui.get_by_label("Artboards").click();
        ui.run();
        assert_eq!(
            ui.state().metadata.sort(family),
            Some((Field::Artboards, false))
        );
        ui.get_by_label("Next columns").click();
        ui.run();
        assert!(ui.query_by_label("Artboards").is_none());
        assert_eq!(
            ui.state().metadata.sort(family),
            Some((Field::Artboards, false))
        );
        ui.get_by_label("Previous columns").click();
        ui.run();
        ui.get_by_label("Artboards").click();
        ui.run();
        assert_eq!(
            ui.state().metadata.sort(family),
            Some((Field::Artboards, true))
        );
        assert!(
            ui.state()
                .metadata
                .visible_fields(family)
                .eq(family.fields().iter().copied())
        );
    }

    #[test]
    fn filtered_columns_can_sort_another_page_without_hiding_anything() {
        use egui_kittest::kittest::Queryable;
        let family = Category::VectorDesign;
        let (_root, mut ui) = group_harness("design.eps", family);
        assert!(ui.query_by_label("Page width").is_none());
        ui.get_by_label("Columns").click();
        ui.run();
        ui.get_by_role(egui::Role::TextInput).click();
        ui.run();
        ui.get_by_role(egui::Role::TextInput)
            .type_text("page width");
        ui.run();
        ui.get_by_label("Sort").click();
        ui.run();
        assert_eq!(
            ui.state().metadata.sort(family),
            Some((Field::PaperWidth, false))
        );
        assert!(ui.query_by_label("Page width").is_some());
        ui.get_by_label("Columns").click();
        ui.run();
        ui.get_by_label("Reverse").click();
        ui.run();
        assert_eq!(
            ui.state().metadata.sort(family),
            Some((Field::PaperWidth, true))
        );
        assert!(
            ui.state()
                .metadata
                .visible_fields(family)
                .eq(family.fields().iter().copied())
        );
    }

    #[test]
    fn columns_menu_can_hide_the_last_field_and_restore_the_group() {
        use egui_kittest::kittest::Queryable;
        let (_root, mut ui) = group_harness("ink.vbr", Category::Brushes);
        ui.get_by_label("Brush count").click();
        ui.run();
        assert_eq!(
            ui.state().metadata.sort(Category::Brushes),
            Some((Field::BrushCount, false))
        );
        ui.get_by_label("Columns").click();
        ui.run();
        let visible = ui
            .state()
            .metadata
            .visible_fields(Category::Brushes)
            .collect::<Vec<_>>();
        for field in visible {
            ui.get_by_role_and_label(egui::Role::CheckBox, field.label())
                .click();
            ui.run();
        }
        assert_eq!(
            ui.state()
                .metadata
                .visible_fields(Category::Brushes)
                .count(),
            0
        );
        assert!(ui.state().metadata.sort(Category::Brushes).is_none());
        ui.get_by_label("Reset columns").click();
        ui.run();
        assert_eq!(
            ui.state().metadata.visible_fields(Category::Brushes).next(),
            Some(Field::BrushCount)
        );
    }

    #[test]
    fn filename_reset_is_idempotent_and_preserves_selection_and_viewport() {
        let root = tempfile::tempdir().unwrap();
        for name in [
            "track10.wav",
            "track2.wav",
            "track1.wav",
            "track20.wav",
            "track03.wav",
        ] {
            std::fs::write(root.path().join(name), "fixture").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        for view in [BrowserView::List, BrowserView::Columns] {
            manager.commit(
                filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                    .unwrap(),
                Navigation::New,
            );
            manager.set_view(view);
            manager.sort_by(Column::Name);
            manager.select(root.path().join("track2.wav"));
            manager.location_mut().unwrap().scroll = 151.0;
            for _ in 0..3 {
                GroupSort::Metadata(Category::Audio, Field::Filename).apply(&mut manager);
                let names = manager
                    .visible
                    .iter()
                    .map(|&index| {
                        manager.directory.as_ref().unwrap().entries[index]
                            .name
                            .as_str()
                    })
                    .collect::<Vec<_>>();
                assert_eq!(
                    names,
                    [
                        "track1.wav",
                        "track2.wav",
                        "track03.wav",
                        "track10.wav",
                        "track20.wav"
                    ]
                );
                assert_eq!(manager.location().unwrap().scroll, 151.0);
                assert_eq!(manager.selected_paths(), [root.path().join("track2.wav")]);
                assert!(!manager.sort.descending);
                assert!(manager.metadata.sort(Category::Audio).is_none());
            }
        }
        std::fs::write(root.path().join("photo.png"), "fixture").unwrap();
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::Refresh,
        );
        manager.sort_by(Column::Type);
        manager
            .metadata
            .toggle_sort(Category::Audio, Field::Duration);
        for _ in 0..2 {
            GroupSort::Metadata(Category::Audio, Field::Filename).apply(&mut manager);
            assert_eq!(
                manager.sort.column,
                Column::Type,
                "mixed-folder reset retains type grouping"
            );
            assert!(manager.metadata.sort(Category::Audio).is_none());
        }
    }

    #[test]
    fn media_summaries_yield_to_short_filenames_in_narrow_headers() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("harbor.ics"), "fixture").unwrap();
        let directory =
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let entry = &directory.entries[0];
        let ctx = egui::Context::default();
        for width in [95.0, 130.0, 260.0] {
            let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        media_header(
                            ui,
                            Rect::from_min_size(pos2(10.0, 10.0), vec2(width, ROW_HEIGHT)),
                            entry,
                            Some("5 events · UTC (2 shown) · additional summary".into()),
                            None,
                            WorkbenchColors::from_palette(&AppPalette::default()),
                        );
                    })
                });
            });
            let name = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == entry.name => {
                        Some((shape.clip_rect, text))
                    }
                    _ => None,
                })
                .unwrap();
            assert!(
                name.0
                    .contains_rect(Rect::from_min_size(name.1.pos, name.1.galley.size())),
                "filename clipped at width {width}"
            );
        }
    }

    #[test]
    fn typed_columns_reserve_and_paint_size_and_modified_for_every_metadata_family() {
        let root = tempfile::tempdir().unwrap();
        for name in [
            "sound.wav",
            "photo.png",
            "movie.mp4",
            "book.pdf",
            "patch.vcv",
            "strip.vcvss",
        ] {
            std::fs::write(root.path().join(name), "fixture").unwrap();
        }
        let directory =
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let ctx = egui::Context::default();
        for entry in &directory.entries {
            let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let header = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, ROW_HEIGHT));
                        let columns = ListColumns::new(header).for_family(
                            Some(super::super::super::sorting::family(entry)),
                            &Default::default(),
                        );
                        let last = columns.metadata_fields().len() - 1;
                        assert!(
                            columns.metadata_cell(header, last).unwrap().right() <= columns.size
                        );
                        let colors = WorkbenchColors::from_palette(&AppPalette::default());
                        columns.sort_header(ui, header, None, colors, true);
                        columns.paint(
                            ui,
                            header.translate(vec2(0.0, 40.0)),
                            "12 KiB",
                            "2026-11-14",
                            colors.text_primary,
                        );
                    })
                });
            });
            for expected in ["Size", "Modified", "12 KiB", "2026-11-14"] {
                assert!(output.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == expected)), "missing {expected} for {}", entry.name);
            }
        }
    }

    #[test]
    fn family_header_sort_preserves_rendered_scroll_with_an_offscreen_selection() {
        let root = tempfile::tempdir().unwrap();
        for index in 0..80 {
            std::fs::write(root.path().join(format!("track-{index:02}.wav")), "fixture").unwrap();
        }
        let directory =
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(directory, Navigation::New);
        manager.select(root.path().join("track-00.wav"));
        for view in [BrowserView::List, BrowserView::Columns] {
            manager.set_view(view);
            manager.sort_by(Column::Type);
            for sort in [
                GroupSort::Metadata(Category::Audio, Field::Duration),
                GroupSort::Metadata(Category::Audio, Field::Duration),
                GroupSort::Metadata(Category::Audio, Field::Filename),
                GroupSort::File(Column::Size),
            ] {
                manager.location_mut().unwrap().scroll = 1377.0;
                sort.apply(&mut manager);
                assert_eq!(manager.location().unwrap().scroll, 1377.0);
                assert!(manager.restore_scroll);
                assert!(!manager.reveal_selection);
                let ctx = egui::Context::default();
                let mut rendered_scroll = None;
                let _ = clip_ui::test_support::run_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 320.0))),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.root_ui(|ui| {
                            egui::CentralPanel::default().show(ui, |ui| {
                                let height = *manager.list_offsets.last().unwrap();
                                let output = manager
                                    .list_scroll(ui, ROW_HEIGHT)
                                    .show(ui, |ui| ui.set_min_height(height));
                                rendered_scroll = Some(output.state.clamped_offset().y);
                            })
                        });
                    },
                );
                assert_eq!(rendered_scroll, Some(1377.0));
                assert_eq!(manager.selected_paths(), [root.path().join("track-00.wav")]);
            }
        }
    }

    #[test]
    fn vcv_rack_group_header_paints_custom_sort_headers_and_sorts_rows() {
        let root = tempfile::tempdir().unwrap();
        let write_patch = |name: &str, mods: usize, cables: usize, rows: i32| {
            let modules = (0..mods)
                .map(|i| {
                    serde_json::json!({
                        "id": i + 1,
                        "plugin": "Fundamental",
                        "model": "VCO",
                        "pos": [i * 10, i as i32 % rows],
                    })
                })
                .collect::<Vec<_>>();
            let cable_list = (0..cables)
                .map(|i| {
                    serde_json::json!({
                        "id": i + 1,
                        "outputModuleId": 1,
                        "outputId": 0,
                        "inputModuleId": 1,
                        "inputId": 0,
                    })
                })
                .collect::<Vec<_>>();
            std::fs::write(
                root.path().join(name),
                serde_json::to_vec(&serde_json::json!({
                    "version": "2.6.0",
                    "modules": modules,
                    "cables": cable_list,
                }))
                .unwrap(),
            )
            .unwrap();
        };
        write_patch("alpha.vcv", 8, 2, 1);
        write_patch("beta.vcv", 2, 12, 2);
        write_patch("gamma.vcv", 5, 6, 3);
        std::fs::write(
            root.path().join("delta.vcvss"),
            serde_json::to_vec(&serde_json::json!({
                "stripVersion": 1,
                "leftModules": [{ "id": 1, "plugin": "Fundamental", "model": "VCO" }],
                "rightModules": [
                    { "id": 2, "plugin": "Fundamental", "model": "VCF" },
                    { "id": 3, "plugin": "Fundamental", "model": "VCA-1" }
                ],
                "cables": [
                    { "outputModuleId": 1, "outputId": 0, "inputModuleId": 2, "inputId": 0 }
                ],
                "version": "2.6.0"
            }))
            .unwrap(),
        )
        .unwrap();

        let directory =
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(directory, Navigation::New);
        assert_eq!(manager.single_family, Some(Category::VcvRack));

        let ctx = egui::Context::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while manager.metadata.status(Category::VcvRack) != "Metadata 4/4"
            && std::time::Instant::now() < deadline
        {
            manager.tick_metadata(&ctx);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(manager.metadata.status(Category::VcvRack), "Metadata 4/4");

        let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let header =
                        Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, GROUP_HEADER_HEIGHT));
                    let columns = ListColumns::new(header)
                        .for_family(manager.single_family, &manager.metadata);
                    let colors = WorkbenchColors::from_palette(&AppPalette::default());
                    group_header(
                        ui,
                        header,
                        manager.single_family,
                        columns,
                        manager.list_sort(),
                        None,
                        &manager.metadata,
                        colors,
                        "test",
                    );
                })
            });
        });
        for expected in ["VCV Rack · Metadata 4/4", "Modules", "Cables", "Rows"] {
            assert!(
                output.shapes.iter().any(|shape| matches!(
                    &shape.shape,
                    egui::Shape::Text(text) if text.galley.text() == expected
                )),
                "missing VCV Rack header text: {expected}"
            );
        }

        let visible_names = |manager: &FileManager| {
            let directory = manager.directory.as_ref().unwrap();
            manager
                .visible
                .iter()
                .map(|&index| directory.entries[index].name.clone())
                .collect::<Vec<_>>()
        };

        GroupSort::Metadata(Category::VcvRack, Field::Modules).apply(&mut manager);
        assert_eq!(
            visible_names(&manager),
            ["beta.vcv", "delta.vcvss", "gamma.vcv", "alpha.vcv"]
        );
        GroupSort::Metadata(Category::VcvRack, Field::Modules).apply(&mut manager);
        assert_eq!(
            visible_names(&manager),
            ["alpha.vcv", "gamma.vcv", "delta.vcvss", "beta.vcv"]
        );

        GroupSort::Metadata(Category::VcvRack, Field::Cables).apply(&mut manager);
        assert_eq!(
            visible_names(&manager),
            ["delta.vcvss", "alpha.vcv", "gamma.vcv", "beta.vcv"]
        );

        GroupSort::Metadata(Category::VcvRack, Field::Rows).apply(&mut manager);
        assert_eq!(
            visible_names(&manager),
            ["delta.vcvss", "alpha.vcv", "beta.vcv", "gamma.vcv"]
        );
        GroupSort::Metadata(Category::VcvRack, Field::Rows).apply(&mut manager);
        assert_eq!(
            visible_names(&manager),
            ["gamma.vcv", "beta.vcv", "alpha.vcv", "delta.vcvss"]
        );

        GroupSort::Metadata(Category::VcvRack, Field::Filename).apply(&mut manager);
        assert_eq!(
            visible_names(&manager),
            ["alpha.vcv", "beta.vcv", "delta.vcvss", "gamma.vcv"]
        );
    }

    #[test]
    fn subgroup_file_sorts_preserve_global_type_grouping_and_other_groups() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("alpha.txt"), "1").unwrap();
        std::fs::write(root.path().join("beta.md"), "111").unwrap();
        std::fs::write(root.path().join("zeta.txt"), "111111").unwrap();
        std::fs::write(root.path().join("alpha.png"), "1").unwrap();
        std::fs::write(root.path().join("beta.png"), "11").unwrap();
        std::fs::write(root.path().join("zeta.jpg"), "1111").unwrap();

        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.sort_by(Column::Type);
        assert!(manager.grouped_by_type());

        let visible_names = |manager: &FileManager| {
            let directory = manager.directory.as_ref().unwrap();
            manager
                .visible
                .iter()
                .map(|&index| directory.entries[index].name.clone())
                .collect::<Vec<_>>()
        };
        let group_items = |manager: &FileManager, cat: Category| {
            let directory = manager.directory.as_ref().unwrap();
            manager
                .visible
                .iter()
                .filter(|&&index| {
                    super::super::super::sorting::family(&directory.entries[index]) == cat
                })
                .map(|&index| directory.entries[index].name.clone())
                .collect::<Vec<_>>()
        };
        let initial_images = group_items(&manager, Category::Image);
        let initial_texts = group_items(&manager, Category::Text);
        assert_eq!(initial_images, vec!["zeta.jpg", "alpha.png", "beta.png"]);
        assert_eq!(initial_texts, vec!["beta.md", "alpha.txt", "zeta.txt"]);

        // Clicking Type in the Images subgroup reverses ONLY Images extensions and keeps Column::Type!
        GroupSort::GroupFile(Category::Image, Column::Type).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert!(manager.grouped_by_type());
        assert_eq!(
            group_items(&manager, Category::Image),
            vec!["alpha.png", "beta.png", "zeta.jpg"]
        );
        assert_eq!(group_items(&manager, Category::Text), initial_texts);

        // Clicking Name in the Images subgroup overrides ONLY Images to ascending Name, then descending Name.
        GroupSort::GroupFile(Category::Image, Column::Name).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert_eq!(
            group_items(&manager, Category::Image),
            vec!["alpha.png", "beta.png", "zeta.jpg"]
        );
        assert_eq!(group_items(&manager, Category::Text), initial_texts);
        GroupSort::GroupFile(Category::Image, Column::Name).apply(&mut manager);
        assert_eq!(
            group_items(&manager, Category::Image),
            vec!["zeta.jpg", "beta.png", "alpha.png"]
        );
        assert_eq!(group_items(&manager, Category::Text), initial_texts);

        // Switching Images subgroup to Size keeps global Type grouping intact.
        GroupSort::GroupFile(Category::Image, Column::Size).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert_eq!(
            group_items(&manager, Category::Image),
            vec!["alpha.png", "beta.png", "zeta.jpg"]
        );

        // Switching from a metadata sort back to Name gives ascending Name and keeps Type grouping.
        GroupSort::Metadata(Category::Image, Field::Width).apply(&mut manager);
        GroupSort::GroupFile(Category::Image, Column::Name).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert!(manager.metadata.sort(Category::Image).is_none());
        assert_eq!(
            group_items(&manager, Category::Image),
            vec!["alpha.png", "beta.png", "zeta.jpg"]
        );

        // Clicking Type returns Images to the default extension ascending order and clears its override.
        GroupSort::GroupFile(Category::Image, Column::Type).apply(&mut manager);
        assert_eq!(group_items(&manager, Category::Image), initial_images);
        assert!(!manager.group_sorts.contains_key(&Category::Image));

        // Clicking the global Name header still changes global sort and clears subgroup overrides.
        GroupSort::GroupFile(Category::Image, Column::Size).apply(&mut manager);
        GroupSort::File(Column::Name).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Name);
        assert!(!manager.grouped_by_type());
        assert!(manager.group_sorts.is_empty());
        assert_eq!(
            visible_names(&manager),
            vec![
                "alpha.png",
                "alpha.txt",
                "beta.md",
                "beta.png",
                "zeta.jpg",
                "zeta.txt"
            ]
        );
    }

    #[test]
    fn type_subgroup_extension_order_packs_interleaved_diagrams_and_reverses_single_family() {
        use super::super::super::strip_height::ListLayoutMetrics;

        let root = tempfile::tempdir().unwrap();
        for name in [
            "a.rackdiag",
            "b.seqdiag",
            "c.rackdiag",
            "d.rackdiag",
            "photo.png",
        ] {
            std::fs::write(root.path().join(name), "diagram { * A; }").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 560.0), true);
        manager.sort_by(Column::Type);

        // In a mixed folder, default extension order groups the three .rackdiag files consecutively.
        let names_in = |manager: &FileManager| {
            let directory = manager.directory.as_ref().unwrap();
            manager
                .visible
                .iter()
                .map(|&index| directory.entries[index].name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names_in(&manager),
            vec![
                "photo.png",
                "a.rackdiag",
                "c.rackdiag",
                "d.rackdiag",
                "b.seqdiag"
            ]
        );
        assert_eq!(manager.list_rows.len(), 3);
        assert!(manager.list_rows[1].side_by_side);
        assert_eq!(manager.list_rows[1].entries, 1..4);

        // Overriding Diagrams to Name separates a.rackdiag from c.rackdiag/d.rackdiag.
        GroupSort::GroupFile(Category::Diagram, Column::Name).apply(&mut manager);
        assert_eq!(
            names_in(&manager),
            vec![
                "photo.png",
                "a.rackdiag",
                "b.seqdiag",
                "c.rackdiag",
                "d.rackdiag"
            ]
        );
        assert_eq!(manager.list_rows.len(), 4);
        assert!(!manager.list_rows[1].side_by_side);
        assert_eq!(manager.list_rows[1].entries, 1..2);
        assert!(!manager.list_rows[2].side_by_side);
        assert_eq!(manager.list_rows[2].entries, 2..3);
        assert!(manager.list_rows[3].side_by_side);
        assert_eq!(manager.list_rows[3].entries, 3..5);

        // Single-family folder: clicking Type twice toggles extension ascending/descending.
        let single_root = tempfile::tempdir().unwrap();
        for name in ["a.rackdiag", "b.seqdiag", "c.rackdiag"] {
            std::fs::write(single_root.path().join(name), "diagram { * A; }").unwrap();
        }
        let mut single = FileManager {
            pending: None,
            ..Default::default()
        };
        single.commit(
            filesystem::read_directory(
                single_root.path(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
            Navigation::New,
        );
        assert_eq!(single.single_family, Some(Category::Diagram));
        single.sort_by(Column::Type);
        assert_eq!(
            names_in(&single),
            vec!["a.rackdiag", "c.rackdiag", "b.seqdiag"]
        );
        single.sort_by(Column::Type);
        assert_eq!(
            names_in(&single),
            vec!["b.seqdiag", "a.rackdiag", "c.rackdiag"]
        );
    }

    #[test]
    fn strip_heights_assign_tiers_for_minecraft_diagrams_and_plain_text() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("a.txt"), "plain").unwrap();
        std::fs::write(root.path().join("b.wavedrom"), "{}").unwrap();
        std::fs::write(root.path().join("c.pikchr"), "box \"A\"").unwrap();
        std::fs::write(root.path().join("d.mermaid"), "graph TD; A-->B;").unwrap();
        std::fs::write(root.path().join("level.dat"), b"nbt").unwrap();

        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );

        let directory = manager.directory.as_ref().unwrap();
        let row_height_for = |name: &str| {
            let visible_idx = manager
                .visible
                .iter()
                .position(|&idx| directory.entries[idx].name == name)
                .unwrap();
            let visual_row = manager.row_for_visible(visible_idx);
            manager.list_offsets[visual_row + 1] - manager.list_offsets[visual_row]
        };

        assert_eq!(row_height_for("a.txt"), 108.0);
        assert_eq!(row_height_for("b.wavedrom"), 108.0);
        assert_eq!(row_height_for("c.pikchr"), 216.0);
        assert_eq!(row_height_for("d.mermaid"), 324.0);
        assert_eq!(row_height_for("level.dat"), 432.0);
    }

    #[test]
    fn consecutive_tall_narrow_diagrams_pack_by_format_and_respect_bounds_and_groups() {
        use super::super::super::strip_height::ListLayoutMetrics;

        let root = tempfile::tempdir().unwrap();
        for name in ["r1.rackdiag", "r2.rackdiag", "r3.rackdiag", "s1.seqdiag"] {
            std::fs::write(root.path().join(name), "diagram { * A; }").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );

        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 560.0), false);
        manager.rebuild_list_offsets();
        assert_eq!(manager.list_rows.len(), 2);
        assert!(manager.list_rows[0].side_by_side);
        assert_eq!(manager.list_rows[0].entries, 0..3);
        assert_eq!(manager.list_offsets[1] - manager.list_offsets[0], 540.0);
        assert!(!manager.list_rows[1].side_by_side);
        assert_eq!(manager.list_rows[1].entries, 3..4);
        assert_eq!(manager.list_offsets[2] - manager.list_offsets[1], 324.0);

        // Narrow viewport drops back to 3 separate 3x rows.
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(400.0, 560.0), false);
        manager.rebuild_list_offsets();
        assert_eq!(manager.list_rows.len(), 4);
        assert!(manager.list_rows.iter().all(|row| !row.side_by_side));

        // Even when grouped/sorted by Type, different formats remain separate rows.
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 560.0), true);
        manager.sort_by(Column::Type);
        assert_eq!(manager.list_rows.len(), 2);
        assert_eq!(manager.list_rows[0].entries, 0..3);
        assert!(!manager.list_rows[1].side_by_side);
    }

    #[test]
    fn list_anchor_keeps_rows_below_stable_when_above_or_partial_top_row_grows() {
        use super::super::super::strip_height::{StripHeight, StripProfile};
        use little_clip_core::diagram::Format as DiagramFormat;

        let root = tempfile::tempdir().unwrap();
        for name in ["01-top.json", "02-mid.json", "03-bot.json"] {
            std::fs::write(root.path().join(name), "{}").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        // Simulate all rows initially 1x = 108px, scrolled partway into row 1 ("02-mid.json").
        manager.location_mut().unwrap().scroll = manager.list_offsets[1] + 20.0;
        let anchor = manager.list_anchor().unwrap();
        let remaining_in_mid_before = (manager.list_offsets[2] - manager.list_offsets[1]) - 20.0;

        // Grow row 0 (offscreen above) AND row 1 (partially scrolled off at top) to 3x.
        let path0 = root.path().join("01-top.json");
        let path1 = root.path().join("02-mid.json");
        let dir = manager.directory.as_ref().unwrap();
        let rev0 = dir
            .entries
            .iter()
            .find(|e| e.path == path0)
            .unwrap()
            .revision;
        let rev1 = dir
            .entries
            .iter()
            .find(|e| e.path == path1)
            .unwrap()
            .revision;
        manager.previews.record_strip_profile_for_test(
            path0,
            rev0,
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: None,
            },
        );
        manager.previews.record_strip_profile_for_test(
            path1,
            rev1,
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: Some(DiagramFormat::Mermaid),
            },
        );
        manager.rebuild_list_offsets();
        manager.restore_list_anchor(Some(anchor));

        let new_scroll = manager.location().unwrap().scroll;
        assert_eq!(
            manager.list_offsets[2] - new_scroll,
            remaining_in_mid_before,
            "bottom edge of row 1 (and start of row 2 below) must remain stationary"
        );
    }

    #[test]
    fn list_scroll_aligns_oversized_row_top_without_oscillating() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("level.dat"), b"nbt").unwrap();
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        let world_path = root.path().join("level.dat");
        manager.select(world_path);
        manager.location_mut().unwrap().scroll = 250.0;
        manager.reveal_selection = true;

        let ctx = egui::Context::default();
        let mut resolved = None;
        let _ = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 220.0))),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let height = *manager.list_offsets.last().unwrap();
                        let output = manager
                            .list_scroll(ui, ROW_HEIGHT)
                            .show(ui, |ui| ui.set_min_height(height));
                        resolved = Some(output.state.clamped_offset().y);
                    })
                });
            },
        );
        assert_eq!(resolved, Some(0.0));
    }

    #[test]
    fn left_right_arrows_step_inside_side_by_side_row_without_leaving() {
        use super::super::super::strip_height::ListLayoutMetrics;

        let root = tempfile::tempdir().unwrap();
        for name in ["a.rackdiag", "b.rackdiag", "c.rackdiag", "d.txt"] {
            std::fs::write(root.path().join(name), "diagram { * A; }").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 560.0), false);
        manager.rebuild_list_offsets();
        manager.select(root.path().join("a.rackdiag"));

        let ctx = egui::Context::default();
        let press = |manager: &mut FileManager, key: egui::Key| {
            let mut remaining = false;
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 560.0))),
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| {
                    manager.list_shortcuts(ctx);
                    remaining = ctx.input(|i| i.key_pressed(key));
                },
            );
            remaining
        };

        assert!(!press(&mut manager, egui::Key::ArrowRight));
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("b.rackdiag").as_path())
        );
        assert!(!press(&mut manager, egui::Key::ArrowRight));
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("c.rackdiag").as_path())
        );
        assert!(!press(&mut manager, egui::Key::ArrowRight));
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("c.rackdiag").as_path())
        );
        assert!(!press(&mut manager, egui::Key::ArrowLeft));
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("b.rackdiag").as_path())
        );

        let plain = root.path().join("d.txt");
        manager.select(plain.clone());
        assert!(
            press(&mut manager, egui::Key::ArrowRight),
            "ArrowRight on non-side-by-side row must remain unconsumed"
        );
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(plain.as_path())
        );
    }

    #[test]
    fn previews_retain_preserves_strip_profile_for_offscreen_entries() {
        use super::super::super::strip_height::{StripHeight, StripProfile};
        use little_clip_core::diagram::Format as DiagramFormat;

        let root = tempfile::tempdir().unwrap();
        let offscreen = root.path().join("offscreen.json");
        let onscreen = root.path().join("onscreen.txt");
        std::fs::write(&offscreen, "{}").unwrap();
        std::fs::write(&onscreen, "ok").unwrap();
        let directory =
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap();
        let off_entry = directory
            .entries
            .iter()
            .find(|e| e.path == offscreen)
            .unwrap()
            .clone();

        let mut previews = EntryPreviews::default();
        let profile = StripProfile {
            height: StripHeight::Triple,
            tall_narrow_format: Some(DiagramFormat::Mermaid),
        };
        previews.record_strip_profile_for_test(offscreen, off_entry.revision, profile);

        let visible = std::collections::BTreeSet::from([onscreen]);
        previews.retain(&visible);
        assert_eq!(previews.strip_profile(&off_entry), profile);
    }

    #[test]
    fn live_refresh_anchors_through_deletions_and_prunes_removed_profiles() {
        use super::super::super::strip_height::{StripHeight, StripProfile};

        let root = tempfile::tempdir().unwrap();
        for name in ["02-anchor.json", "03-survivor.txt"] {
            std::fs::write(root.path().join(name), "{}").unwrap();
        }
        let world = root.path().join("01_world");
        std::fs::create_dir(&world).unwrap();
        std::fs::write(world.join("level.dat"), b"nbt").unwrap();

        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );

        manager.restore_scroll = false;

        let anchor_path = root.path().join("02-anchor.json");
        let rev = manager
            .directory
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .find(|e| e.path == anchor_path)
            .unwrap()
            .revision;
        manager.previews.record_strip_profile_for_test(
            anchor_path.clone(),
            rev,
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: None,
            },
        );
        manager.rebuild_list_offsets();
        // Scroll 15px into `02-anchor.json` (row 1, past `01_world` at 4x = 432px).
        manager.location_mut().unwrap().scroll = manager.list_offsets[1] + 15.0;

        // Case 1: `01_world` above is deleted -> refresh keeps `02-anchor.json` at 15px scrolled.
        std::fs::remove_dir_all(&world).unwrap();
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::Refresh,
        );
        assert_eq!(manager.location().unwrap().scroll, 15.0);
        assert!(manager.adjust_scroll);
        assert!(!manager.restore_scroll);
        manager.adjust_scroll = false;

        // Case 2: Delete `02-anchor.json` itself -> refresh falls back to `03-survivor.txt` (now row 0) and prunes `02-anchor.json`.
        std::fs::remove_file(&anchor_path).unwrap();
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::Refresh,
        );
        assert_eq!(manager.location().unwrap().scroll, 0.0);
        let deleted_entry = filesystem::Entry {
            path: anchor_path,
            name: "02-anchor.json".into(),
            directory: false,
            minecraft_world: None,
            regular_file: true,
            system: None,
            typescript: false,
            recognized_format: None,
            symlink: false,
            hidden: false,
            size: "0 B".into(),
            size_bytes: 0,
            modified: String::new(),
            modified_time: None,
            created_time: None,
            warning: None,
            catalog_status: None,
            revision: rev,
            identity: None,
        };
        assert_eq!(
            manager.previews.strip_profile(&deleted_entry).height,
            StripHeight::Standard,
            "deleted entry's cached profile must be pruned on live refresh"
        );
    }

    #[test]
    fn group_header_partial_scroll_does_not_push_grown_diagram_off_top() {
        use super::super::super::strip_height::{StripHeight, StripProfile};
        use little_clip_core::diagram::Format as DiagramFormat;

        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("01-first.json"), "{}").unwrap();
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.sort_by(Column::Type);
        // Simulate a 52px group header on row 0 by populating a multi-group directory:
        std::fs::write(root.path().join("02-pic.png"), "png").unwrap();
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.sort_by(Column::Type);
        let first = root.path().join("01-first.json");
        let vis_idx = manager
            .visible
            .iter()
            .position(|&idx| manager.directory.as_ref().unwrap().entries[idx].path == first)
            .unwrap();
        let row_idx = manager.row_for_visible(vis_idx);
        let row_start = manager.list_offsets[row_idx];
        // Scroll 12px into the 52px group header (`within = 12 < heading = 52`).
        manager.location_mut().unwrap().scroll = row_start + 12.0;
        let anchor = manager.list_anchor().unwrap();

        let rev = manager.directory.as_ref().unwrap().entries[manager.visible[vis_idx]].revision;
        manager.previews.record_strip_profile_for_test(
            first,
            rev,
            StripProfile {
                height: StripHeight::Triple,
                tall_narrow_format: Some(DiagramFormat::Mermaid),
            },
        );
        manager.rebuild_list_offsets();
        manager.restore_list_anchor_smooth(Some(anchor));
        assert_eq!(
            manager.location().unwrap().scroll,
            row_start + 12.0,
            "scrolling partway through only the group header must keep the newly-grown content visible"
        );
    }

    #[test]
    fn sort_mode_switch_preserves_anchor_across_packing_changes() {
        use super::super::super::strip_height::ListLayoutMetrics;

        let root = tempfile::tempdir().unwrap();
        for name in [
            "a1.rackdiag",
            "a2.rackdiag",
            "a3.rackdiag",
            "b.txt",
            "c.png",
        ] {
            std::fs::write(root.path().join(name), "diagram { * A; }").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 560.0), false);
        manager.rebuild_list_offsets();
        // At zero an anchor would follow the first diagram instead of showing
        // the newly leading image and its group header.
        GroupSort::File(Column::Type).apply(&mut manager);
        assert_eq!(manager.location().unwrap().scroll, 0.0);
        assert_eq!(manager.list_rows[0].group, Some(Category::Image));
        assert!(manager.sort_anchor().is_none());
        GroupSort::File(Column::Name).apply(&mut manager);
        assert_eq!(manager.location().unwrap().scroll, 0.0);
        // Scroll into `b.txt` (row 1).
        manager.location_mut().unwrap().scroll = manager.list_offsets[1] + 8.0;
        GroupSort::File(Column::Type).apply(&mut manager);
        assert!(manager.grouped_by_type());
        let directory = manager.directory.as_ref().unwrap();
        let vis_b = manager
            .visible
            .iter()
            .position(|&idx| directory.entries[idx].name == "b.txt")
            .unwrap();
        let row_b = manager.row_for_visible(vis_b);
        assert_eq!(
            manager.location().unwrap().scroll,
            manager.list_offsets[row_b] + manager.list_rows[row_b].content_offset() + 8.0
        );
        assert!(manager.restore_scroll);
        assert!(!manager.reveal_selection);
    }

    #[test]
    fn list_vertical_navigation_steps_across_side_by_side_rows_while_columns_stays_linear() {
        use super::super::super::strip_height::ListLayoutMetrics;

        let root = tempfile::tempdir().unwrap();
        for name in [
            "r1.rackdiag",
            "r2.rackdiag",
            "r3.rackdiag",
            "r4.rackdiag",
            "r5.rackdiag",
            "r6.rackdiag",
        ] {
            std::fs::write(root.path().join(name), "diagram { * A; }").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 560.0), false);
        manager.rebuild_list_offsets();
        assert_eq!(manager.list_rows.len(), 2);

        manager.select(root.path().join("r2.rackdiag"));
        manager.move_selection(true, false);
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("r5.rackdiag").as_path())
        );
        manager.move_selection(false, false);
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("r2.rackdiag").as_path())
        );

        manager.set_view(BrowserView::Columns);
        manager.move_selection(true, false);
        assert_eq!(
            manager.location().unwrap().selected.as_deref(),
            Some(root.path().join("r3.rackdiag").as_path())
        );
    }

    #[test]
    fn history_navigation_restores_scroll_anchor_after_layout_change() {
        use super::super::super::strip_height::ListLayoutMetrics;

        let root = tempfile::tempdir().unwrap();
        let sub = root.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        for name in ["01.rackdiag", "02.rackdiag", "03.rackdiag", "04.txt"] {
            std::fs::write(root.path().join(name), "diagram { * A; }").unwrap();
        }

        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        // Simulate wide layout (`sub/` row 0, packed racks row 1, `04.txt` row 2).
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(900.0, 460.0), false);
        manager.rebuild_list_offsets();
        let row_04_before = {
            let directory = manager.directory.as_ref().unwrap();
            let vis_04_before = manager
                .visible
                .iter()
                .position(|&idx| directory.entries[idx].name == "04.txt")
                .unwrap();
            manager.row_for_visible(vis_04_before)
        };
        let scroll_in_root = manager.list_offsets[row_04_before] + 10.0;
        let anchor_in_root = {
            manager.location_mut().unwrap().scroll = scroll_in_root;
            manager.list_anchor().unwrap()
        };
        manager.location_mut().unwrap().scroll_anchor = Some(anchor_in_root);

        // Navigate away to `sub`, resize viewport to narrow (unpacking racks into 3 separate rows), then go Back.
        manager.commit(
            filesystem::read_directory(&sub, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
            Navigation::New,
        );
        manager.list_layout = ListLayoutMetrics::from_viewport(vec2(400.0, 460.0), false);
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::History(0),
        );
        // `04.txt` is now at `list_rows[4]` (`sub` + 3 unpacked racks) -> History restores to `list_offsets[4] + 10.0`!
        let directory = manager.directory.as_ref().unwrap();
        let vis_04 = manager
            .visible
            .iter()
            .position(|&idx| directory.entries[idx].name == "04.txt")
            .unwrap();
        let row_04 = manager.row_for_visible(vis_04);
        assert_eq!(
            manager.location().unwrap().scroll,
            manager.list_offsets[row_04] + 10.0
        );
        assert!(manager.restore_scroll);
    }

    #[test]
    fn list_anchor_clamps_bottom_scroll_and_survives_multi_row_deletion() {
        let root = tempfile::tempdir().unwrap();
        for i in 1..=6 {
            std::fs::write(root.path().join(format!("{i:02}.txt")), "hello").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        manager.restore_scroll = false;

        // 1. Scroll >= total height must still anchor to the last visual row.
        let total = *manager.list_offsets.last().unwrap();
        manager.location_mut().unwrap().scroll = total;
        let bottom_anchor = manager.list_anchor().expect("bottom anchor must exist");
        std::fs::remove_file(root.path().join("06.txt")).unwrap();
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::Refresh,
        );
        let new_total = *manager.list_offsets.last().unwrap();
        assert!(
            manager.location().unwrap().scroll <= new_total,
            "removing trailing file must clamp scroll at or below new list height"
        );
        assert_ne!(bottom_anchor, manager.list_anchor().unwrap());

        // 2. Deleting 3 consecutive rows at the anchor falls back to the 4th row (04.txt).
        manager.location_mut().unwrap().scroll = manager.list_offsets[0] + 12.0;
        for name in ["01.txt", "02.txt", "03.txt"] {
            std::fs::remove_file(root.path().join(name)).unwrap();
        }
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::Refresh,
        );
        assert_eq!(manager.location().unwrap().scroll, manager.list_offsets[0]);
        assert!(manager.adjust_scroll);
        assert!(!manager.restore_scroll);
    }

    #[test]
    fn inline_image_masonry_setting_applies_only_in_type_sorted_list_view() {
        let root = tempfile::tempdir().unwrap();
        for name in [
            "alpha.png",
            "beta.jpg",
            "gamma.png",
            "delta.jpg",
            "notes.txt",
            "readme.txt",
        ] {
            std::fs::write(root.path().join(name), "fixture").unwrap();
        }
        let mut manager = FileManager {
            pending: None,
            ..Default::default()
        };
        manager.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        // Enabling while sorted by Name keeps normal flat list rows.
        manager.set_inline_image_masonry(true);
        assert!(manager.inline_image_masonry());
        assert!(!manager.inline_image_masonry_active());
        assert_eq!(manager.list_rows.len(), 6);
        assert!(manager.list_rows.iter().all(|row| !row.masonry));

        // Sorting by Type activates inline masonry only for Images; Text stays normal rows.
        manager.sort_by(Column::Type);
        assert!(manager.inline_image_masonry_active());
        assert_eq!(manager.list_rows.len(), 3);
        assert!(manager.list_rows[0].masonry);
        assert_eq!(manager.list_rows[0].entries, 0..4);
        assert_eq!(manager.list_rows[0].group, Some(Category::Image));
        assert!(!manager.list_rows[1].masonry);
        assert!(!manager.list_rows[2].masonry);

        // No inline "Masonry grid" checkbox is painted in the group header.
        let ctx = egui::Context::default();
        let output = list_frame(&mut manager, &ctx, vec![]);
        let masonry_labels = output
            .shapes
            .iter()
            .filter(|shape| {
                matches!(&shape.shape, egui::Shape::Text(text) if text.galley.text() == "Masonry grid")
            })
            .count();
        assert_eq!(
            masonry_labels, 0,
            "Images section must not show an inline 'Masonry grid' checkbox"
        );

        // Turning the setting off restores individual image rows cleanly.
        manager.set_inline_image_masonry(false);
        assert!(!manager.inline_image_masonry());
        assert_eq!(manager.list_rows.len(), 6);
        assert!(manager.list_rows.iter().all(|row| !row.masonry));
    }

    #[test]
    fn inline_masonry_keyboard_navigation_and_subgroup_sort_reorder_cleanly() {
        let (_root, mut manager) = masonry_listing(&[
            "a.png", "b.jpg", "c.png", "d.jpg", "e.png", "f.jpg", "note.txt",
        ]);
        assert!(manager.list_rows[0].masonry);
        // Before packing completes, the 500px viewport fits three square tiles.
        assert_eq!(manager.inline_masonry.item_offset(3), 2.0);

        let selected_name = |m: &FileManager| {
            m.location()
                .and_then(|l| l.selected.as_ref())
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
        };
        let vis_name = |m: &FileManager, vis_idx: usize| {
            m.directory.as_ref().unwrap().entries[m.visible[vis_idx]]
                .name
                .clone()
        };

        // Select first image, step right within masonry, then step down by column stride.
        let first = manager.directory.as_ref().unwrap().entries[manager.visible[0]]
            .path
            .clone();
        manager.select(first);
        manager.move_side_by_side_selection(1, false);
        assert_eq!(selected_name(&manager), Some(vis_name(&manager, 1)));
        manager.move_selection(true, false);
        assert_eq!(selected_name(&manager), Some(vis_name(&manager, 4)));
        // Keep stepping down until we exit the masonry block into `note.txt`.
        for _ in 0..8 {
            manager.move_selection(true, false);
        }
        assert_eq!(selected_name(&manager).as_deref(), Some("note.txt"));
        // Step back up lands on the last image inside the masonry block.
        manager.move_selection(false, false);
        assert_eq!(selected_name(&manager), Some(vis_name(&manager, 5)));

        // Reordering Images subgroup keeps masonry active and updates entry order.
        GroupSort::GroupFile(Category::Image, Column::Name).apply(&mut manager);
        assert!(manager.list_rows[0].masonry);
        assert_eq!(vis_name(&manager, 0), "a.png");
        assert_eq!(vis_name(&manager, 1), "b.jpg");
        assert_eq!(vis_name(&manager, 5), "f.jpg");
    }

    fn masonry_listing(names: &[&str]) -> (tempfile::TempDir, FileManager) {
        let root = tempfile::tempdir().unwrap();
        for name in names {
            if name.ends_with(".png") || name.ends_with(".jpg") {
                let width = if name.starts_with('a') { 200 } else { 100 };
                ::image::RgbImage::new(width, 100)
                    .save(root.path().join(name))
                    .unwrap();
            } else {
                std::fs::write(root.path().join(name), "input").unwrap();
            }
        }
        let mut m = FileManager {
            pending: None,
            ..Default::default()
        };
        m.commit(
            filesystem::read_directory(root.path(), &std::sync::atomic::AtomicBool::new(false))
                .unwrap(),
            Navigation::New,
        );
        m.set_view(BrowserView::List);
        m.sort_by(Column::Type);
        m.inline_masonry_width = 500.0;
        m.set_inline_image_masonry(true);
        (root, m)
    }

    #[test]
    fn filename_order_overrides_extension_order_in_a_mixed_folder() {
        let (_root, mut m) = masonry_listing(&["z.jpg", "a.png", "b.txt"]);
        GroupSort::Metadata(Category::Image, Field::Width).apply(&mut m);
        GroupSort::Metadata(Category::Image, Field::Filename).apply(&mut m);
        let d = m.directory.as_ref().unwrap();
        let names: Vec<_> = m
            .visible
            .iter()
            .map(|&i| d.entries[i].name.as_str())
            .collect();
        assert_eq!(&names[..2], ["a.png", "z.jpg"]);
    }

    #[test]
    fn columns_and_list_rebuild_image_rows_even_at_the_same_width() {
        let (_root, mut m) = masonry_listing(&["a.png", "b.png", "b.txt"]);
        let ctx = egui::Context::default();
        list_frame(&mut m, &ctx, vec![]);
        assert!(m.list_rows[0].masonry);
        m.set_view(BrowserView::Columns);
        list_frame(&mut m, &ctx, vec![]);
        assert!(!m.inline_image_masonry_active());
        assert!(!m.list_rows[0].masonry, "Columns kept the masonry block");
        m.set_view(BrowserView::List);
        list_frame(&mut m, &ctx, vec![]);
        assert!(m.list_rows[0].masonry);
    }

    #[test]
    fn async_width_sort_rebinds_masonry_aspects_to_the_sorted_paths() {
        let (_root, mut m) = masonry_listing(&["a.png", "b.png", "b.txt"]);
        let ctx = egui::Context::default();
        GroupSort::Metadata(Category::Image, Field::Width).apply(&mut m);
        for _ in 0..300 {
            m.tick_metadata(&ctx);
            let _ = m.inline_masonry.prepare(&ctx, 0., 6.);
            let ts = m.inline_masonry.placements(0., 10.);
            let e = &m.directory.as_ref().unwrap().entries[m.visible[0]];
            if e.name == "b.png" && ts.len() == 2 && ts[0].ready {
                assert_eq!(
                    (ts[0].aspect, ts[1].aspect),
                    (1., 2.),
                    "visible order b.png then a.png"
                );
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("metadata or packing did not settle");
    }

    #[test]
    fn settled_visible_thumbnail_keeps_its_quality_upgrade() {
        let (_root, mut m) = masonry_listing(&["a.png", "b.png", "b.txt"]);
        let ctx = egui::Context::default();
        let e = &m.directory.as_ref().unwrap().entries[m.visible[0]];
        let requests = [super::super::gallery::thumbnails::Request {
            entry: e,
            edge: 192,
            orientation: 1,
        }];
        let p = &mut m.gallery_previews;
        let mut observed = vec![];
        for _ in 0..200 {
            p.poll(&ctx);
            super::super::gallery::thumbnails::schedule(p, &ctx, &requests, &[], 10.);
            let edge = p.gallery_size(&e.path);
            if observed.last() != Some(&edge) {
                observed.push(edge);
            }
            if observed.len() >= 8 || (p.is_ready(e) && !p.has_pending()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            !p.has_pending(),
            "idle thumbnail never settled, requested sizes {observed:?}"
        );
        assert_eq!(observed, [192, 1024]);
    }

    #[test]
    fn masonry_toggle_preserves_the_top_image_at_a_row_boundary() {
        let names: Vec<_> = (0..40).map(|i| format!("b{i:02}.png")).collect();
        let mut list: Vec<_> = names.iter().map(String::as_str).collect();
        list.push("z.txt");
        let (_root, mut m) = masonry_listing(&list);
        m.set_inline_image_masonry(false);
        m.location_mut().unwrap().scroll = m.list_offsets[24];
        let before = m.list_anchor().unwrap();
        m.set_inline_image_masonry(true);
        let after = m.list_anchor().unwrap();
        assert_eq!(
            before.paths[0],
            after.paths[0],
            "toggle jumped to {:?}",
            m.location().unwrap().scroll
        );
        m.location_mut().unwrap().scroll += 12.0;
        m.set_inline_image_masonry(false);
        assert_eq!(m.location().unwrap().scroll, m.list_offsets[24] + 12.0);
    }
}
