use super::*;

impl WorkbenchApp {
    fn render_mirror_presentation_controls(&mut self, ui: &mut egui::Ui) {
        if self.view == WorkbenchView::Palette
            && let Some(mode) = &mut self.native_mirror_mode
        {
            use shell::native_mirror::MirrorPresentation::{DisplayReference, Native};
            let tabs = [
                crate::ui_tabs::Tab::new(Native, "Native"),
                crate::ui_tabs::Tab::new(DisplayReference, "Display reference"),
            ];
            if let Some(next) =
                crate::ui_tabs::TabBar::new("mirror_presentation", *mode, &tabs, &self.ui_palette)
                    .show(ui)
            {
                *mode = next;
            }
        }
    }

    pub(crate) fn render_text_smart_preview_actions(&mut self, ui: &mut egui::Ui) {
        let first_text_item = self.selected_slots.iter().find_map(|s| {
            let item = self.state.get(*s)?;
            match &item.payload {
                ClipPayload::Text(text) | ClipPayload::Markdown(text) => {
                    Some(std::borrow::Cow::Borrowed(text.as_str()))
                }
                _ => item.to_clipboard_text().map(std::borrow::Cow::Owned),
            }
        });
        if let Some(text) =
            first_text_item.filter(|text| text.len() <= MAX_INLINE_TEXT_ROUTING_BYTES)
        {
            let trimmed = text.trim();
            if let Some(conv) = detect_unit_conversion(trimmed) {
                ui.add_space(crate::ui_ext::SPACE_SM);
                let label = conv.summary_line();
                let btn =
                    contextual_palette_action_button(Some(Icon::Swap), &label, &self.ui_palette);
                if ui
                    .add(btn)
                    .on_hover_text("Click to copy converted unit")
                    .clicked()
                {
                    ui.ctx().copy_text(conv.primary_conversion.clone());
                    self.status_msg = Some(format!("Copied: {}", conv.primary_conversion));
                }
            } else if let Some(net) = detect_network_preview(trimmed) {
                ui.add_space(crate::ui_ext::SPACE_SM);
                let (label, net_icon) = match &net {
                    NetworkPreview::Ip { ip, rfc_class, .. } => {
                        (format!("{} ({})", ip, rfc_class), Icon::Globe)
                    }
                    NetworkPreview::Mac {
                        formatted, vendor, ..
                    } => (format!("{} ({})", formatted, vendor), Icon::Plug),
                };
                let btn =
                    contextual_palette_action_button(Some(net_icon), &label, &self.ui_palette);
                if ui
                    .add(btn)
                    .on_hover_text("Network address info (Click to copy summary)")
                    .clicked()
                {
                    let lines = net.summary_lines().join("\n");
                    ui.ctx().copy_text(lines.clone());
                    self.status_msg = Some("Copied network info".to_string());
                }
            } else if let Some(ts) = detect_timestamp(trimmed) {
                ui.add_space(crate::ui_ext::SPACE_SM);
                let label = format!("{} ({})", ts.human_readable, ts.relative);
                let btn = contextual_palette_action_button(
                    Some(Icon::Calendar),
                    &label,
                    &self.ui_palette,
                );
                if ui
                    .add(btn)
                    .on_hover_text(format!(
                        "UTC: {}\nEpoch: {}\nClick to copy ISO 8601",
                        ts.utc_iso, ts.epoch_sec
                    ))
                    .clicked()
                {
                    ui.ctx().copy_text(ts.utc_iso.clone());
                    self.status_msg = Some(format!("Copied ISO 8601: {}", ts.utc_iso));
                }
            }
        }
    }

