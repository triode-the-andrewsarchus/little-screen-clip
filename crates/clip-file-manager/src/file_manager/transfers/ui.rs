use clip_ui::buttons::ButtonRole;
use egui::{Key, Modifiers, Ui};
use little_clip_core::palette::AppPalette;

use super::super::{FileManager, display_path};
use super::{Decision, Kind, Transfers};
use crate::{icons::Icon, ui_appearance::WorkbenchColors};

impl super::Report {
    fn show_summary(&self, ui: &mut Ui, index: usize, colors: WorkbenchColors) {
        // Keep a failed reference drop readable in the narrow status overlay.
        // In a horizontal layout the body would appear beside the header.
        let width = (ui.available_width() - 36.0).max(80.0);
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            egui::CollapsingHeader::new(format!(
                "{}: {} completed, {} skipped, {} failed{}",
                self.title,
                self.completed.len(),
                self.skipped.len(),
                self.failed.len(),
                if self.cancelled { " (cancelled)" } else { "" }
            ))
            .id_salt((
                "file_operation_report",
                index,
                &self.title,
                self.failed.is_empty(),
            ))
            .default_open(!self.failed.is_empty())
            .show(ui, |ui| {
                let unit = if self.unprocessed == 1 {
                    "item"
                } else {
                    "items"
                };
                ui.label(format!("{} {unit} unprocessed", self.unprocessed));
                for (path, error) in self.failed.iter().take(50) {
                    ui.add(
                        Icon::Alert.label(
                            egui::RichText::new(format!("{}: {error}", display_path(path)))
                                .color(colors.danger),
                        ),
                    );
                }
                for path in self.skipped.iter().take(50) {
                    ui.label(format!("Skipped {}", display_path(path)));
                }
            });
        });
    }
}

impl FileManager {
    pub(crate) fn transfers_modal(&self) -> bool {
        self.transfers.confirmation.is_some()
            || self.transfers.trash.open
            || self.transfers.has_conflict()
    }

    pub(in crate::file_manager) fn open_trash(&mut self) {
        self.transfers.trash.show();
    }

    pub(crate) fn transfer_toolbar(&mut self, ui: &mut Ui, palette: &AppPalette) {
        if ui
            .add_enabled(
                self.transfers.clipboard.is_some(),
                ButtonRole::Secondary.button("Clear held files", palette),
            )
            .clicked()
        {
            self.transfers.clipboard = None;
        }
        clip_ui::buttons::toggle(ui, &mut self.shelf.open, "Shelf")
            .on_hover_text(format!("{} collected", self.shelf.len()));
    }

    pub(in crate::file_manager) fn selection_action(&mut self, action: SelectionAction) {
        match action {
            SelectionAction::Compare => self.compare_files = self.comparable_selection(),
            SelectionAction::Copy => self.copy_selection(false),
            SelectionAction::Cut => self.copy_selection(true),
            SelectionAction::Paste => self.paste_files(),
            SelectionAction::Trash => self.confirm_delete(false),
            SelectionAction::Delete => self.confirm_delete(true),
        }
    }

    pub(crate) fn transfer_artifact_count(&self) -> usize {
        if self.filesystem_busy() {
            return 0;
        }
        let Some(directory) = &self.directory else {
            return 0;
        };
        directory
            .entries
            .iter()
            .filter(|entry| {
                let name = &entry.name;
                name.starts_with(".little-clip-copy-")
                    || name.starts_with(".little-clip-replaced-")
                    || name.starts_with(".little-clip-moving-")
            })
            .count()
    }

    pub(crate) fn transfer_windows(&mut self, ctx: &egui::Context, palette: &AppPalette) {
        self.transfers.conflict_ui(ctx, palette);
        self.transfers.confirmation_ui(ctx, palette);
        self.transfers.trash_ui(ctx, palette);
    }
}

impl Transfers {
    fn has_conflict(&self) -> bool {
        self.running.as_ref().is_some_and(|running| {
            running
                .control
                .progress
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .conflict
                .is_some()
        })
    }

