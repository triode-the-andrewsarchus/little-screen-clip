use super::*;

/// Keep contextual actions reachable without pushing search and results below the audio dock.
fn palette_banner(
    ui: &mut egui::Ui,
    slots: &[&str],
    colors: ui_appearance::WorkbenchColors,
    actions: impl FnOnce(&mut egui::Ui),
) {
    let compact = ui.available_height() < PALETTE_COMPACT_HEIGHT;
    let row = |ui: &mut egui::Ui| {
        let shortcuts = "[Space] Hands · [1] L+L1 · [2] L+L2 · [3] 3 Left · [0] L only";
        let selection = ui.label(
            egui::RichText::new(format!("Selected ({}): {}", slots.len(), slots.join(" + ")))
                .color(colors.accent)
                .strong(),
        );
        if compact {
            selection.on_hover_text(shortcuts);
        } else {
            ui.label(
                egui::RichText::new(shortcuts)
                    .color(colors.text_muted)
                    .small(),
            );
        }
        actions(ui);
    };
    if compact {
        egui::ScrollArea::horizontal()
            .id_salt("compact_palette_banner")
            .show(ui, |ui| ui.horizontal(row));
    } else {
        ui.horizontal_wrapped(row);
    }
}

impl WorkbenchApp {
    fn text_preview_button(
        &mut self,
        ui: &mut egui::Ui,
        slot: SlotId,
        path: Option<PathBuf>,
        markdown: bool,
    ) {
        let item = self.state.get(slot);
        let discovered = item.and_then(|item| self.palette_item(item));
        let diagram = discovered.and_then(|item| item.diagram);
        let (label, icon, hint) = if let Some(format) = diagram {
            (
                format!("Edit {}", format.name()),
                Icon::NodeTree,
                "Open the graphical editor and its source",
            )
        } else if markdown {
            (
                "Preview Markdown".into(),
                Icon::Book,
                "Open the formatted document and its source",
            )
        } else {
            (
                "View Text / Code".into(),
                Icon::Text,
                "Open text with syntax highlighting, line wrapping and search",
            )
        };
        let button = contextual_palette_action_button(Some(icon), label, &self.ui_palette);
        let ready = self.palette_ops_job.is_none() && self.text_load_job.is_none();
        if ui_ext::on_hover_text_with_disabled_reason(
            ui.add_enabled(ready, button),
            hint,
            "Wait for the current preview or action list to finish loading.",
        )
        .clicked()
        {
            if let Some(path) = path {
                self.start_text_file_load(path);
            } else if let Some(text) = item.and_then(ClipItem::to_clipboard_text) {
                self.start_text_preview_load(text, None, None);
            }
        } else if let Some(item) = item
            && discovered.is_some_and(|d| d.choose_diagram)
        {
            let button = contextual_palette_action_button(
                Some(Icon::NodeTree),
                "Diagram…",
                &self.ui_palette,
            );
            let response = ui
                .push_id(item.id, |ui| ui.add_enabled(ready, button))
                .inner
                .on_hover_text("Choose a diagram format for this clipboard text");
            if ready
                && let Some(format) = clip_studios::text_editor::diagram_format_popup(&response)
                && let Some(text) = item.to_clipboard_text()
            {
                self.start_text_preview_load(text, None, Some(format));
            }
        }
    }
}

