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
    visible_videos: Vec<&'a Entry>,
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
            || (rect.height() > ROW_HEIGHT && self.files.license(entry).is_some())
            || self.files.cached(entry).is_some_and(|ready| {
                ready.data.reference().is_some()
                    || ready
                        .data
                        .document
                        .as_ref()
                        .is_some_and(|doc| doc.workflow.is_some())
            })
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
        if self.files.is_multisample(entry)
            && preview_hovered(ui, rect)
            && ui.input(|i| i.pointer.any_pressed())
        {
            self.files.multisample.focus(entry);
        }
        let is_audio = entry.regular_file && little_clip_core::audio::is_audio_path(&entry.path);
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
            let ready = self.music.music(ui.ctx(), entry, pixel_width);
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
            self.visible_videos.push(entry);
            self.paths.insert(entry.path.clone());
            let (time, active) = video::preview_row(
                ui,
                rect,
                entry,
                Some(self.columns),
                self.files,
                self.videos,
                self.decimation,
                self.can_request,
                colors,
                &mut response,
                actions,
            );
            engaged = active;
            self.hovered_video |= time.is_some();
            actions.video_click(ui, &response, entry, time, self.video_start);
        } else {
            let (position, active) =
                self.passive_row(ui, rect, entry, colors, palette, &mut response);
            engaged = active;
            if matches!(
                position,
                Some(
                    super::super::DocumentPosition::MinecraftMap
                        | super::super::DocumentPosition::DocumentPackage
                )
            ) {
                actions.selection = Some((entry.path.clone(), false, false));
                actions.open = Some(entry.path.clone());
                actions.open_position = position;
            } else if response.double_clicked() {
                actions.open_position = position;
            }
        }
        (response, engaged)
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
    fn passive_row(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        entry: &Entry,
        colors: WorkbenchColors,
        palette: &AppPalette,
        response: &mut egui::Response,
    ) -> (Option<super::super::DocumentPosition>, bool) {
        if entry.is_document_package() {
            self.paths.insert(entry.path.clone());
            let ready = self.files.listing(entry);
            let body = super::information_strip(
                ui,
                rect,
                entry,
                ready.map_or("Document package", |r| &r.data.detail),
                Some(self.columns),
                colors,
            );
            if let Some(ready) = ready {
                super::super::reference::paint(ui, body, ready, colors);
                let open = ui
                    .interact(
                        body,
                        ui.scope_id().with(("document-package", &entry.path)),
                        egui::Sense::click(),
                    )
                    .on_hover_text("Open document preview")
                    .clicked();
                return (
                    open.then_some(super::super::DocumentPosition::DocumentPackage),
                    false,
                );
            }
            return (None, false);
        }
        if entry.is_minecraft() {
            self.paths.insert(entry.path.clone());
            let ready = self.files.listing(entry);
            let position =
                super::super::minecraft::show_strip(ui, rect, entry, self.columns, ready, colors)
                    .then_some(super::super::DocumentPosition::MinecraftMap);
            return (position, false);
        }
        if entry.system.is_some() {
            self.paths.insert(entry.path.clone());
            self.files
                .show_visual(ui, rect, entry, Some(self.columns), colors, palette);
        } else if entry.is_scene() {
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
    offset: f32,
    targets: Vec<(Rect, PathBuf)>,
    play: Option<(PathBuf, f32)>,
    sort: Option<GroupSort>,
}

impl FileManager {
    pub(super) fn list_ui(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let count = self.search.answers.count();
        if count == 0 {
            self.list_contents(ui, colors, palette);
            return;
        }
        egui::ScrollArea::horizontal()
            .id_salt("answer_columns_horizontal")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let extras = count + usize::from(self.search.images.active());
                ui.set_min_width((600.0 + 145.0 * extras as f32).max(ui.available_width()));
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
        let columns = self.search_columns(ui, fields, colors).for_family(family);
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

    pub(in crate::file_manager) fn draw_list(
        &mut self,
        ui: &mut Ui,
        colors: WorkbenchColors,
        palette: &AppPalette,
    ) -> Option<ListOutput> {
        self.tick_metadata(ui.ctx());
        let columns = self.list_header(ui, colors);
        let anchor = self.list_anchor();
        if self.containers.poll(ui.ctx()) | self.previews.poll(ui.ctx()) {
            self.reconcile_selection();
            self.rebuild_list_offsets();
            self.restore_list_anchor(anchor);
        }
        self.music_previews.poll(ui.ctx());
        self.video_previews.poll(ui.ctx());
        for id in strip_focus_ids() {
            ui.interact(
                ui.available_rect_before_wrap(),
                id,
                Sense::focusable_noninteractive(),
            );
        }
        self.midi.render_feedback(ui, palette);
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
        let preview_paths = std::collections::BTreeSet::new();
        self.containers.protect(selected);
        let sort = self.list_sort();
        let grouped = self.grouped_by_type();
        let typed = grouped || self.single_family.is_some();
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
                    columns.for_family(Some(family)),
                    sort,
                    Some(group_sorts),
                    metadata,
                    colors,
                )
                .1
            },
            |ui, index, rect| {
                let entry = &directory.entries[self.visible[index]];
                let columns =
                    columns.for_family(typed.then_some(super::super::sorting::family(entry)));
                let family = sort
                    .filter(|_| grouped)
                    .and_then(|sort| sort.group_at(directory, &self.visible, index));
                previews.columns = columns;
                let (rect, clicked) = group_header(
                    ui,
                    rect,
                    family,
                    columns,
                    sort,
                    Some(group_sorts),
                    metadata,
                    colors,
                );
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
                answer_priority.push(self.visible[index]);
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
        if previews.paths.is_empty() {
            previews.files.retire();
        } else {
            previews.files.retain(&previews.paths);
        }
        previews.music.retain(&previews.music_paths);
        previews
            .videos
            .retain(&previews.visible_videos, previews.hovered_video, ui.ctx());
        previews
            .containers
            .finish_frame(&mut previews.container_paths);
        let play = previews.play.take();
        targets.append(&mut previews.child_targets);
        Some(ListOutput {
            actions,
            background,
            offset: output.state.clamped_offset().y,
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
            self.music.play(&path, guard);
            self.music.seek(time);
        }
    }
}

#[derive(Clone, Copy)]
enum GroupSort {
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
        match self {
            Self::File(column) => manager.sort_by(column),
            Self::GroupFile(family, column) => manager.sort_group_by(family, column),
            Self::Metadata(family, field) => {
                manager.group_sorts.remove(&family);
                manager.metadata.toggle_sort(family, field);
                if manager.single_family.is_some()
                    && field == super::super::metadata::Field::Filename
                {
                    // This menu action resets ordering; unlike a Name header
                    // click, repeating it must never reverse the direction.
                    manager.sort = super::super::sorting::Sort {
                        column: super::super::sorting::Column::Name,
                        descending: false,
                    };
                }
                manager.finish_sort();
            }
        }
        // In-content headers must stay under the pointer while their rows
        // reorder. Do not jump to the top or reveal an offscreen selection.
        if let Some(location) = manager.location_mut() {
            location.scroll = scroll;
        }
        manager.reveal_selection = false;
    }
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
    let label = if !super::super::metadata::Field::for_family(family).is_empty() {
        format!("{} · {}", family.label(), metadata.status(family))
    } else {
        family.label().into()
    };
    paint_text(
        ui,
        title,
        8.0,
        title.width() - 16.0,
        &label,
        colors.text_primary,
    );
    let header = Rect::from_min_max(pos2(rect.left(), title.bottom()), rect.max);
    let file_sort = if let Some(group_sorts) = group_sorts {
        metadata.sort(family).map_or_else(
            || {
                Some(
                    group_sorts
                        .get(&family)
                        .copied()
                        .unwrap_or(super::super::sorting::Sort {
                            column: super::super::sorting::Column::Name,
                            descending: false,
                        }),
                )
            },
            |_| None,
        )
    } else {
        metadata.sort(family).map_or(sort, |_| None)
    };
    let clicked = ui
        .push_id(("family_header", family), |ui| {
            let file = columns
                .sort_header(ui, header, file_sort, colors, false)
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
        let click = |manager: &mut FileManager, point, button| {
            for pressed in [true, false] {
                list_frame(
                    manager,
                    &ctx,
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
        };
        click(&mut manager, row, egui::PointerButton::Secondary);
        let output = list_frame(&mut manager, &ctx, Vec::new());
        let action = heading_position(&output, "Compare") + vec2(8.0, 7.0);
        click(&mut manager, action, egui::PointerButton::Primary);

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
        for pressed in [true, false] {
            let _ = list_frame(
                &mut manager,
                &ctx,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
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
                ("zulu.vbr", "1".into()),
                ("alpha.bundle", "2".into()),
                ("broken.afbrushes", "Unavailable".into()),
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
            for pressed in [true, false] {
                let _ = list_frame(
                    &mut manager,
                    &ctx,
                    vec![
                        egui::Event::PointerMoved(point),
                        egui::Event::PointerButton {
                            pos: point,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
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
        for pressed in [true, false] {
            let _ = list_frame(
                &mut manager,
                &ctx,
                vec![
                    egui::Event::PointerMoved(point),
                    egui::Event::PointerButton {
                        pos: point,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        }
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
                        let columns = ListColumns::new(header)
                            .for_family(Some(super::super::super::sorting::family(entry)));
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
                    let columns = ListColumns::new(header).for_family(manager.single_family);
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
        std::fs::write(root.path().join("zeta.txt"), "111111").unwrap();
        std::fs::write(root.path().join("alpha.png"), "1").unwrap();
        std::fs::write(root.path().join("beta.png"), "11").unwrap();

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
        let initial = visible_names(&manager);
        let initial_images: Vec<_> = initial
            .iter()
            .filter(|n| n.ends_with(".png"))
            .cloned()
            .collect();
        let initial_texts: Vec<_> = initial
            .iter()
            .filter(|n| n.ends_with(".txt"))
            .cloned()
            .collect();
        assert_eq!(initial_images, vec!["alpha.png", "beta.png"]);
        assert_eq!(initial_texts, vec!["alpha.txt", "zeta.txt"]);

        // Clicking Name in the Images subgroup reverses ONLY Images and keeps Column::Type!
        GroupSort::GroupFile(Category::Image, Column::Name).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert!(manager.grouped_by_type());
        let after_rev = visible_names(&manager);
        assert_eq!(
            after_rev
                .iter()
                .filter(|n| n.ends_with(".png"))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["beta.png", "alpha.png"]
        );
        assert_eq!(
            after_rev
                .iter()
                .filter(|n| n.ends_with(".txt"))
                .cloned()
                .collect::<Vec<_>>(),
            initial_texts
        );

        // Switching Images subgroup to Size keeps global Type grouping intact.
        GroupSort::GroupFile(Category::Image, Column::Size).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert_eq!(
            visible_names(&manager)
                .iter()
                .filter(|n| n.ends_with(".png"))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["alpha.png", "beta.png"]
        );

        // Switching from a metadata sort back to Name gives ascending Name and keeps Type grouping.
        GroupSort::Metadata(Category::Image, Field::Width).apply(&mut manager);
        GroupSort::GroupFile(Category::Image, Column::Name).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Type);
        assert!(manager.metadata.sort(Category::Image).is_none());
        assert_eq!(
            visible_names(&manager)
                .iter()
                .filter(|n| n.ends_with(".png"))
                .cloned()
                .collect::<Vec<_>>(),
            vec!["alpha.png", "beta.png"]
        );

        // Clicking the global Name header still changes global sort and clears subgroup overrides.
        GroupSort::File(Column::Name).apply(&mut manager);
        assert_eq!(manager.sort.column, Column::Name);
        assert!(!manager.grouped_by_type());
    }
}