    pub(crate) fn render_workbench_header(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        if self.view == WorkbenchView::Palette && (self.dirty_mirror || self.mirror_job.is_some()) {
            self.update_mirror_texture(ctx);
        }
        // Top Header Panel: Mirror of Trofeo Screen + Tabs
        let colors = crate::ui_appearance::WorkbenchColors::from_palette(&self.ui_palette);

        let header = egui::Panel::top("header_panel")
            .frame(
                egui::Frame::NONE
                    .fill(colors.panel)
                    .inner_margin(egui::Margin::from(egui::vec2(
                        crate::ui_ext::PANEL_INSET,
                        10.0,
                    ))),
            )
            .show(root, |ui| {
                let appearance_label = match self.config.workbench.appearance {
                    WorkbenchAppearance::Dark => "Light mode [F4/F6]",
                    WorkbenchAppearance::Light => "Dark mode [F4/F6]",
                };
                let paint_brand = |ui: &mut egui::Ui| {
                    let (brand_rect, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(ui_ext::CONTROL_HEIGHT),
                        egui::Sense::hover(),
                    );
                    let badge_radius = egui::CornerRadius::from(ui_ext::CARD_CORNER_RADIUS);
                    ui.painter()
                        .rect_filled(brand_rect, badge_radius, colors.recessed);
                    ui.painter().rect_stroke(
                        brand_rect,
                        badge_radius,
                        egui::Stroke::new(1.0_f32, colors.border_subtle),
                        egui::StrokeKind::Inside,
                    );
                    Icon::Clipboard
                        .image_tinted(ui_ext::CONTROL_ICON_SIZE, colors.accent)
                        .paint_at(
                            ui,
                            egui::Rect::from_center_size(
                                brand_rect.center(),
                                egui::Vec2::splat(ui_ext::CONTROL_ICON_SIZE),
                            ),
                        );
                    ui.label(
                        egui::RichText::new("Little Screen Clip")
                            .size(ui_ext::SUBHEADING_FONT_SIZE)
                            .strong()
                            .color(colors.text_primary),
                    );
                    ui.label(
                        egui::RichText::new("Clipboard workbench")
                            .size(ui_ext::SMALL_FONT_SIZE)
                            .color(colors.text_muted),
                    );
                };

                if ui.available_width() >= 560.0 {
                    ui.horizontal(|ui| {
                        paint_brand(ui);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    clip_ui::buttons::ButtonRole::Secondary
                                        .button(appearance_label, &self.ui_palette)
                                        .compact(),
                                )
                                .on_hover_text(
                                    "Switch the workbench and little screen to the other color mode",
                                )
                                .clicked()
                            {
                                self.toggle_appearance(ctx);
                            }
                            self.render_mirror_presentation_controls(ui);
                        });
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        paint_brand(ui);
                        if ui
                            .add(
                                clip_ui::buttons::ButtonRole::Secondary
                                    .button(appearance_label, &self.ui_palette)
                                    .compact(),
                            )
                            .on_hover_text(
                                "Switch the workbench and little screen to the other color mode",
                            )
                            .clicked()
                        {
                            self.toggle_appearance(ctx);
                        }
                        self.render_mirror_presentation_controls(ui);
                    });
                }

                let mirror_pending = !self.state_loaded
                    || (self.view == WorkbenchView::Palette
                        && self.mirror_texture.is_none()
                        && self.mirror_job.is_some());
                if mirror_pending || self.mirror_error.is_some() || self.spreadsheet_load_job.is_some()
                {
                    ui.add_space(crate::ui_ext::SPACE_XS);
                    ui.horizontal_wrapped(|ui| {
                        if mirror_pending {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new(if self.state_loaded {
                                    "Preparing preview…"
                                } else {
                                    "Loading clipboard…"
                                })
                                .size(ui_ext::SMALL_FONT_SIZE)
                                .color(colors.text_muted),
                            );
                        }
                        if let Some(error) = &self.mirror_error {
                            ui.label(
                                egui::RichText::new(format!("Preview unavailable: {error}"))
                                    .size(ui_ext::SMALL_FONT_SIZE)
                                    .color(colors.warning),
                            );
                        }
                        if self.spreadsheet_load_job.is_some() {
                            ui.spinner();
                            ui.label(
                                egui::RichText::new("Opening spreadsheet…")
                                    .size(ui_ext::SMALL_FONT_SIZE)
                                    .color(colors.text_muted),
                            );
                        }
                    });
                }

                ui.add_space(crate::ui_ext::SPACE_XS);

                // All workbench sections remain one click away on compact screens.
                let tabs = [
                    crate::ui_tabs::Tab::new(WorkbenchView::AutoActions, "Auto-Actions [F3]")
                        .icon(Icon::Settings),
                    crate::ui_tabs::Tab::new(WorkbenchView::Palette, "Quick Palette [F2]")
                        .icon(Icon::Search),
                    crate::ui_tabs::Tab::new(WorkbenchView::NodeMachine, "Big Node Machine [F1]")
                        .icon(Icon::NodeTree),
                ];
                if let Some(view) = crate::ui_tabs::TabBar::new(
                    "workbench_views",
                    self.view,
                    &tabs,
                    &self.ui_palette,
                )
                .fill_width()
                .show(ui)
                {
                    self.view = view;
                }

                if self.view == WorkbenchView::Palette {
                    ui.add_space(crate::ui_ext::SPACE_SM);
                    let mirror_action = ScreenMirrorWidget::new(
                        self.mirror_texture.as_ref(),
                        self.config.slots.left_priors,
                        &mut self.dragging_slot,
                        &self.selected_slots,
                    )
                    .with_native(
                        (self.native_mirror_mode
                            == Some(shell::native_mirror::MirrorPresentation::Native))
                        .then_some(self.native_mirror_data.as_ref())
                        .flatten(),
                    )
                    .show(ui, &self.ui_palette);
                    self.handle_mirror_action(mirror_action);
                }
            });
        let hr = header.response.rect;
        root.painter().line_segment(
            [hr.left_bottom(), hr.right_bottom()],
            egui::Stroke::new(1.0_f32, colors.border_subtle),
        );
    }
}