impl eframe::App for WorkbenchApp {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.tools.art.capturing() {
            [0.; 4]
        } else {
            egui::Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.tools.release_gpu(gl);
        crate::release_vectors(&mut self.vector_runtime, gl);
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let hold = self.hold_studio_window(ctx);
        self.tools.closing(ctx, hold);
        let active = if let WorkbenchView::Tools(category) = self.view {
            Some(category)
        } else {
            self.tools.suspend();
            None
        };
        self.tools
            .poll_files(ctx, active.filter(|_| !self.modal_active()));
        // Apply the fixed appearance to egui on the first frame or mode changes.
        if !self.appearance_applied {
            ui_appearance::apply_visuals(ctx, &self.ui_palette);
            self.appearance_applied = true;
        }

        self.poll_daemon_mutation(ctx);

        while let Ok(result) = self.state_rx.try_recv() {
            match result {
                Ok(state) => {
                    self.state = state;
                    self.dirty_mirror = true;
                    self.mirror_error = None;
                    self.selected_action_index = 0;
                }
                Err(error) => self.set_status_message(format!("Could not load clipboard: {error}")),
            }
            self.state_loaded = true;
            if let Some(binary) = self.startup_comparison.take() {
                if binary {
                    self.open_binary_diff_viewer();
                } else {
                    self.open_diff_viewer();
                }
                if self.viewer.is_none() {
                    self.advance_startup();
                }
            }
            ctx.request_repaint();
        }
        self.poll_palette_ops(ctx);

        self.appearance_sync.poll(ctx);

        self.poll_rolling_editor_load(ctx);
        self.poll_preview_loads(ctx);
        self.tick_viewer(ctx);
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();

        if self.tools.art.overlay(ctx) {
            return;
        }
        root.set_style(ctx.global_style());
        self.tools.tick(root);

        let daemon_busy_visible = ui_ext::debounced_busy(
            ctx,
            egui::Id::unique("wb_daemon_mutation_busy"),
            self.daemon_mutation.is_some(),
            ui_ext::LOADING_SHOW_DELAY_SECS,
        );
        egui::Area::new(egui::Id::unique("workbench_notices"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fade_in(false)
            .anchor(egui::Align2::RIGHT_CENTER, [-ui_ext::SPACE_MD, 0.0])
            .show(ctx, |ui| {
                ui.set_max_width((ctx.content_rect().width() * 0.45).min(420.0));
                if daemon_busy_visible {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(ui_ext::CONTROL_ICON_SIZE));
                            ui.label("Finishing clipboard operation…");
                        });
                    });
                }
                self.appearance_sync.render(ui, &self.ui_palette);
                self.render_rolling_editor_status(ui);
            });
        if self.render_modal_viewers(root) {
            self.tools.suspend();
            self.palette_search_needs_focus = true;
            return;
        }

        if self.mirror_animated {
            self.dirty_mirror = true;
            ctx.request_repaint_after(Duration::from_millis(80));
        }

        self.handle_global_shortcuts(ctx);

        self.render_workbench_header(root);
        self.retire_hidden_rolling_audio();

        let mut host_action = None;

        if self.rolling_audio_visible()
            && let Some(strip) = &mut self.rolling_audio_strip
        {
            let strip_colors =
                crate::ui_appearance::WorkbenchColors::from_palette(&self.ui_palette);
            egui::Panel::bottom("rolling_audio_strip_panel")
                .min_size(100.0)
                .frame(
                    egui::Frame::NONE
                        .fill(strip_colors.canvas)
                        .inner_margin(egui::Margin::from(egui::vec2(
                            crate::ui_ext::PANEL_INSET,
                            crate::ui_ext::FOOTER_INSET_Y,
                        )))
                        .stroke(egui::Stroke::new(1.0_f32, strip_colors.border_subtle)),
                )
                .show(root, |ui| {
                    strip.render_ui(ui, &self.ui_palette, &mut host_action);
                });
        }

        if let Some(host_action) = host_action {
            self.apply_rolling_audio_action(host_action, ctx);
        }

        egui::CentralPanel::default().show(root, |ui| {
            if self.tools.find(ui, &mut self.view, &self.state) {
                return;
            }
            ui.visuals_mut().override_text_color =
                Some(hex_to_c32(&self.ui_palette.colors.text_primary));
            show_workbench_footer(ui, self.view, &mut self.status_msg, &self.ui_palette);

            if self.view != WorkbenchView::Palette {
                self.palette_search_needs_focus = true;
            }

            match self.view {
                WorkbenchView::Palette => {
                    let text_preview_action = self.check_inspector_text_preview();

                    // Selected slots banner & shortcuts
                    let slot_labels: Vec<&str> =
                        self.selected_slots.iter().map(|s| s.label()).collect();
                    let first_audio_item = self.selected_slots.iter().find_map(|s| {
                        let item = self.state.get(*s)?;
                        let path = self.palette_item(item)?.audio.clone()?;
                        Some((path, item.title.clone()))
                    });
                    let first_image_item = self.selected_slots.iter().find_map(|slot| {
                        let item = self.state.get(*slot)?;
                        let discovery = self.palette_item(item)?;
                        discovery
                            .image
                            .then(|| (*slot, discovery.image_path.clone()))
                    });

                    let mut open_diff_requested = false;
                    let mut open_spreadsheet_requested = None;
                    let mut open_midi_requested = None;

                    let colors = ui_appearance::WorkbenchColors::from_palette(&self.ui_palette);
                    palette_banner(ui, &slot_labels, colors, |ui| {
                        if let Some((path, title)) = first_audio_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let audio_btn = contextual_palette_action_button(
                                Some(Icon::Audio),
                                "Preview & Slice Audio",
                                &self.ui_palette,
                            );
                            if ui.add(audio_btn).clicked() {
                                self.open_clipboard_audio(path, title);
                            }
                        }

                        if let Some((slot, path)) = first_image_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let img_btn = contextual_palette_action_button(
                                Some(Icon::Image),
                                "Preview & Edit Image",
                                &self.ui_palette,
                            );
                            if ui.add(img_btn).clicked() {
                                let item = self.state.get(slot).unwrap().clone();
                                self.start_image_item_load(&item, path);
                            }
                        }

                        if self.can_compare_selected_images() {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let diff_btn = contextual_palette_action_button(
                                Some(Icon::Diff),
                                "Compare Images",
                                &self.ui_palette,
                            );
                            if ui
                                .add(diff_btn)
                                .on_hover_text(
                                    "Open interactive visual diff comparing the 2 images",
                                )
                                .clicked()
                            {
                                open_diff_requested = true;
                            }
                        }

                        let selected_files = self.selected_slots.iter().filter_map(|slot| {
                            let item = self.state.get(*slot)?;
                            Some((item, self.palette_item(item)?.file.as_ref()?))
                        });
                        let first_pdf_item = selected_files
                            .clone()
                            .find(|(item, path)| is_pdf_clip_item(item, Some(path)))
                            .map(|(_, path)| path.clone());
                        let first_office_doc_item = selected_files
                            .clone()
                            .find(|(item, path)| is_office_document_clip_item(item, Some(path)))
                            .map(|(_, path)| path.clone());
                        let first_spreadsheet_slot = self
                            .inspector_text_preview_cache
                            .as_ref()
                            .and_then(|cache| cache.spreadsheet_slot);
                        let first_midi_item = self.selected_slots.iter().find_map(|slot| {
                            self.palette_item(self.state.get(*slot)?)?.midi.clone()
                        });
                        let first_3d_model_item = selected_files
                            .map(|(_, path)| path)
                            .find(|path| {
                                is_3d_model_file(path) || little_clip_scene::is_splat_file(path)
                            })
                            .cloned();

                        if let Some(pdf_path) = first_pdf_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let pdf_btn = contextual_palette_action_button(
                                Some(Icon::Pdf),
                                "Edit PDF",
                                &self.ui_palette,
                            );
                            if ui
                                .add(pdf_btn)
                                .on_hover_text("Open PDF Page Editor (Delete / Rotate pages)")
                                .clicked()
                            {
                                self.replace_viewer(Some(ViewerSession::Shared(Studio::Pdf(
                                    PdfEditorState::new(pdf_path).into(),
                                ))));
                            }
                        }

                        if let Some(doc_path) = first_office_doc_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let doc_width = ui_ext::equal_button_width(
                                ui,
                                &["View Document", "Opening Document…"],
                                true,
                            );
                            let doc_btn = contextual_palette_action_button(
                                Some(Icon::Pdf),
                                if self.office_load_job.is_some() {
                                    "Opening Document…"
                                } else {
                                    "View Document"
                                },
                                &self.ui_palette,
                            )
                            .min_size(egui::vec2(doc_width, ui_ext::CONTROL_HEIGHT));
                            let doc_response = ui_ext::on_hover_text_with_disabled_reason(
                                ui.add_enabled(self.office_load_job.is_none(), doc_btn),
                                "Open office document in structured preview or PDF viewer",
                                "Wait for the current document load to finish.",
                            );
                            if doc_response.clicked() {
                                self.start_office_document_load(doc_path);
                            }
                        }

                        if let Some(slot) = first_spreadsheet_slot {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let sheet_width = ui_ext::equal_button_width(
                                ui,
                                &["View Spreadsheet", "Opening Spreadsheet…"],
                                true,
                            );
                            let sheet_btn = contextual_palette_action_button(
                                Some(Icon::Spreadsheet),
                                if self.spreadsheet_load_job.is_some() {
                                    "Opening Spreadsheet…"
                                } else {
                                    "View Spreadsheet"
                                },
                                &self.ui_palette,
                            )
                            .min_size(egui::vec2(sheet_width, ui_ext::CONTROL_HEIGHT));
                            let sheet_response = ui_ext::on_hover_text_with_disabled_reason(
                                ui.add_enabled(self.spreadsheet_load_job.is_none(), sheet_btn),
                                "Open full multi-sheet X/Y scrollable table",
                                "Wait for the current spreadsheet load to finish.",
                            );
                            if sheet_response.clicked() {
                                open_spreadsheet_requested = Some(slot);
                            }
                        }

                        if let Some(midi_path) = first_midi_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let midi_width = ui_ext::equal_button_width(
                                ui,
                                &["MIDI Piano Roll", "Opening MIDI…"],
                                true,
                            );
                            let midi_btn = contextual_palette_action_button(
                                Some(Icon::Midi),
                                if self.midi_load_job.is_some() {
                                    "Opening MIDI…"
                                } else {
                                    "MIDI Piano Roll"
                                },
                                &self.ui_palette,
                            )
                            .min_size(egui::vec2(midi_width, ui_ext::CONTROL_HEIGHT));
                            let midi_response = ui_ext::on_hover_text_with_disabled_reason(
                                ui.add_enabled(self.midi_load_job.is_none(), midi_btn),
                                "Open interactive MIDI piano roll visualizer & synth audio",
                                "Wait for the current MIDI load to finish.",
                            );
                            if midi_response.clicked() {
                                open_midi_requested = Some(midi_path);
                            }
                        }

                        if let Some(model_path) = first_3d_model_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let ext = model_path
                                .extension()
                                .and_then(|s| s.to_str())
                                .unwrap_or("3D")
                                .to_ascii_uppercase();
                            let btn_text = format!("3D {} Model", ext);
                            let model_btn = contextual_palette_action_button(
                                Some(Icon::Model3d),
                                &btn_text,
                                &self.ui_palette,
                            );
                            if ui
                                .add(model_btn)
                                .on_hover_text(
                                    "Open interactive 3D orbit viewer (pan, zoom, rotate)",
                                )
                                .clicked()
                            {
                                self.open_slot_file_preview(&model_path, false);
                            }
                        }

                        self.geography_action(ui);

                        // Smart text previews: Unit conversions, Network (IP/MAC), and Timestamps
                        self.render_text_smart_preview_actions(ui);

                        if let Some((slot, file_p, is_md)) = text_preview_action {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            self.text_preview_button(ui, slot, file_p, is_md);
                        }
                        ui_ext::loading_icon_slot(
                            ui,
                            egui::Id::unique("wb_palette_ops_busy"),
                            self.palette_ops_job.is_some(),
                            "Preparing actions…",
                        );
                    });

                    if open_diff_requested {
                        self.open_diff_viewer();
                    }
                    if let Some(slot) = open_spreadsheet_requested {
                        self.open_spreadsheet_item(slot);
                    }
                    if let Some(path) = open_midi_requested {
                        self.start_midi_load(path);
                    }

                    ui.add_space(crate::ui_ext::ITEM_SPACING_Y);

                    // Focus on entry, then leave keyboard focus under the user's control.
                    ui.horizontal(|ui| {
                        let search_colors =
                            crate::ui_appearance::WorkbenchColors::from_palette(&self.ui_palette);
                        Icon::Search.ui(ui, ui_ext::CONTROL_ICON_SIZE, search_colors.accent);
                        let find_label = ui.label(
                            egui::RichText::new("Find action")
                                .color(search_colors.accent)
                                .strong(),
                        );
                        let audio_region_active = self.is_audio_region_active();
                        let mut text_edit = egui::TextEdit::singleline(&mut self.search_query)
                            .id(egui::Id::unique("wb_palette_search"))
                            .hint_text("Search actions or type / for recipes…");
                        if audio_region_active {
                            text_edit = text_edit.interactive(false);
                        }
                        let response = ui
                            .add_sized(
                                [ui.available_width().max(80.0), ui_ext::CONTROL_HEIGHT],
                                text_edit,
                            )
                            .labelled_by(find_label.id);
                        let activate_from_audio = response.clicked()
                            || (response.hovered() && ctx.input(|i| i.pointer.primary_clicked()));
                        if audio_region_active
                            && activate_from_audio
                            && let Some(strip) = &mut self.rolling_audio_strip
                        {
                            strip.selected_region = None;
                            strip.stop();
                        }
                        update_palette_search_focus(
                            ctx,
                            &response,
                            &mut self.palette_search_needs_focus,
                            audio_region_active,
                            activate_from_audio,
                        );
                    });

                    ui.add_space(crate::ui_ext::SPACE_SM);

                    if let Some(index) = self.render_palette_action_list(ui) {
                        self.selected_action_index = index;
                        self.execute_current_action(ctx);
                    }
                }
                WorkbenchView::NodeMachine => {
                    let action = ui
                        .add_enabled_ui(self.daemon_mutation.is_none(), |ui| {
                            self.canvas_state
                                .ui(ui, &self.ui_palette, &self.config.workbench)
                        })
                        .inner;
                    if let Some(CanvasAction::RunPipeline { yaml }) = action {
                        self.submit_daemon_mutation(
                            IpcRequest::ExecuteGraphYaml { yaml },
                            DaemonMutationKind::Pipeline,
                        );
                        ctx.request_repaint();
                    }
                }
                WorkbenchView::Tools(category) => self.render_tools(ui, category),
                WorkbenchView::AutoActions => self.render_auto_actions(ui),
            }
        });
        self.retire_hidden_rolling_audio();
    }
}

