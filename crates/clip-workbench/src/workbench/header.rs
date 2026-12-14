use super::*;

fn mirror_height_scale(content_height: f32, has_audio_strip: bool) -> f32 {
    let base: f32 = if content_height < 640.0 {
        0.65
    } else if content_height < 780.0 {
        0.80
    } else {
        1.0
    };
    if has_audio_strip {
        (base * 0.80).max(0.50)
    } else {
        base
    }
}

impl WorkbenchApp {
    pub(super) const SECTIONS: [(egui::Key, WorkbenchView, &'static str, Icon); 7] = [
        (
            egui::Key::F1,
            WorkbenchView::Palette,
            "Quick Palette [F1]",
            Icon::Search,
        ),
        (
            egui::Key::F2,
            WorkbenchView::AutoActions,
            "Auto Actions [F2]",
            Icon::Settings,
        ),
        (
            egui::Key::F3,
            WorkbenchView::NodeMachine,
            "Node Flows [F3]",
            Icon::NodeTree,
        ),
        (
            egui::Key::F4,
            WorkbenchView::Tools(crate::tools::Category::Calculator),
            "Calculators [F4]",
            Icon::Grid,
        ),
        (
            egui::Key::F5,
            WorkbenchView::Tools(crate::tools::Category::Language),
            "Language [F5]",
            Icon::Book,
        ),
        (
            egui::Key::F6,
            WorkbenchView::Tools(crate::tools::Category::Art),
            "Art [F6]",
            Icon::Palette,
        ),
        (
            egui::Key::F7,
            WorkbenchView::Tools(crate::tools::Category::Networking),
            "Networking [F7]",
            Icon::Globe,
        ),
    ];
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

    fn render_header_right_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        colors: &crate::ui_appearance::WorkbenchColors,
        header_busy: bool,
        header_busy_tip: &str,
    ) {
        let appearance_tip = match self.config.workbench.appearance {
            WorkbenchAppearance::Dark => "Switch to light mode",
            WorkbenchAppearance::Light => "Switch to dark mode",
        };
        if ui
            .add(
                ui_ext::icon_button(
                    Icon::Contrast,
                    ui_ext::CONTROL_ICON_SIZE,
                    colors.raised,
                    None,
                    &self.ui_palette,
                )
                .compact(),
            )
            .on_hover_text(appearance_tip)
            .clicked()
        {
            self.toggle_appearance(ctx);
        }
        self.render_mirror_presentation_controls(ui);
        if let Some(error) = &self.mirror_error {
            Icon::Alert
                .ui(ui, ui_ext::CONTROL_ICON_SIZE, colors.warning)
                .on_hover_text(format!("Preview unavailable: {error}"));
        }
        ui_ext::loading_icon_slot(
            ui,
            egui::Id::unique("wb_header_busy"),
            header_busy,
            header_busy_tip,
        );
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
                    self.status_msg.set(
                        ui_ext::StatusMessage::new(
                            icons::Icon::Copy,
                            format!("Copied: {}", conv.primary_conversion),
                        ),
                        ui_ext::feedback_time(),
                    );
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
                    self.status_msg.set(
                        ui_ext::StatusMessage::new(
                            icons::Icon::Copy,
                            "Copied network info".to_string(),
                        ),
                        ui_ext::feedback_time(),
                    );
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
                    self.status_msg.set(
                        ui_ext::StatusMessage::new(
                            icons::Icon::Copy,
                            format!("Copied ISO 8601: {}", ts.utc_iso),
                        ),
                        ui_ext::feedback_time(),
                    );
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
                        crate::ui_ext::SPACE_SM,
                    ))),
            )
            .show(root, |ui| {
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
                };

                let tabs = Self::SECTIONS
                    .map(|(_, view, label, icon)| crate::ui_tabs::Tab::new(view, label).icon(icon));

                let mirror_pending = !self.state_loaded
                    || (self.view == WorkbenchView::Palette
                        && self.mirror_texture.is_none()
                        && self.mirror_job.is_some());
                let header_busy = mirror_pending || self.spreadsheet_load_job.is_some();
                let header_busy_tip = if self.spreadsheet_load_job.is_some() {
                    "Opening spreadsheet…"
                } else if self.state_loaded {
                    "Preparing preview…"
                } else {
                    "Loading clipboard…"
                };

                let single_row_min_w = if self.native_mirror_mode.is_some() {
                    900.0
                } else {
                    700.0
                };

                if ui.available_width() >= single_row_min_w {
                    ui.horizontal(|ui| {
                        paint_brand(ui);
                        ui.add_space(crate::ui_ext::SPACE_SM);
                        if let Some(view) = crate::ui_tabs::TabBar::new(
                            "workbench_views",
                            self.view,
                            &tabs,
                            &self.ui_palette,
                        )
                        .show(ui)
                        {
                            self.view = view;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            self.render_header_right_controls(
                                ui,
                                ctx,
                                &colors,
                                header_busy,
                                header_busy_tip,
                            );
                        });
                    });
                } else {
                    if ui.available_width() >= 420.0 {
                        ui.horizontal(|ui| {
                            paint_brand(ui);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    self.render_header_right_controls(
                                        ui,
                                        ctx,
                                        &colors,
                                        header_busy,
                                        header_busy_tip,
                                    );
                                },
                            );
                        });
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            paint_brand(ui);
                            self.render_header_right_controls(
                                ui,
                                ctx,
                                &colors,
                                header_busy,
                                header_busy_tip,
                            );
                        });
                    }

                    ui.add_space(crate::ui_ext::SPACE_XS);

                    // All workbench sections remain one click away on compact screens.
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
                }

                if self.view == WorkbenchView::Palette {
                    ui.add_space(crate::ui_ext::SPACE_SM);
                    let height_scale = mirror_height_scale(
                        ui.ctx().content_rect().height(),
                        self.rolling_audio_strip.is_some(),
                    );
                    let mirror_action = ScreenMirrorWidget::new(
                        self.mirror_texture.as_ref(),
                        self.config.slots.left_priors,
                        &mut self.dragging_slot,
                        &self.selected_slots,
                    )
                    .with_height_scale(height_scale)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn mirror_height_scale_caps_compact_and_audio_strip_windows() {
        assert!((mirror_height_scale(560.0, false) - 0.65).abs() < 1e-5);
        assert!((mirror_height_scale(700.0, false) - 0.80).abs() < 1e-5);
        assert!((mirror_height_scale(900.0, false) - 1.0).abs() < 1e-5);
        assert!((mirror_height_scale(560.0, true) - 0.52).abs() < 1e-5);
        assert!((mirror_height_scale(900.0, true) - 0.80).abs() < 1e-5);
    }

    #[test]
    fn workbench_header_merges_brand_tabs_and_theme_onto_one_row_at_standard_width() {
        let mut app = crate::workbench_layout_tests::test_workbench_app(None, VecDeque::new());
        let ctx = egui::Context::default();
        ui_ext::configure_workbench_style(&ctx);
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    app.render_workbench_header(ui);
                });
            },
        );
        let find_rect = |needle: &str| {
            output
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Text(text) if text.galley.job.text == needle => {
                        Some(text.galley.rect.translate(text.pos.to_vec2()))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing header text {needle:?}"))
        };
        let brand_rect = find_rect("Little Screen Clip");
        let tab_rect = find_rect("Quick Palette [F2]");
        assert!(
            (brand_rect.center().y - tab_rect.center().y).abs() < 6.0,
            "expected brand {brand_rect:?} and tab {tab_rect:?} on one row"
        );
    }
}