    pub(crate) fn overlay_visible(&self, ctx: &egui::Context) -> bool {
        let running_visible = clip_ui::ui_ext::debounced_busy(
            ctx,
            egui::Id::unique("fm_transfer_running_overlay"),
            self.running.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        running_visible
            || !self.queue.is_empty()
            || self.notice.is_some()
            || !self.reports.is_empty()
    }

    pub(crate) fn status(&mut self, ui: &mut Ui, colors: WorkbenchColors, palette: &AppPalette) {
        let running_visible = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            egui::Id::unique("fm_transfer_running_overlay"),
            self.running.is_some(),
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        if running_visible && let Some(running) = &self.running {
            let progress = running
                .control
                .progress
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            ui.horizontal(|ui| {
                ui.spinner();
                ui.add(
                    egui::Label::new(format!(
                        "{}: {}/{} · {} · {}",
                        progress.title,
                        progress.done,
                        progress.total,
                        little_clip_core::file_inventory::format_size(progress.bytes),
                        display_path(&progress.current)
                    ))
                    .truncate(),
                );
                if ui
                    .add(ButtonRole::Secondary.button("Cancel operation", palette))
                    .clicked()
                {
                    running.control.cancel();
                }
            });
        }
        if !self.queue.is_empty() {
            ui.horizontal(|ui| {
                ui.label(format!("{} batches waiting", self.queue.len()));
                if ui
                    .add(ButtonRole::Secondary.button("Cancel waiting", palette))
                    .clicked()
                {
                    self.cancel_waiting();
                }
            });
        }
        if self.notice.is_some() {
            let dismiss_notice = ui
                .horizontal_wrapped(|ui| {
                    if let Some(notice) = &self.notice {
                        ui.colored_label(colors.warning, notice);
                    }
                    ui.add(ButtonRole::Secondary.button("Dismiss", palette))
                        .clicked()
                })
                .inner;
            if dismiss_notice {
                self.notice = None;
            }
        }
        let mut dismiss_report = None;
        for (index, report) in self.reports.iter().enumerate() {
            ui.horizontal_top(|ui| {
                report.show_summary(ui, index, colors);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if ui
                        .add(
                            clip_ui::ui_ext::icon_button(
                                Icon::Close,
                                clip_ui::ui_ext::CONTROL_ICON_SIZE,
                                colors.raised,
                                Some(colors.text_secondary),
                                palette,
                            )
                            .compact(),
                        )
                        .on_hover_text("Dismiss report")
                        .clicked()
                    {
                        dismiss_report = Some(index);
                    }
                });
            });
        }
        if let Some(index) = dismiss_report {
            self.reports.remove(index);
        }
    }

    fn conflict_ui(&mut self, ctx: &egui::Context, palette: &AppPalette) {
        let colors = WorkbenchColors::from_palette(palette);
        let Some(running) = &mut self.running else {
            return;
        };
        let conflict = running
            .control
            .progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .conflict
            .clone();
        let Some(conflict) = conflict else {
            return;
        };
        let mut decision = None;
        let mut cancel = false;
        egui::Window::new("Destination already exists")
            .id(egui::Id::unique("file_transfer_conflict"))
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(clip_ui::ui_ext::modal_window_frame(ctx, palette))
            .show(ctx, |ui| {
                cancel |= clip_ui::ui_ext::modal_header(
                    ui,
                    Some(Icon::Alert),
                    "Destination already exists",
                    palette,
                );
                egui::Frame::NONE
                    .fill(colors.recessed)
                    .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
                    .corner_radius(egui::CornerRadius::from(
                        clip_ui::ui_ext::CONTROL_CORNER_RADIUS,
                    ))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.label(format!("Source: {}", display_path(&conflict.source)));
                        ui.label(format!(
                            "Destination: {}",
                            display_path(&conflict.destination)
                        ));
                    });
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                ui.colored_label(colors.warning, "Replace discards the previous destination, including its contents if it is a folder. It cannot be undone here.");
                ui.checkbox(&mut running.apply_all, "Apply Replace or Skip to remaining conflicts in this batch");
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                ui.horizontal(|ui| {
                    if ui.add(ButtonRole::Destructive.button("Replace", palette)).clicked() { decision = Some(Decision::Replace); }
                    if ui.add(ButtonRole::Secondary.button("Skip", palette)).clicked() { decision = Some(Decision::Skip); }
                    cancel |= ui.add(ButtonRole::Secondary.button("Cancel batch", palette)).clicked();
                });
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                ui.horizontal(|ui| {
                    ui.label("Another name:");
                    ui.text_edit_singleline(&mut self.conflict_name);
                    if ui.add(ButtonRole::Primary.button("Use name", palette)).clicked() {
                        match super::super::edits::parse_name(&self.conflict_name) {
                            Ok(name) => decision = Some(Decision::Name(name)),
                            Err(error) => self.conflict_error = Some(error),
                        }
                    }
                });
                if let Some(error) = &self.conflict_error { ui.colored_label(colors.danger, error); }
            });
        cancel |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if cancel {
            running.control.cancel();
        } else if let Some(decision) = decision {
            running.control.decide(decision, running.apply_all);
            self.conflict_name.clear();
            self.conflict_error = None;
        }
    }

    fn confirmation_ui(&mut self, ctx: &egui::Context, palette: &AppPalette) {
        let colors = WorkbenchColors::from_palette(palette);
        let Some(confirmation) = &self.confirmation else {
            return;
        };
        let mut accept = false;
        let mut cancel = false;
        let title = if confirmation.permanent {
            "Delete permanently?"
        } else {
            "Move to Trash?"
        };
        egui::Window::new(title)
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(clip_ui::ui_ext::modal_window_frame(ctx, palette))
            .show(ctx, |ui| {
                cancel |= clip_ui::ui_ext::modal_header(ui, Some(Icon::Trash), title, palette);
                ui.label(format!("{} selected items", confirmation.paths.len()));
                if confirmation.permanent {
                    ui.colored_label(
                        colors.danger,
                        "This removes these files and folders permanently. There is no Undo.",
                    );
                }
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                egui::Frame::NONE
                    .fill(colors.recessed)
                    .stroke(egui::Stroke::new(1.0_f32, colors.border_subtle))
                    .corner_radius(egui::CornerRadius::from(
                        clip_ui::ui_ext::CONTROL_CORNER_RADIUS,
                    ))
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        for path in confirmation.paths.iter().take(10) {
                            ui.label(display_path(path));
                        }
                    });
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                ui.label(
                    egui::RichText::new("Enter confirms · Escape cancels.")
                        .small()
                        .color(colors.text_muted),
                );
                ui.add_space(clip_ui::ui_ext::SPACE_SM);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    accept = ui
                        .add(ButtonRole::Destructive.button(
                            if confirmation.permanent {
                                "Delete permanently"
                            } else {
                                "Move to Trash"
                            },
                            palette,
                        ))
                        .clicked();
                    cancel |= ui
                        .add(ButtonRole::Secondary.button("Cancel", palette))
                        .clicked();
                });
            });
        accept |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        cancel |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if accept {
            let confirmation = self.confirmation.take().expect("confirmed deletion");
            if self.enqueue(
                if confirmation.permanent {
                    Kind::Delete
                } else {
                    Kind::Trash
                },
                confirmation.paths,
            ) {
                let batch = self.queue.back_mut().expect("confirmed batch was enqueued");
                batch.expected = Some(confirmation.expected);
                batch.search_guards = confirmation.search_guards;
            }
        } else if cancel {
            self.confirmation = None;
        }
    }

    fn trash_ui(&mut self, ctx: &egui::Context, palette: &AppPalette) {
        let colors = WorkbenchColors::from_palette(palette);
        if !self.trash.open {
            return;
        }
        let mut close = !ctx.egui_wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut restore = false;
        egui::Window::new("Trash")
            .title_bar(false)
            .default_size([640.0, 420.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(clip_ui::ui_ext::modal_window_frame(ctx, palette))
            .show(ctx, |ui| {
                close |= clip_ui::ui_ext::modal_header(ui, Some(Icon::Trash), "Trash", palette);
                ui.horizontal(|ui| {
                    if ui
                        .add(ButtonRole::Secondary.button("Refresh", palette).compact())
                        .clicked()
                    {
                        self.trash.invalidate();
                    }
                    restore = ui
                        .add_enabled(
                            !self.trash.selected.is_empty(),
                            ButtonRole::Primary
                                .button("Restore selected", palette)
                                .compact(),
                        )
                        .clicked();
                    clip_ui::ui_ext::loading_icon_slot(
                        ui,
                        egui::Id::unique("fm_trash_busy"),
                        self.trash.pending.is_some(),
                        "Loading Trash…",
                    );
                });
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                ui.label(
                    egui::RichText::new(
                        "Restore returns files to their original folders and refuses to overwrite existing entries.",
                    )
                    .small()
                    .color(colors.text_muted),
                );
                if let Some(error) = &self.trash.error {
                    ui.colored_label(colors.danger, error);
                }
                ui.add_space(clip_ui::ui_ext::SPACE_XS);
                if self.trash.items.is_empty() && self.trash.pending.is_none() {
                    ui.allocate_ui_with_layout(
ui.available_size(),
                        egui::Layout::centered_and_justified(egui::Direction::TopDown),
                        |ui| {
                            clip_ui::ui_ext::empty_state(
                                ui,
                                Icon::Trash,
                                "Trash is empty.",
                                Some("Deleted files appear here for recovery."),
                                palette,
                            );
                        },
                    );
                } else {
                    egui::ScrollArea::vertical()
.min_scrolled_height(0.).auto_shrink([false,false])
                        .show_rows(
                        ui,
                        28.0,
                        self.trash.items.len(),
                        |ui, range| {
                            for index in range {
                                let item = &self.trash.items[index];
                                let mut selected = self.trash.selected.contains(&item.id);
                                if ui
                                    .checkbox(&mut selected, display_path(&item.original_path()))
                                    .changed()
                                {
                                    if selected {
                                        self.trash.selected.insert(item.id.clone());
                                    } else {
                                        self.trash.selected.remove(&item.id);
                                    }
                                }
                            }
                        },
                    );
                }
            });
        close |= ctx.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        if restore {
            let items: Vec<_> = self
                .trash
                .items
                .iter()
                .filter(|item| self.trash.selected.contains(&item.id))
                .cloned()
                .collect();
            let ids = items
                .iter()
                .map(|item| std::path::PathBuf::from(&item.id))
                .collect();
            self.enqueue(Kind::Restore(items), ids);
            self.trash.open = false;
        }
        if close {
            self.trash.open = false;
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::file_manager) enum SelectionAction {
    Compare,
    Copy,
    Cut,
    Paste,
    Trash,
    Delete,
}

pub(in crate::file_manager) fn selection_buttons(
    ui: &mut Ui,
    selected: bool,
    can_paste: bool,
    can_mutate: bool,
    can_compare: bool,
) -> Option<SelectionAction> {
    if can_compare && ui.button("Compare").clicked() {
        return Some(SelectionAction::Compare);
    }
    let mut action = None;
    for (label, enabled, candidate) in [
        ("Copy", selected, SelectionAction::Copy),
        ("Cut", selected && can_mutate, SelectionAction::Cut),
        ("Paste", can_paste, SelectionAction::Paste),
        (
            "Move to Trash",
            selected && can_mutate,
            SelectionAction::Trash,
        ),
        (
            "Delete permanently…",
            selected && can_mutate,
            SelectionAction::Delete,
        ),
    ] {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            action = Some(candidate);
        }
    }
    action
}