impl WorkbenchApp {
    fn render_auto_actions(&mut self, ui: &mut egui::Ui) {
        let previous_enabled = self.config.auto_actions.trim_link_tracking;
        let changed = ui
            .add_enabled_ui(self.daemon_mutation.is_none(), |ui| {
                render_auto_actions(ui, &mut self.config, &self.ui_palette).0
            })
            .inner;
        if let Some(enabled) = changed {
            self.config.auto_actions.trim_link_tracking = previous_enabled;
            self.submit_daemon_mutation(
                IpcRequest::SetAutoAction {
                    key: "trim_link_tracking".into(),
                    enabled,
                },
                DaemonMutationKind::AutoAction { enabled },
            );
        }
    }

    pub(crate) fn render_tools(&mut self, ui: &mut egui::Ui, category: tools::Category) {
        // Let selected controls use the foreground paired with their fill.
        ui.visuals_mut().override_text_color = None;
        // Give focused edits, popups and tool-specific cancellation first refusal.
        let ctx = ui.ctx().clone();
        let escape = !ctx.text_edit_focused()
            && !egui::Popup::is_any_open(&ctx)
            && ctx.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::Escape));
        if self.tools.show(
            category,
            ui,
            &self.ui_palette,
            &self.config,
            self.state_loaded.then_some(self.state.as_ref()),
        ) {
            self.view = WorkbenchView::Tools(tools::Category::Calculator);
            ui.ctx().request_repaint();
        } else if escape && self.handle_escape_shortcut(&ctx, false) {
            ctx.request_repaint();
        }
    }

    pub(crate) fn render_palette_action_list(&self, ui: &mut egui::Ui) -> Option<usize> {
        let filtered = self.filtered_actions();
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&self.ui_palette);
        let mut clicked = None;
        let avail_h = ui.available_height().max(0.0);
        if filtered.is_empty() {
            let loading_active = !self.state_loaded || self.palette_ops_job.is_some();
            let loading_visible = ui_ext::debounced_busy(
                ui.ctx(),
                egui::Id::unique("wb_palette_list_loading"),
                loading_active,
                ui_ext::LOADING_SHOW_DELAY_SECS,
            );
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), avail_h.max(120.0)),
                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    if loading_active {
                        if loading_visible {
                            ui.vertical_centered(|ui| {
                                ui.add(egui::Spinner::new().size(20.0));
                                ui.add_space(ui_ext::SPACE_XS);
                                ui.label(
                                    egui::RichText::new(if !self.state_loaded {
                                        "Loading clipboard…"
                                    } else {
                                        "Preparing actions…"
                                    })
                                    .color(colors.text_muted),
                                );
                            });
                        }
                    } else {
                        ui_ext::empty_state(
                            ui,
                            Icon::Search,
                            "No matching actions or recipes found.",
                            Some("Try another keyword or type / to browse recipes."),
                            &self.ui_palette,
                        );
                    }
                },
            );
            return None;
        }

        egui::ScrollArea::vertical()
            .min_scrolled_height(0.0)
            .max_height(avail_h)
            .show(ui, |ui| {
                for (idx, act) in filtered.iter().enumerate() {
                    let is_selected = idx == self.selected_action_index;
                    let bg = if is_selected {
                        colors.panel
                    } else {
                        colors.recessed
                    };

                    let frame = egui::Frame::NONE
                        .fill(bg)
                        .inner_margin(egui::Margin::from(egui::vec2(
                            crate::ui_ext::BUTTON_PADDING_X,
                            crate::ui_ext::BUTTON_PADDING_Y,
                        )))
                        .corner_radius(crate::ui_ext::CONTROL_CORNER_RADIUS)
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if is_selected {
                                colors.accent
                            } else {
                                colors.border_subtle
                            },
                        ));

                    let row = frame.show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (icon_rect, _) = ui.allocate_exact_size(
                                egui::Vec2::splat(ui_ext::CONTROL_ICON_SIZE),
                                egui::Sense::hover(),
                            );
                            if is_selected {
                                Icon::Play.paint(ui.painter(), icon_rect, colors.accent);
                            }
                            let preferred_fg = if is_selected {
                                colors.text_primary
                            } else {
                                colors.text_secondary
                            };
                            let label_color =
                                contrast_text_c32(bg, Some(preferred_fg), &self.ui_palette);

                            ui.label(egui::RichText::new(act.label()).color(label_color).strong());
                            let cat_accent = (act.category() == "Recipe")
                                .then_some(hex_to_c32(&self.ui_palette.harmonies.triadic_1));
                            ui_ext::badge_pill(ui, act.category(), cat_accent, &self.ui_palette);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(act.description())
                                                .small()
                                                .color(colors.text_muted),
                                        )
                                        .truncate(),
                                    );
                                },
                            );
                        });
                    });
                    if self.daemon_mutation.is_none() {
                        // Keyboard navigation remains owned by the palette.
                        let sense = egui::Sense::CLICK;
                        let id = ui.scope_id().with((idx, act.category(), act.label()));
                        if ui
                            .interact(row.response.rect, id, sense)
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked_by(egui::PointerButton::Primary)
                        {
                            clicked = Some(idx);
                        }
                    }
                    ui.add_space(2.0);
                }
            });
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::workbench_layout_tests::{
        ready_palette_actions, test_workbench_app, wait_for_text_load,
    };
    use egui_kittest::{Harness, kittest::Queryable};

    fn preview_buttons() -> Harness<'static, WorkbenchApp> {
        Harness::builder()
            .with_size([520.0, 430.0])
            .with_context_setup(crate::ui_ext::configure_workbench_style)
            .build_ui_state(
                |ui, app| {
                    if let Some((slot, path, markdown)) = app.check_inspector_text_preview() {
                        app.text_preview_button(ui, slot, path, markdown);
                    }
                },
                test_workbench_app(None, VecDeque::new()),
            )
    }

    fn show_snippet(harness: &mut Harness<'_, WorkbenchApp>, source: &str) {
        let app = harness.state_mut();
        *Arc::make_mut(&mut app.state)
            .get_mut(SlotId::LeftHand)
            .unwrap() = Some(ClipItem::from_text(source));
        ready_palette_actions(app);
        harness.run();
    }

    #[test]
    fn palette_action_opens_the_editor_for_the_current_snippet() {
        let mut harness = preview_buttons();
        // Diagrams beyond the path and inline table budgets still get an editor.
        let chart = format!(
            "flowchart LR\nA --> B\n%% {}",
            "x".repeat(MAX_INLINE_TEXT_ROUTING_BYTES)
        );
        let drawing = include_str!("../../../../docs/examples/diagrams/drawing.excalidraw");
        for (source, label, diagram) in [
            (chart.as_str(), "Edit Mermaid", true),
            (drawing, "Edit Excalidraw", true),
            ("ordinary text", "View Text / Code", false),
            ("# Notes\n\n- Keep this item", "Preview Markdown", false),
        ] {
            show_snippet(&mut harness, source);
            assert_eq!(
                harness
                    .query_by_role_and_label(egui::Role::Button, "Diagram…")
                    .is_some(),
                !diagram
            );
            harness
                .get_by_role_and_label(egui::Role::Button, label)
                .click();
            harness.step();
            let app = harness.state_mut();
            assert_eq!(
                app.inspector_text_preview_cache
                    .as_ref()
                    .unwrap()
                    .spreadsheet_slot,
                None
            );
            wait_for_text_load(app);
            match (&app.viewer, diagram) {
                (Some(ViewerSession::Shared(Studio::Text(session))), true) => {
                    assert_eq!(session.preview.content.as_str(), source);
                    assert!(session.file_source().is_none());
                }
                (Some(ViewerSession::Text(preview)), false) => {
                    assert_eq!(preview.content.as_str(), source);
                }
                _ => panic!("wrong viewer for {label}"),
            }
            app.replace_viewer(None);
        }
    }

    #[test]
    fn palette_format_picker_preserves_code_by_default_and_opens_the_requested_draft() {
        let mut harness = preview_buttons();
        let hdl = include_str!("../../../../docs/examples/diagrams/entity.symbolator.vhdl");
        for (source, query, down, name) in [
            (hdl, "VHDL", false, "clipboard.symbolator"),
            ("a -> b", ".d2", false, "clipboard.d2"),
            ("{ }", "vega", true, "clipboard.vegalite"),
        ] {
            show_snippet(&mut harness, source);
            harness.get_by_role_and_label(egui::Role::Button, "View Text / Code");
            harness
                .get_by_role_and_label(egui::Role::Button, "Diagram…")
                .click();
            harness.run();
            harness
                .input_mut()
                .events
                .push(egui::Event::Text(query.into()));
            harness.run();
            if down {
                harness.key_press(egui::Key::ArrowDown);
                harness.run();
            }
            harness.key_press(egui::Key::Enter);
            harness.run();
            let app = harness.state_mut();
            wait_for_text_load(app);
            let Some(ViewerSession::Shared(Studio::Text(session))) = &app.viewer else {
                panic!("missing viewer for {query}");
            };
            assert_eq!(session.preview.content.as_str(), source);
            assert_eq!(session.path(), std::path::Path::new(name));
            assert!(session.file_source().is_none());
            app.replace_viewer(None);
        }
    }

    #[test]
    fn palette_format_picker_closes_when_the_selected_clipboard_item_changes() {
        let mut harness = preview_buttons();
        show_snippet(&mut harness, "a -> b");
        harness
            .get_by_role_and_label(egui::Role::Button, "Diagram…")
            .click();
        harness.run();
        harness.get_by_label("Open as diagram");
        show_snippet(&mut harness, "b -> c");
        assert!(harness.query_by_label("Open as diagram").is_none());
        harness.key_press(egui::Key::Enter);
        harness.run();
        assert!(harness.state().text_load_job.is_none());
    }

    #[test]
    fn palette_with_rolling_audio_height_keeps_search_and_result_space() {
        let ctx = egui::Context::default();
        ui_ext::configure_workbench_style(&ctx);
        let palette = ui_appearance::palette(WorkbenchAppearance::Dark);
        // Simulate the area left by the top mirror and the bottom audio dock.
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(620.0, 135.0),
            )),
            ..Default::default()
        };
        let _ = clip_ui::test_support::run_frame(&ctx, input, |ctx| {
            ctx.root_ui(|ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let before = ui.available_height();
                        let footer = workbench_footer_hint(ui, WorkbenchView::Palette, &palette);
                        assert_eq!(footer.height(), 0.0);
                        assert_eq!(ui.available_height(), before);

                        let colors = ui_appearance::WorkbenchColors::from_palette(&palette);
                        palette_banner(ui, &["LEFT HAND", "RIGHT HAND"], colors, |ui| {
                            for _ in 0..6 {
                                let _ = ui.button("Contextual operation");
                            }
                        });
                        // The 30-point search field and one complete result must still fit.
                        assert!(ui.available_height() >= 84.0);
                    })
            });
        });
    }
}
