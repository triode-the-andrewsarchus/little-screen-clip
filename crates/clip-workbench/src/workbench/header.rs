use super::*;

fn mirror_height_scale(content_height: f32, has_audio_strip: bool) -> f32 {
    let base: f32 = if content_height < 640.0 {
        0.65
    } else if content_height < 780.0 {
        0.80
    } else {
        1.0
    };
    if has_audio_strip && content_height < 500.0 {
        // Leave a usable action viewport even with the rolling audio panel open.
        return ((content_height - 350.0) / (0.4 * content_height.max(1.0))).clamp(0.25, 0.52);
    }
    if has_audio_strip {
        (base * 0.80).max(0.50)
    } else {
        base
    }
}

impl WorkbenchApp {
    pub(crate) const SECTIONS: [(egui::Key, WorkbenchView, &'static str, Icon); 15] = [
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
        (
            egui::Key::F13,
            WorkbenchView::Tools(crate::tools::Category::Hardware),
            "Hardware [F13]",
            Icon::Plug,
        ),
        (
            egui::Key::F14,
            WorkbenchView::Tools(crate::tools::Category::Maps),
            "Maps [F14]",
            Icon::Globe,
        ),
        (
            egui::Key::F15,
            WorkbenchView::Tools(crate::tools::Category::Radio),
            "Radio [F15]",
            Icon::Signal,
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
        let first_text_item = self
            .selected_slots
            .iter()
            .find_map(|slot| background::palette_text(self.state.get(*slot)?));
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
                self.navigation(ui, &colors);
                if self.view == WorkbenchView::Palette && !self.tools.finder.open {
                    self.render_mirror_presentation_controls(ui);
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

    fn header_status(&self, ui: &mut egui::Ui, colors: &ui_appearance::WorkbenchColors) {
        if let Some(error) = &self.mirror_error {
            Icon::Alert
                .ui(ui, ui_ext::CONTROL_ICON_SIZE, colors.warning)
                .on_hover_text(format!("Preview unavailable: {error}"));
            return;
        }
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
        ui_ext::loading_icon_slot(
            ui,
            egui::Id::unique("wb_header_busy"),
            header_busy,
            header_busy_tip,
        );
    }

    fn navigation(&mut self, ui: &mut egui::Ui, colors: &ui_appearance::WorkbenchColors) {
        let roomy = ui.available_width() > 1270.;
        let tool = match self.view {
            WorkbenchView::Tools(category) if !self.tools.finder.open => Some(category),
            _ => None,
        };
        let actions = match (roomy, tool.is_some()) {
            (true, true) => 385.,
            (true, false) => 240.,
            (false, true) => 158.,
            (false, false) => 110.,
        };
        let audio = tool == Some(crate::tools::Category::Audio);
        let actions = actions
            + match (audio, roomy) {
                (true, true) => 114.,
                (true, false) => 41.,
                _ => 0.,
            };
        let tabs = (ui.available_width() - actions - ui.spacing().item_spacing.x).max(1.);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(tabs, ui_ext::CONTROL_HEIGHT),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(tabs);
                    self.section_tabs(ui);
                },
            );
            ui.allocate_ui_with_layout(
                egui::vec2(actions, ui_ext::CONTROL_HEIGHT),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let button = |icon| {
                        ui_ext::icon_button(
                            icon,
                            ui_ext::CONTROL_ICON_SIZE,
                            colors.raised,
                            None,
                            &self.ui_palette,
                        )
                    };
                    let target = match self.config.workbench.appearance {
                        WorkbenchAppearance::Dark => "light",
                        WorkbenchAppearance::Light => "dark",
                    };
                    let switch = ui
                        .add(button(Icon::Contrast))
                        .on_hover_text(format!(
                            "Switch the workbench and little screen to {target} mode"
                        ))
                        .clicked();
                    let search = if roomy {
                        ui.add(clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
                            Some(Icon::Search),
                            "Find tool    Ctrl+K",
                            &self.ui_palette,
                        ))
                    } else {
                        ui.add(button(Icon::Search))
                    };
                    if search.on_hover_text("Find a tool  ·  Ctrl+K").clicked() {
                        self.tools.finder.toggle();
                    }
                    if let Some(category) = tool {
                        self.tools.new_window_button(ui, category, roomy);
                    }
                    if audio && self.new_timeline_button(ui, roomy).clicked() {
                        self.start_timeline(None);
                    }
                    self.header_status(ui, colors);
                    if switch {
                        self.toggle_appearance(ui.ctx());
                    }
                },
            );
        });
    }
    fn new_timeline_button(&self, ui: &mut egui::Ui, roomy: bool) -> egui::Response {
        let label = if roomy { "Timeline" } else { "" };
        let button = clip_ui::buttons::ButtonRole::Secondary.button_with_icon(
            Some(Icon::Layers),
            label,
            &self.ui_palette,
        );
        ui.add(button)
            .on_hover_text("New timeline · Arrange audio and MIDI tracks")
    }
    fn section_tabs(&mut self, ui: &mut egui::Ui) {
        use crate::tools::Category;
        use crate::ui_tabs::Tab;
        // Reduce ornament first, then shortcuts, then only the longest names.
        let tabs = [
            Self::SECTIONS.map(|(_, view, label, icon)| Tab::new(view, label).icon(icon)),
            Self::SECTIONS.map(|(_, view, label, _)| Tab::new(view, label)),
            Self::SECTIONS.map(|(_, view, label, _)| {
                let title = label.split(" [").next().unwrap_or(label);
                Tab::new(view, label).short_label(title)
            }),
        ]
        .into_iter()
        .find(|tabs| Tab::row_fits(ui, tabs))
        .unwrap_or_else(|| {
            Self::SECTIONS.map(|(_, view, label, _)| {
                let compact = match view {
                    WorkbenchView::Palette => "Palette",
                    WorkbenchView::AutoActions => "Actions",
                    WorkbenchView::NodeMachine => "Flows",
                    WorkbenchView::Tools(Category::Calculator) => "Calc",
                    WorkbenchView::Tools(Category::Networking) => "Network",
                    WorkbenchView::Tools(Category::Developer) => "Dev",
                    _ => label.split(" [").next().unwrap_or(label),
                };
                Tab::new(view, label).short_label(compact)
            })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn mirror_height_scale_caps_compact_and_audio_strip_windows() {
        assert!(mirror_height_scale(400.0, true) * 400.0 * 0.4 <= 50.0);
        assert!((mirror_height_scale(560.0, false) - 0.65).abs() < 1e-5);
        assert!((mirror_height_scale(700.0, false) - 0.80).abs() < 1e-5);
        assert!((mirror_height_scale(900.0, false) - 1.0).abs() < 1e-5);
        assert!((mirror_height_scale(560.0, true) - 0.52).abs() < 1e-5);
        assert!((mirror_height_scale(900.0, true) - 0.80).abs() < 1e-5);
    }

    #[test]
    fn workbench_header_keeps_navigation_and_finder_on_one_row_at_wide_width() {
        let mut app = crate::workbench_layout_tests::test_workbench_app(None, VecDeque::new());
        let ctx = egui::Context::default();
        ui_ext::configure_workbench_style(&ctx);
        let output = clip_ui::test_support::run_frame(
            &ctx,
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(2400.0, 900.0),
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
        let finder_rect = find_rect("Find tool    Ctrl+K");
        let tab_rect = find_rect("Quick Palette [F1]");
        assert!(
            (finder_rect.center().y - tab_rect.center().y).abs() < 6.0,
            "expected finder {finder_rect:?} and tab {tab_rect:?} on one row"
        );
    }
}
