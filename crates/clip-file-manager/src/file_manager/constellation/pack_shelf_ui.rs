//! Compact drum rack, selected-pad editor, and reference-pack browser.

use super::ConstellationState;
use clip_ui::buttons::ButtonRole;
use egui::{Rect, Stroke, Vec2};
use little_clip_core::palette::AppPalette;
use std::path::Path;
use std::time::{Duration, Instant};

impl ConstellationState {
    /// Triggers configured pads or assigns the selected sample with Shift+key.
    ///
    /// Uses unshifted logical characters and each event's modifiers. The caller
    /// checks the active layer and focus before this method drains key presses.
    pub(super) fn handle_shelf_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        let native = egui_winit::take_logical_key_presses(ctx);
        if ctx.input_mut(|input| {
            input.consume_key(egui::Modifiers::CTRL, egui::Key::Y)
                || input.consume_key(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::Z)
        }) {
            self.undo_bank(true);
            return;
        }
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Z)) {
            self.undo_bank(false);
            return;
        }
        let presses: Vec<_> = if native.is_empty() {
            // Synthetic egui input covers the characters represented by Key.
            // Native input also keeps punctuation outside that set.
            ctx.input(|input| {
                input
                    .events
                    .iter()
                    .filter_map(|event| {
                        let egui::Event::Key {
                            key,
                            physical_key,
                            pressed: true,
                            modifiers,
                            ..
                        } = event
                        else {
                            return None;
                        };
                        let index = self
                            .pad_keys
                            .iter()
                            .position(|character| {
                                egui::Key::from_name(&character.to_string()) == Some(*key)
                            })
                            .or_else(|| {
                                modifiers
                                    .shift
                                    .then(|| {
                                        self.pad_keys.iter().position(|character| {
                                            physical_key.is_some()
                                                && egui::Key::from_name(&character.to_string())
                                                    == *physical_key
                                        })
                                    })
                                    .flatten()
                            });
                        index.map(|index| (index, *modifiers, Some(*key)))
                    })
                    .collect()
            })
        } else {
            native
                .iter()
                .filter_map(|press| {
                    self.pad_keys
                        .iter()
                        .position(|key| *key == press.character.to_ascii_lowercase())
                        .map(|index| (index, press.modifiers, press.egui_key))
                })
                .collect()
        };
        let presses: Vec<_> = presses
            .into_iter()
            .filter(|(_, modifiers, _)| {
                !(modifiers.ctrl || modifiers.alt || modifiers.command || modifiers.mac_cmd)
            })
            .collect();
        ctx.input_mut(|input| input.events.retain(|event| {
            !matches!(event, egui::Event::Key { key, modifiers, pressed: true, .. } if presses.iter().any(|(_, handled_modifiers, handled_key)| *handled_key == Some(*key) && handled_modifiers == modifiers))
        }));
        let actions = presses
            .into_iter()
            .map(|(index, modifiers, _)| (index, modifiers.shift));
        for (slot_idx, assign) in actions {
            if assign {
                if let Some(sample) = self
                    .samples
                    .iter()
                    .find(|sample| Some(&sample.file_path) == self.selected_path.as_ref())
                    .cloned()
                {
                    self.add_sample_to_slot(slot_idx, &sample);
                    self.slot_flash[slot_idx] = Some(Instant::now());
                }
            } else {
                self.playback.lock().unwrap().show_midi_notes = false;
                self.trigger_slot(slot_idx);
            }
        }
    }

    /// Renders the sixteen-pad rack and only the selected pad's layer controls.
    pub fn render_pack_shelf(
        &mut self,
        ui: &mut egui::Ui,
        current_folder: &Path,
        palette: &AppPalette,
    ) {
        let shelf_rect = ui.available_rect_before_wrap();
        ui.spacing_mut().interact_size.y = 24.0;
        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
        self.render_history_controls(ui, palette);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.writing_pack(),
                        ButtonRole::Primary.button("Save pack", palette).compact(),
                    )
                    .clicked()
                {
                    let root = self
                        .current_indexed_folder
                        .as_deref()
                        .unwrap_or(current_folder);
                    self.save_bank(root.to_path_buf(), self.pack_bank.clone());
                }
                let width = ui.available_width().max(40.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.pack_bank.name)
                        .desired_width(width)
                        .hint_text("Pack name"),
                );
            });
        });
        ui.add_space(4.0);
        self.render_pad_grid(ui);
        ui.add_space(4.0);
        if super::ui::outlined_toggle(
            ui,
            "Override MIDI velocity",
            self.pack_bank.override_velocity,
            ui.visuals().hyperlink_color,
        )
        .on_hover_text("Force every MIDI hit to maximum velocity (127)")
        .clicked()
        {
            self.pack_bank.override_velocity = !self.pack_bank.override_velocity;
        }
        if let Some((message, time)) = &self.browser_status {
            let elapsed = time.elapsed();
            if elapsed < Duration::from_secs(5) {
                ui.ctx()
                    .request_repaint_after(Duration::from_secs(5).saturating_sub(elapsed));
                let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
                egui::Area::new(ui.scope_id().with("pack-shelf-status-toast"))
                    .order(egui::Order::Foreground)
                    .fade_in(false)
                    .pivot(egui::Align2::CENTER_BOTTOM)
                    .fixed_pos(egui::Pos2::new(
                        shelf_rect.center().x,
                        (shelf_rect.bottom() - 8.0).max(shelf_rect.top() + 36.0),
                    ))
                    .show(ui.ctx(), |ui| {
                        ui.set_max_width((shelf_rect.width() - 16.0).max(140.0));
                        egui::Frame::NONE
                            .fill(colors.panel)
                            .stroke(Stroke::new(1.0_f32, colors.border_subtle))
                            .corner_radius(egui::CornerRadius::from(
                                clip_ui::ui_ext::CONTROL_CORNER_RADIUS,
                            ))
                            .inner_margin(egui::Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new(message).small());
                            });
                    });
            }
        }
    }

    fn render_pad_grid(&mut self, ui: &mut egui::Ui) {
        self.pad_drop_targets.clear();
        if ui.input(|input| !input.modifiers.shift || input.key_pressed(egui::Key::Escape)) {
            self.choke_anchor = None;
        }
        let mut hovered = None;
        let (playing, show_midi_notes): ([bool; super::sample_pack::NUM_SLOTS], bool) = {
            let rack = self.playback.lock().unwrap();
            (
                std::array::from_fn(|index| {
                    rack.voices[index].iter().any(|player| !player.empty())
                }),
                rack.show_midi_notes,
            )
        };
        let gap = 5.0;
        let width =
            ((ui.available_width().min(ui.clip_rect().width()) - gap * 3.0) / 4.0).max(28.0);
        let pad_height = ((ui.available_height() - gap * 3.0 - 60.0) / 4.0).clamp(28.0, width);
        let links = ui.painter().add(egui::Shape::Noop);
        ui.scope(|ui| {
            ui.spacing_mut().interact_size.y = pad_height;
            ui.spacing_mut().item_spacing = Vec2::new(gap, gap);
            for row in (0..4).rev() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for col in 0..4 {
                        let index = row * 4 + col;
                        let slot = &self.pack_bank.slots[index];
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(width, pad_height),
                            egui::Sense::click_and_drag(),
                        );
                        let unavailable = slot
                            .samples
                            .iter()
                            .any(|sample| self.failed_audio.contains(&sample.file_path));
                        let loading = slot.samples.iter().any(|sample| {
                            sample.cached_audio.is_none()
                                && !self.failed_audio.contains(&sample.file_path)
                        });
                        let flashing = self.slot_flash[index]
                            .is_some_and(|time| time.elapsed() < Duration::from_millis(150));
                        if flashing {
                            ui.ctx().request_repaint_after(Duration::from_millis(16));
                        }
                        let painter = ui.painter_at(rect);
                        let visuals = ui.visuals().clone();
                        let fill = if flashing || response.hovered() {
                            visuals.widgets.hovered.bg_fill
                        } else {
                            visuals.widgets.inactive.weak_bg_fill
                        };
                        let stroke = if self.selected_slot == index {
                            Stroke::new(1.5_f32, visuals.text_color())
                        } else {
                            visuals.widgets.noninteractive.bg_stroke
                        };
                        painter.rect(rect, 4.0, fill, stroke, egui::StrokeKind::Middle);
                        let key = if show_midi_notes {
                            super::ui::freq_to_note_str(
                                440.0 * 2.0_f32.powf((36.0 + index as f32 - 69.0) / 12.0),
                            )
                        } else {
                            self.pad_keys[index].to_ascii_uppercase().to_string()
                        };
                        painter.text(
                            rect.min + Vec2::new(7.0, 4.0),
                            egui::Align2::LEFT_TOP,
                            key,
                            egui::FontId::monospace(if pad_height < 44.0 { 10.0 } else { 14.0 }),
                            visuals.text_color(),
                        );
                        Self::paint_pad_status(
                            ui,
                            index,
                            rect,
                            slot,
                            unavailable,
                            loading,
                            playing[index],
                        );
                        let font_size = if pad_height >= 56.0 { 12.0 } else { 9.0 };
                        let line_height = font_size + 1.0;
                        let text_top = if pad_height < 44.0 { 15.0 } else { 22.0 };
                        let capacity = ((pad_height - text_top - 3.0) / line_height)
                            .floor()
                            .max(1.0) as usize;
                        let overflow = slot.samples.len() > capacity;
                        let visible = if overflow && capacity > 1 {
                            capacity - 1
                        } else {
                            capacity
                        };
                        let titles = slot
                            .samples
                            .iter()
                            .take(visible)
                            .map(|sample| sample.filename.as_str())
                            .chain((overflow && capacity > 1).then_some("…"));
                        for (line, title) in titles.enumerate() {
                            let limit = ((width - 12.0) / 5.0).max(3.0) as usize;
                            let label = if overflow && capacity == 1 {
                                format!(
                                    "{}…",
                                    title
                                        .chars()
                                        .take(limit.saturating_sub(1))
                                        .collect::<String>()
                                )
                            } else {
                                super::ui::short_label(title, limit)
                            };
                            painter.text(
                                rect.left_top()
                                    + Vec2::new(7.0, text_top + line as f32 * line_height),
                                egui::Align2::LEFT_TOP,
                                label,
                                egui::FontId::proportional(font_size),
                                visuals.text_color(),
                            );
                        }
                        if let Some(category) =
                            slot.samples.first().and_then(|sample| sample.category)
                        {
                            painter.line_segment(
                                [
                                    rect.left_bottom() + Vec2::new(5.0, -2.0),
                                    rect.right_bottom() + Vec2::new(-5.0, -2.0),
                                ],
                                Stroke::new(2.0_f32, category.color()),
                            );
                        }
                        self.pad_drop_targets
                            .push((rect.intersect(ui.clip_rect()), index));
                        let native_hover =
                            self.pad_drop_hover.is_some_and(|pos| rect.contains(pos));
                        if response
                            .dnd_hover_payload::<crate::file_manager::transfers::FileDrag>()
                            .is_some()
                            || native_hover
                        {
                            painter.rect_stroke(
                                rect.shrink(1.0),
                                4.0,
                                Stroke::new(2.0_f32, visuals.selection.stroke.color),
                                egui::StrokeKind::Middle,
                            );
                        }
                        if response.hovered() {
                            hovered = Some(index);
                        }
                        let title = self.pad_tooltip(
                            index,
                            unavailable,
                            loading,
                            playing[index],
                            ui.input(|input| input.modifiers.alt),
                        );
                        self.handle_pad_response(ui, index, &response, title);
                    }
                });
                if row != 0 {
                    ui.add_space(gap - ui.spacing().item_spacing.y.min(gap));
                }
            }
        });
        self.paint_mute_links(ui, hovered, links);
        ui.weak(self.mute_group_hint(hovered));
    }

    /// Keeps transient readiness and explicit pad flags out of the assignment logic.
    fn paint_pad_status(
        ui: &mut egui::Ui,
        index: usize,
        rect: Rect,
        slot: &super::sample_pack::PackSlot,
        unavailable: bool,
        loading: bool,
        playing: bool,
    ) {
        let painter = ui.painter_at(rect);
        let visuals = ui.visuals().clone();
        if slot.choke_group != 0 {
            painter.text(
                rect.right_top() + Vec2::new(-6.0, 6.0),
                egui::Align2::RIGHT_TOP,
                format!("G{} {}", slot.choke_group, slot.choke_priority_label()),
                egui::FontId::monospace(9.0),
                visuals.weak_text_color(),
            );
        }
        if slot.mute || slot.solo {
            painter.text(
                rect.min + Vec2::new(22.0, 6.0),
                egui::Align2::LEFT_TOP,
                if slot.mute { "M" } else { "S" },
                egui::FontId::monospace(9.0),
                visuals.weak_text_color(),
            );
        }
        let loading = clip_ui::ui_ext::debounced_busy(
            ui.ctx(),
            ui.scope_id().with(("pad", index)),
            loading,
            clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        let state_pos = rect.right_top() + Vec2::new(-28.0, 10.0);
        if unavailable {
            painter.circle_filled(state_pos, 3.0, visuals.error_fg_color);
        } else if loading {
            ui.put(
                Rect::from_center_size(state_pos, Vec2::splat(10.0)),
                egui::Spinner::new().size(10.0),
            );
        } else if playing {
            painter.circle_filled(state_pos, 3.0, visuals.selection.stroke.color);
        }
    }

    fn pad_tooltip(
        &self,
        index: usize,
        unavailable: bool,
        loading: bool,
        playing: bool,
        detailed: bool,
    ) -> Option<String> {
        let slot = &self.pack_bank.slots[index];
        if !detailed {
            return (slot.choke_group == 0).then(|| {
                format!(
                    "{} · MIDI {}\n{}\nClick: reveal next layer · Shift+right-click: link · Alt: details",
                    self.pad_keys[index].to_ascii_uppercase(),
                    36 + index,
                    slot.samples
                        .first()
                        .map_or("Empty pad", |sample| sample.filename.as_str())
                )
            });
        }
        let mut title = slot.display_title();
        if unavailable {
            title.push_str("\nSome sources are unavailable or could not be decoded.");
        }
        if loading {
            title.push_str("\nPreparing audio…");
        }
        if playing {
            title.push_str("\nPlaying");
        }
        if slot.choke_group != 0 {
            title.push_str(&format!(
                "\nChoke group {} · priority {} (ties: latest hit)",
                slot.choke_group,
                slot.choke_priority_label()
            ));
        }

        Some(title)
    }

    pub(super) fn assign_selected_to_pad(&mut self, index: usize) {
        if let Some(sample) = self
            .samples
            .iter()
            .find(|sample| Some(&sample.file_path) == self.selected_path.as_ref())
            .cloned()
        {
            self.add_sample_to_slot(index, &sample);
        }
    }

    pub(super) fn render_selected_pad(
        &mut self,
        ui: &mut egui::Ui,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        // Compact chrome keeps the waveform and performance strip within the dock.
        ui.spacing_mut().interact_size.y = 22.0;
        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
        ui.spacing_mut().item_spacing.y = 4.0;
        let index = self.selected_slot;
        self.render_selected_pad_header(ui, index, palette);
        let slot = &mut self.pack_bank.slots[index];
        if slot.samples.is_empty() {
            ui.weak("Select a sample on the map, then Add selected or Shift+click a pad.");
        }
        let mut remove = None;
        let mut studio_layer = None;
        // One layer at a time keeps the waveform and controls at a predictable height.
        let layer_id = ui.scope_id().with(("edited_layer", index));
        let mut selected_layer =
            self.selected_layers[index].min(slot.samples.len().saturating_sub(1));
        if !slot.samples.is_empty() {
            use crate::ui_tabs::{Tab, TabBar};
            let labels: Vec<_> = slot
                .samples
                .iter()
                .map(|sample| super::ui::short_label(&sample.filename, 22))
                .collect();
            let tabs: Vec<_> = labels
                .iter()
                .enumerate()
                .map(|(layer, label)| Tab::new(layer, label))
                .collect();
            let (selection, closed) =
                TabBar::new(layer_id, selected_layer, &tabs, palette).show_closable(ui);
            if let Some(layer) = selection {
                selected_layer = layer;
            }
            remove = closed;
            self.selected_layers[index] = selected_layer;
        }
        let retrigger = &mut slot.retrigger;
        for (layer, sample) in slot
            .samples
            .iter_mut()
            .enumerate()
            .filter(|(layer, _)| *layer == selected_layer)
        {
            ui.push_id((index, layer), |ui| {
                ui.add_space(4.0);
                let width = ui.available_width();
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(68.0, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            super::mixer_controls::mixer(ui, sample);
                        },
                    );
                    let wave = Rect::from_min_size(
                        ui.cursor().min,
                        Vec2::new((width - 78.0).max(80.0), 200.0),
                    );
                    let mut canvas = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(wave)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    canvas.set_clip_rect(ui.clip_rect().intersect(Rect::from_min_max(
                        wave.min,
                        egui::pos2(wave.right(), ui.clip_rect().bottom()),
                    )));
                    Self::render_layer_waveform(&mut canvas, sample);
                    if super::mixer_controls::layer_strip(&mut canvas, sample, retrigger, palette) {
                        studio_layer = Some(layer);
                    }
                    // Reserve actual contents, not the canvas's generous layout hint.
                    ui.allocate_rect(canvas.min_rect(), egui::Sense::hover());
                });
            });
        }
        if let Some(layer) = remove {
            slot.samples.remove(layer);
            if layer < selected_layer {
                selected_layer -= 1;
            }
            self.selected_layers[index] = selected_layer.min(slot.samples.len().saturating_sub(1));
        }
        if let Some(layer) = studio_layer {
            self.request_pad_studio(index, layer);
        }
    }

    fn render_selected_pad_header(
        &mut self,
        ui: &mut egui::Ui,
        index: usize,
        palette: &AppPalette,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} · Pad {}", self.pad_keys[index].to_ascii_uppercase(), index + 1));
            if super::ui::outlined_toggle(ui, "Mute", self.pack_bank.slots[index].mute, ui.visuals().hyperlink_color).clicked() {
                self.pack_bank.slots[index].mute = !self.pack_bank.slots[index].mute;
            }
            if super::ui::outlined_toggle(ui, "Solo", self.pack_bank.slots[index].solo, ui.visuals().hyperlink_color).clicked() {
                self.pack_bank.slots[index].solo = !self.pack_bank.slots[index].solo;
            }
            let group = self.pack_bank.slots[index].choke_group;
            if group == 0 {
                ui.weak("No mute group").on_hover_text("Shift+right-click consecutive pads to link them: first High, second Medium, then Low.");
            } else {
                ui.menu_button(format!("Group {group} · {}", self.pack_bank.slots[index].choke_priority_label()), |ui| self.render_mute_group_menu(ui, index))
                    .response.on_hover_text("Change choke priority or leave the group. Right-click a pad for the same controls.");
            }
            ui.menu_button("Pad actions", |ui| {
                if ui.add_enabled(self.selected_path.is_some(), egui::Button::new("Add map sample")).clicked() { self.assign_selected_to_pad(index); ui.close(); }
                if ui.button("Clear pad").clicked() { self.clear_slot(index); ui.close(); }
            });
            if self.pack_bank.slots[index].samples.iter().any(|sample| self.failed_audio.contains(&sample.file_path)) && ui.add(ButtonRole::Secondary.button("Retry audio", palette).small()).clicked() {
                for sample in &self.pack_bank.slots[index].samples { self.failed_audio.remove(&sample.file_path); }
            }
        });
    }

    /// Browses saved reference packs in the rack's side panel, keeping the map visible.
    pub fn render_pack_browser(
        &mut self,
        ui: &mut egui::Ui,
        current_folder: &Path,
        palette: &AppPalette,
    ) {
        ui.horizontal(|ui| {
            ui.strong("Saved packs");
            if ui
                .add(ButtonRole::Secondary.button("Refresh", palette).small())
                .clicked()
            {
                self.refresh_browser_packs(current_folder);
            }
        });
        if self.browser_packs.is_empty() {
            ui.weak("No saved packs here yet. Save a pack from the Rack tab.");
        }
        let mut preview = None;
        egui::ScrollArea::vertical()
            .id_salt("saved_pack_list")
            .max_height(150.0)
            .min_scrolled_height(0.0)
            .show(ui, |ui| {
                for (index, summary) in self.browser_packs.iter().enumerate() {
                    let folder = summary
                        .folder_path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    if super::ui::outlined_toggle(
                        ui,
                        folder.as_ref(),
                        self.browser_selected_idx == Some(index),
                        ui.visuals().hyperlink_color,
                    )
                    .clicked()
                    {
                        self.browser_selected_idx = Some(index);
                        preview = Some(summary.folder_path.clone());
                    }
                }
            });
        if let Some(path) = preview {
            self.stop_playback();
            self.browser_preview = None;
            self.load_browser_bank(path, false);
        }
        ui.separator();
        let Some(summary) = self
            .browser_selected_idx
            .and_then(|index| self.browser_packs.get(index))
            .cloned()
        else {
            ui.weak("Select a pack to inspect its pads or load it into the rack.");
            return;
        };
        ui.strong(&summary.name);
        ui.weak(format!(
            "{} pads · {} samples",
            summary.slot_count, summary.sample_count
        ));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(ButtonRole::Secondary.button("Load pack", palette))
                .clicked()
            {
                self.load_browser_bank(summary.folder_path.clone(), true);
            }
            if ui
                .add_enabled(
                    !self.writing_pack(),
                    ButtonRole::Secondary.button("Save new version", palette),
                )
                .on_hover_text("Save the current rack as a new version of this pack")
                .clicked()
            {
                let mut bank = self.pack_bank.clone();
                bank.name = summary.name.clone();
                let root = self
                    .current_indexed_folder
                    .as_deref()
                    .unwrap_or(current_folder);
                self.save_bank(root.to_path_buf(), bank);
            }
            if ui
                .add_enabled(
                    !self.writing_pack(),
                    ButtonRole::Destructive.button("Delete", palette),
                )
                .clicked()
            {
                self.delete_bank(summary.folder_path.clone());
            }
        });
        let mut audition = None;
        egui::ScrollArea::vertical()
            .id_salt("saved_pack_preview")
            .min_scrolled_height(0.0)
            .show(ui, |ui| {
                let preview_id = ui.scope_id().with("saved-pack-preview-load");
                if let Some((_, bank)) = self
                    .browser_preview
                    .as_ref()
                    .filter(|(path, _)| path == &summary.folder_path)
                {
                    clip_ui::ui_ext::debounced_busy(
                        ui.ctx(),
                        preview_id,
                        false,
                        clip_ui::ui_ext::LOADING_SHOW_DELAY_SECS,
                    );
                    for (index, slot) in bank
                        .slots
                        .iter()
                        .enumerate()
                        .filter(|(_, slot)| !slot.is_empty())
                    {
                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    ButtonRole::Secondary
                                        .button(format!("Play {}", index + 1), palette)
                                        .small(),
                                )
                                .clicked()
                            {
                                audition = Some(slot.samples.clone());
                            }
                            ui.label(slot.display_title());
                        });
                    }
                } else {
                    clip_ui::ui_ext::loading_slot(
                        ui,
                        preview_id,
                        true,
                        Some("Loading pack…"),
                        140.0,
                        palette,
                    );
                }
                if let Some((message, _)) = &self.browser_status {
                    ui.label(message);
                }
            });
        if let Some(samples) = audition {
            self.stop_playback();
            self.audition_layers(&samples);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::Pos2;

    #[test]
    fn inset_end_handle_trims_without_moving_the_start() {
        let ctx = egui::Context::default();
        let mut sample = super::super::sample_pack::SlotSample::new(
            "hit.wav".into(),
            "hit.wav".into(),
            None,
            1.0,
        );
        let mut frame = |events| {
            clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(640.0, 180.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ui, |ui| {
                                ConstellationState::render_layer_waveform(ui, &mut sample);
                            })
                    });
                },
            )
        };
        frame(vec![]);
        let end = Pos2::new(628.0, 40.0);
        frame(vec![
            egui::Event::PointerMoved(end),
            egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
        let trimmed = Pos2::new(420.0, 40.0);
        frame(vec![egui::Event::PointerMoved(trimmed)]);
        frame(vec![egui::Event::PointerButton {
            pos: trimmed,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(sample.start_sec, 0.0);
        assert!((sample.end_sec - 408.0 / 616.0).abs() < 0.001);
    }

    #[test]
    fn browser_status_toast_keeps_pad_heights_invariant() {
        let ctx = egui::Context::default();
        let palette = AppPalette::default();
        let mut state = ConstellationState::new();
        let folder = Path::new("/samples");
        let measure = |state: &mut ConstellationState, time: f64| -> Vec<Rect> {
            let _ = clip_ui::test_support::run_frame(
                &ctx,
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(360.0, 520.0))),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ui, |ui| {
                                state.render_pack_shelf(ui, folder, &palette);
                            });
                    });
                },
            );
            state
                .pad_drop_targets
                .iter()
                .map(|(rect, _)| *rect)
                .collect()
        };

        let baseline = measure(&mut state, 0.0);
        assert_eq!(baseline.len(), super::super::sample_pack::NUM_SLOTS);
        state.browser_status = Some(("Saved pack".into(), Instant::now()));
        let with_status = measure(&mut state, 0.1);
        assert_eq!(baseline, with_status);
    }
}
