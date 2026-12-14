use super::*;

impl eframe::App for WorkbenchApp {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        if self.tools.art.capturing() {
            [0.; 4]
        } else {
            egui::Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
        }
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        if let (Some(runtime), Some(gl)) = (&mut self.vector_runtime, gl) {
            // SAFETY: eframe retains this application's current context through
            // on_exit. Runtime checks the identity before releasing GPU objects.
            if let Err(error) = unsafe { runtime.destroy(gl) } {
                tracing::error!(%error, "Native vector cleanup failed");
            }
        }
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tools.closing(ctx);
        let active = if let WorkbenchView::Tools(category) = self.view {
            Some(category)
        } else {
            self.tools.suspend();
            None
        };
        self.tools
            .poll_files(ctx, active.filter(|_| self.viewer.is_none()));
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
        self.poll_image_load(ctx);
        self.poll_text_load(ctx);
        self.poll_office_document_load(ctx);
        // Foreground viewers and other pending previews keep table/MIDI
        // completions from replacing the active content.
        if self.viewer.is_none()
            && self.in_app_prompt.is_none()
            && self.image_load_job.is_none()
            && self.text_load_job.is_none()
            && self.office_load_job.is_none()
        {
            self.poll_spreadsheet_load(ctx);
            if self.viewer.is_none() && self.text_load_job.is_none() {
                self.poll_midi_load(ctx);
            }
        }
        self.tick_viewer(ctx);
    }

    fn ui(&mut self, root: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();

        if self.tools.art.overlay(ctx) {
            return;
        }
        root.set_style(ctx.global_style());
        self.tools.tick(root);

        if self.daemon_mutation.is_some() {
            egui::Panel::bottom("daemon_mutation_progress").show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Waiting for daemon operation to finish…");
                });
            });
        }

        self.appearance_sync.render(ctx, &self.ui_palette);
        self.render_rolling_editor_status(ctx);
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

        self.render_rolling_audio_panel(root, ctx);

        egui::CentralPanel::default().show(root, |ui| {
            if self.tools.find(ui, &mut self.view, &self.state) {
                return;
            }
            ui.visuals_mut().override_text_color = Some(hex_to_c32(&self.ui_palette.colors.text_primary));
            show_workbench_footer(
                ui,
                self.view,
                self.status_msg.as_deref(),
                &self.ui_palette,
            );

            if self.view != WorkbenchView::Palette {
                self.palette_search_needs_focus = true;
            }

            match self.view {
                WorkbenchView::Palette => {
                    if self.palette_ops_job.is_some() { ui.horizontal(|ui| { ui.spinner(); ui.label("Preparing actions…"); }); }
                    let text_preview_action = self.check_inspector_text_preview();

                    // Selected slots banner & shortcuts
                    let slot_labels: Vec<&str> = self.selected_slots.iter().map(|s| s.label()).collect();
                    let first_audio_item = self.selected_slots.iter().find_map(|s| {
                        let item = self.state.get(*s)?;
                        let path = self.palette_item(item)?.audio.clone()?;
                        Some((path, item.title.clone()))
                    });
                    let first_image_item = self.selected_slots.iter().find_map(|slot| {
                        let item = self.state.get(*slot)?;
                        let discovery = self.palette_item(item)?;
                        discovery.image.then(|| (*slot, discovery.image_path.clone()))
                    });

                    let mut open_diff_requested = false;
                    let mut open_spreadsheet_requested = None;
                    let mut open_midi_requested = None;

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Selected ({}): {}", self.selected_slots.len(), slot_labels.join(" + ")))
                                .color(hex_to_c32(&self.ui_palette.harmonies.base))
                                .strong(),
                        );
                        ui.label(
                                egui::RichText::new(" • [Space] Hands  |  [1] L+L1  |  [2] L+L2  |  [3] 3 Left  |  [0] L only")
                                    .color(hex_to_c32(&self.ui_palette.colors.text_muted))
                                    .size(BODY_FONT_SIZE),
                        );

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
                            if ui.add(diff_btn).on_hover_text("Open interactive visual diff comparing the 2 images").clicked() {
                                open_diff_requested = true;
                            }
                        }

                        let selected_files = self.selected_slots.iter().filter_map(|slot| {
                            let item = self.state.get(*slot)?;
                            Some((item, self.palette_item(item)?.file.as_ref()?))
                        });
                        let first_pdf_item = selected_files.clone()
                            .find(|(item, path)| is_pdf_clip_item(item, Some(path)))
                            .map(|(_, path)| path.clone());
                        let first_office_doc_item = selected_files.clone()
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
                            .find(|path| is_3d_model_file(path) || little_clip_scene::is_splat_file(path))
                            .cloned();

                        if let Some(pdf_path) = first_pdf_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let pdf_btn = contextual_palette_action_button(
                                Some(Icon::Pdf),
                                "Edit PDF",
                                &self.ui_palette,
                            );
                            if ui.add(pdf_btn).on_hover_text("Open PDF Page Editor (Delete / Rotate pages)").clicked() {
                                self.replace_viewer(Some(ViewerSession::Pdf(PdfEditorState::new(pdf_path).into())));
                            }
                        }

                        if let Some(doc_path) = first_office_doc_item {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let doc_btn = contextual_palette_action_button(
                                Some(Icon::Pdf),
                                if self.office_load_job.is_some() {
                                    "Opening Document…"
                                } else {
                                    "View Document"
                                },
                                &self.ui_palette,
                            );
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
                            let sheet_btn = contextual_palette_action_button(
                                Some(Icon::Spreadsheet),
                                if self.spreadsheet_load_job.is_some() { "Opening Spreadsheet…" } else { "View Spreadsheet" },
                                &self.ui_palette,
                            );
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
                            let midi_btn = contextual_palette_action_button(
                                Some(Icon::Midi),
                                if self.midi_load_job.is_some() { "Opening MIDI…" } else { "MIDI Piano Roll" },
                                &self.ui_palette,
                            );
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
                            let ext = model_path.extension().and_then(|s| s.to_str()).unwrap_or("3D").to_ascii_uppercase();
                            let btn_text = format!("3D {} Model", ext);
                            let model_btn = contextual_palette_action_button(
                                Some(Icon::Model3d),
                                &btn_text,
                                &self.ui_palette,
                            );
                            if ui.add(model_btn).on_hover_text("Open interactive 3D orbit viewer (pan, zoom, rotate)").clicked() {
                                self.open_slot_file_preview(&model_path, false);
                            }
                        }

                        self.geography_action(ui);

                        // Smart text previews: Unit conversions, Network (IP/MAC), and Timestamps
                        self.render_text_smart_preview_actions(ui);

                        if self.palette_ops_job.is_none() && let Some((slot, file_p, is_md)) = text_preview_action {
                            ui.add_space(crate::ui_ext::SPACE_SM);
                            let (label, txt_icon) = if is_md {
                                ("Preview Markdown", Icon::Book)
                            } else {
                                ("View Text / Code", Icon::Text)
                            };
                            let txt_btn = contextual_palette_action_button(
                                Some(txt_icon),
                                label,
                                &self.ui_palette,
                            );
                            if ui.add(txt_btn).on_hover_text("Open text or Markdown preview (syntax highlighting, line wrapping, search, and editor export)").clicked() {
                                if let Some(p) = file_p {
                                    self.start_text_file_load(p);
                                } else if let Some(txt) = self.state.get(slot).and_then(ClipItem::to_clipboard_text) {
                                    self.start_text_preview_load(txt, None);
                                }
                            }
                        }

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
                        ui.label(
                            egui::RichText::new("Find action")
                                .color(hex_to_c32(&self.ui_palette.harmonies.base))
                                .strong(),
                        );
                        let audio_region_active = self.is_audio_region_active();
                        let mut text_edit = egui::TextEdit::singleline(&mut self.search_query)
                            .hint_text("Search actions or type / for recipes…");
                        if audio_region_active {
                            text_edit = text_edit.interactive(false);
                        }
                        let response = ui.add_sized(
                            [ui.available_width() - 20.0, ui_ext::CONTROL_HEIGHT],
                            text_edit,
                        );
                        let activate_from_audio = response.clicked()
                            || (response.hovered()
                                && ctx.input(|i| i.pointer.primary_clicked()));
                        if audio_region_active && activate_from_audio
                                && let Some(strip) = &mut self.rolling_audio_strip {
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
                    let action = ui.add_enabled_ui(self.daemon_mutation.is_none(), |ui| self.canvas_state.ui(ui, &self.ui_palette, &self.config.workbench)).inner;
                    if let Some(CanvasAction::RunPipeline { yaml }) = action {
                        self.submit_daemon_mutation(
                            IpcRequest::ExecuteGraphYaml { yaml }, DaemonMutationKind::Pipeline,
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

    fn render_tools(&mut self, ui: &mut egui::Ui, category: tools::Category) {
        // Let selected controls use the foreground paired with their fill.
        ui.visuals_mut().override_text_color = None;
        if self.tools.show(
            category,
            ui,
            &self.ui_palette,
            &self.config.workbench,
            self.state_loaded.then_some(self.state.as_ref()),
        ) {
            self.view = WorkbenchView::Tools(tools::Category::Calculator);
            ui.ctx().request_repaint();
        }
    }

    fn render_rolling_audio_panel(&mut self, root: &mut egui::Ui, ctx: &egui::Context) {
        let mut host_action = None;

        if self.view == WorkbenchView::Palette
            && let Some(strip) = &mut self.rolling_audio_strip
        {
            egui::Panel::bottom("rolling_audio_strip_panel")
                .min_size(100.0)
                .frame(
                    egui::Frame::NONE
                        .fill(crate::hex_to_c32(&self.ui_palette.colors.canvas))
                        .inner_margin(egui::Margin::from(egui::vec2(
                            crate::ui_ext::PANEL_INSET,
                            crate::ui_ext::FOOTER_INSET_Y,
                        )))
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            crate::hex_to_c32(&self.ui_palette.colors.surface_panel),
                        )),
                )
                .show(root, |ui| {
                    strip.render_ui(ui, &self.ui_palette, &mut host_action);
                });
        }

        if let Some(host_action) = host_action {
            self.apply_rolling_audio_action(host_action, ctx);
        }
    }

    pub(crate) fn render_palette_action_list(&self, ui: &mut egui::Ui) -> Option<usize> {
        let filtered = self.filtered_actions();
        let mut clicked = None;
        let avail_h = ui.available_height().max(0.0);
        egui::ScrollArea::vertical()
            .max_height(avail_h)
            .show(ui, |ui| {
                if filtered.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(if !self.state_loaded {
                            "Loading clipboard…"
                        } else if self.palette_ops_job.is_some() {
                            "Preparing actions…"
                        } else {
                            "No matching actions or recipes found."
                        })
                        .color(hex_to_c32(&self.ui_palette.colors.text_muted))
                        .italics(),
                    );
                } else {
                    for (idx, act) in filtered.iter().enumerate() {
                        let is_selected = idx == self.selected_action_index;
                        let bg = if is_selected {
                            hex_to_c32(&self.ui_palette.colors.surface_panel)
                        } else {
                            hex_to_c32(&self.ui_palette.colors.surface_recessed)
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
                                    hex_to_c32(&self.ui_palette.harmonies.base)
                                } else {
                                    egui::Color32::TRANSPARENT
                                },
                            ));

                        let row = frame.show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if is_selected {
                                    Icon::Play.ui(
                                        ui,
                                        ui_ext::CONTROL_ICON_SIZE,
                                        hex_to_c32(&self.ui_palette.harmonies.base),
                                    );
                                }
                                let preferred_fg = if is_selected {
                                    hex_to_c32(&self.ui_palette.colors.text_primary)
                                } else {
                                    hex_to_c32(&self.ui_palette.colors.text_secondary)
                                };
                                let label_color =
                                    contrast_text_c32(bg, Some(preferred_fg), &self.ui_palette);

                                ui.label(
                                    egui::RichText::new(act.label()).color(label_color).strong(),
                                );
                                let cat_color = if act.category() == "Recipe" {
                                    hex_to_c32(&self.ui_palette.harmonies.triadic_1)
                                } else {
                                    hex_to_c32(&self.ui_palette.colors.text_secondary)
                                };
                                ui.label(
                                    egui::RichText::new(format!("[{}]", act.category()))
                                        .color(cat_color)
                                        .size(BODY_FONT_SIZE)
                                        .strong(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(act.description())
                                                .color(hex_to_c32(
                                                    &self.ui_palette.colors.text_muted,
                                                ))
                                                .size(BODY_FONT_SIZE),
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
                }
            });
        clicked
    }
}
