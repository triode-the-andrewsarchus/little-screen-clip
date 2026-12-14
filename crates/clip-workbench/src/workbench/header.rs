use super::*;

impl WorkbenchApp {
    pub(crate) const SECTIONS: [(egui::Key, WorkbenchView, &'static str, Icon); 12] = [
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
        (
            egui::Key::F8,
            WorkbenchView::Tools(crate::tools::Category::Developer),
            "Developer [F8]",
            Icon::Code,
        ),
        (
            egui::Key::F9,
            WorkbenchView::Tools(crate::tools::Category::Audio),
            "Audio [F9]",
            Icon::Audio,
        ),
        (
            egui::Key::F10,
            WorkbenchView::Tools(crate::tools::Category::Time),
            "Time [F10]",
            Icon::Clock,
        ),
        (
            egui::Key::F11,
            WorkbenchView::Tools(crate::tools::Category::Science),
            "Science [F11]",
            Icon::Waves,
        ),
        (
            egui::Key::F12,
            WorkbenchView::Tools(crate::tools::Category::Data),
            "Data [F12]",
            Icon::Chart,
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

    fn loading_status(&self, ui: &mut egui::Ui) {
        if !self.state_loaded
            || (self.view == WorkbenchView::Palette
                && self.mirror_texture.is_none()
                && self.mirror_job.is_some())
        {
            ui.spinner();
            ui.label(if self.state_loaded {
                "Preparing preview…"
            } else {
                "Loading clipboard…"
            });
        }
        if let Some(error) = &self.mirror_error {
            ui.label(format!("Preview unavailable: {error}"));
        }
        if self.spreadsheet_load_job.is_some() {
            ui.spinner();
            ui.label("Opening spreadsheet…");
        }
    }
    pub(crate) fn render_workbench_header(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        if self.view == WorkbenchView::Palette && (self.dirty_mirror || self.mirror_job.is_some()) {
            self.update_mirror_texture(ctx);
        }
        // Top Header Panel: Mirror of Trofeo Screen + Tabs
        let header_bg = hex_to_c32(&self.ui_palette.colors.surface_panel);
        let brand_color = hex_to_c32(&self.ui_palette.left_hand_border);
        let sub_color = hex_to_c32(&self.ui_palette.colors.text_secondary);

        egui::Panel::top("header_panel")
            .frame(
                egui::Frame::NONE
                    .fill(header_bg)
                    .inner_margin(egui::Margin::from(egui::vec2(
                        crate::ui_ext::PANEL_INSET,
                        10.0,
                    ))),
            )
            .show(root, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (brand_rect, _) = ui.allocate_exact_size(
                        egui::Vec2::splat(ui_ext::CONTROL_HEIGHT),
                        egui::Sense::hover(),
                    );
                    ui.painter().rect_filled(
                        brand_rect,
                        egui::CornerRadius::from(ui_ext::CARD_CORNER_RADIUS),
                        brand_color,
                    );
                    Icon::Clipboard
                        .image_tinted(
                            ui_ext::CONTROL_ICON_SIZE,
                            ui_ext::contrast_text_c32(brand_color, None, &self.ui_palette),
                        )
                        .paint_at(
                            ui,
                            egui::Rect::from_center_size(
                                brand_rect.center(),
                                egui::Vec2::splat(ui_ext::CONTROL_ICON_SIZE),
                            ),
                        );
                    ui.heading(
                        egui::RichText::new("Little Screen Clip")
                            .color(brand_color)
                            .strong(),
                    );
                    ui.label(egui::RichText::new("Clipboard workbench").color(sub_color));

                    let appearance_label = match self.config.workbench.appearance {
                        WorkbenchAppearance::Dark => "Light mode",
                        WorkbenchAppearance::Light => "Dark mode",
                    };
                    if ui
                        .add(
                            clip_ui::buttons::ButtonRole::Secondary
                                .button(appearance_label, &self.ui_palette),
                        )
                        .on_hover_text(
                            "Switch the workbench and little screen to the other color mode",
                        )
                        .clicked()
                    {
                        self.toggle_appearance(ctx);
                    }
                    if ui.button("Find tool  Ctrl+K").clicked() {
                        self.tools.finder.toggle();
                    }
                    self.render_mirror_presentation_controls(ui);
                    self.loading_status(ui);
                });

                self.section_tabs(ui);
                if self.view == WorkbenchView::Palette && !self.tools.finder.open {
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
    }
    fn section_tabs(&mut self, ui: &mut egui::Ui) {
        // All workbench sections remain one click away on compact screens.
        let compact = ui.available_width() < 1850.;
        let tabs = Self::SECTIONS.map(|(_, view, label, icon)| {
            if compact {
                crate::ui_tabs::Tab::new(view, label.split(" [").next().unwrap_or(label))
            } else {
                crate::ui_tabs::Tab::new(view, label).icon(icon)
            }
        });
        if let Some(view) =
            crate::ui_tabs::TabBar::new("workbench_views", self.view, &tabs, &self.ui_palette)
                .show(ui)
        {
            self.tools.finder.dismiss();
            self.view = view;
        }
    }
}
