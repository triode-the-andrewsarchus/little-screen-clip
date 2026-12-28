//! Fixed whiteboard tools and properties; no detached inspector windows.
use super::*;
use clip_ui::ui_ext::swatches;
use clip_ui::{icons::Icon, ui_appearance::WorkbenchColors};

impl DrawingEditor {
    pub(super) fn choose_tool(&mut self, tool: Option<Kind>, pan: bool, ctx: &egui::Context) {
        if tool.is_some() {
            self.layers_open = false;
        }
        if tool == Some(Kind::Arrow) && self.style.heads == [None, None] {
            self.style.heads = Style::default().heads;
        }
        self.tool = tool;
        self.panning = pan;
        self.gesture = None;
        self.reset_selection();
        self.text_focus = false;
        self.text_selection = None;
        if self.tool.is_some() {
            self.selected.clear();
        }
        if let Some(id) = self.focus {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
    }

    pub(super) fn toolbar(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let colors = WorkbenchColors::from_palette(palette);
        // A single row stays a single row even in the smaller workbench host.
        egui::ScrollArea::horizontal()
            .id_salt("drawing_tools")
            .show(ui, |ui| {
                let tools_width = 9.0 * 40.0 + 8.0 * ui.spacing().item_spacing.x;
                ui.horizontal(|ui| {
                    ui.add_space(((ui.available_width() - tools_width) / 2.0).max(0.0));
                    for (icon, kind, pan, label, key) in [
                        (Icon::Hand, None, true, "Pan", "H"),
                        (Icon::Cursor, None, false, "Select", "V"),
                        (
                            Icon::ShapeRect,
                            Some(Kind::Rectangle),
                            false,
                            "Rectangle",
                            "R",
                        ),
                        (
                            Icon::ShapeDiamond,
                            Some(Kind::Diamond),
                            false,
                            "Diamond",
                            "D",
                        ),
                        (
                            Icon::ShapeCircle,
                            Some(Kind::Ellipse),
                            false,
                            "Ellipse",
                            "O",
                        ),
                        (Icon::ArrowRight, Some(Kind::Arrow), false, "Arrow", "A"),
                        (Icon::ShapeLine, Some(Kind::Line), false, "Line", "L"),
                        (Icon::Pencil, Some(Kind::Freedraw), false, "Pencil", "P"),
                        (Icon::Type, Some(Kind::Text), false, "Text", "T"),
                    ] {
                        let selected = self.panning == pan && self.tool == kind;
                        let fill = if selected {
                            colors.accent
                        } else {
                            colors.raised
                        };
                        let response = ui.add(
                            clip_ui::ui_ext::icon_button(icon, 20.0, fill, None, palette)
                                .min_size(Vec2::splat(38.0)),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::Role::Button,
                                response.enabled(),
                                selected,
                                label,
                            )
                        });
                        ui.painter().text(
                            response.rect.right_bottom() - egui::vec2(3.0, 1.0),
                            egui::Align2::RIGHT_BOTTOM,
                            key,
                            egui::FontId::proportional(9.0),
                            if selected {
                                clip_ui::ui_ext::contrast_text_c32(
                                    fill,
                                    Some(colors.text_primary),
                                    palette,
                                )
                            } else {
                                colors.text_muted
                            },
                        );
                        if response.on_hover_text(format!("{label} ({key})")).clicked() {
                            self.choose_tool(kind, pan, ui.ctx());
                        }
                    }
                });
            });
        ui.add_space(6.0);
    }

    pub(super) fn navigation(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        preview: &Preview,
    ) {
        ui.horizontal_wrapped(|ui| {
            self.camera.controls(ui, palette);
            if ui
                .add(clip_ui::buttons::ButtonRole::Secondary.button("1:1", palette))
                .on_hover_text("Actual size")
                .clicked()
            {
                self.camera.scale = 1.;
            }
            self.layer_controls(ui, palette);
            if ui
                .add(clip_ui::buttons::selection_button(
                    None,
                    "Snap",
                    !self.snapping.disabled,
                    palette,
                ))
                .on_hover_text("Align edges, centers and equal gaps (S). Hold Alt to move freely.")
                .clicked()
            {
                self.snapping.disabled = !self.snapping.disabled;
            }
            preview.status_button(ui, &mut self.notices);
        });
    }

    pub(super) fn properties(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        ui.add_enabled_ui(!self.busy(), |ui| {
            let kind = self
                .tool
                .as_ref()
                .or_else(|| self.single().map(|i| &i.kind))
                .cloned();
            let arrow = kind == Some(Kind::Arrow);
            let text = kind == Some(Kind::Text);
            if kind == Some(Kind::Image) {
                crate::ui_ext::section_header(ui, "Image", palette);
                ui.weak("Drag a corner to resize the image.");
                self.opacity(ui);
                self.selection_actions(ui, palette);
                return;
            }
            let count = self.arrangeable_count();
            if count >= 2 && !self.panning {
                self.arrangement(ui, palette, count);
                ui.add_space(6.);
            }
            self.path_controls(ui, palette);
            if self.tool == Some(Kind::Freedraw) {
                ui.checkbox(&mut self.pencil.enabled,"Hold for shapes")
                    .on_hover_text("Pause to turn a stroke into a rectangle, diamond, oval, line or arrow.");
                if self.pencil.enabled {
                    if let Some(Gesture::Draw{kind,..})=self.pencil.feedback(self.gesture.as_ref())
                        && *kind!=Kind::Freedraw {
                        ui.colored_label(WorkbenchColors::from_palette(palette).link,format!(
                            "Release for {}. Hold Alt to keep the ink.",kind.as_str()));
                    } else {
                        ui.weak("Pause at the end. Release to accept the shape or hold Alt to keep the ink.");
                    }
                }
                ui.add_space(6.);
            }
            if arrow {
                let mut attach = !self.free_arrow;
                ui.checkbox(&mut attach, "Attach to shapes")
                    .on_hover_text("Hold Alt to draw a free arrow");
                self.free_arrow = !attach;
                self.marker_options(ui, palette);
                ui.add_space(6.);
            }
            ui.label("Stroke");
            let stroke = self.style.stroke.clone();
            if let Some(color) = swatches(
                ui,
                &stroke,
                &["#1e1e1e", "#e03131", "#2f9e44", "#1971c2", "#f08c00"],
            ) {
                self.paint_control(Paint::Stroke(color));
            }
            if !arrow && !text {
                ui.add_space(8.0);
                ui.label("Background");
                let fill = self.style.fill.clone();
                if let Some(color) = swatches(
                    ui,
                    &fill,
                    &["transparent", "#ffc9c9", "#b2f2bb", "#a5d8ff", "#ffec99"],
                ) {
                    self.paint_control(Paint::Fill(color));
                }

                if self.style.fill != "transparent" {
                    self.fill_options(ui, palette);
                }
            }
            if !text {
                ui.add_space(6.);
                self.stroke_options(ui, palette);
                ui.add_space(6.);
                ui.label("Stroke finish");
                ui.horizontal(|ui| {
                    for (roughness, label) in [(0.0, "Clean"), (1.0, "Sketch"), (2.0, "Rough")] {
                        if ui
                            .selectable_label(self.style.roughness == roughness, label)
                            .clicked()
                        {
                            self.paint_control(Paint::Roughness(roughness));
                        }
                    }
                });
            }
            self.opacity(ui);
            self.selection_actions(ui, palette);
        });
    }
    fn opacity(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0);
        ui.label("Opacity");
        let response = ui
            .add(egui::Slider::new(&mut self.style.opacity, 0..=100).suffix("%"))
            .on_hover_text("Shape opacity (double-click to reset)");
        // One accepted transaction per completed drag, never a write for
        // each pointer frame. Keyboard changes still apply immediately.
        if clip_ui::sliders::slider_double_clicked(ui, &response) {
            self.style.opacity = 100;
            self.paint_control(Paint::Opacity(100));
        } else if response.drag_stopped() || response.changed() && !response.dragged() {
            self.paint_control(Paint::Opacity(self.style.opacity));
        }
    }
    fn arrangement(&mut self, ui: &mut egui::Ui, palette: &AppPalette, count: usize) {
        use little_clip_core::diagram::drawing::Arrangement::*;
        crate::ui_ext::section_header(ui, "Arrange", palette);
        let mut button = |ui: &mut egui::Ui, label: &str, vertical, operation| {
            if ui
                .add_enabled(
                    !matches!(operation, Space) || count > 2,
                    clip_ui::buttons::ButtonRole::Secondary
                        .button(label, palette)
                        .compact(),
                )
                .clicked()
            {
                self.queue(Change::Arrange {
                    ids: self.selected.clone(),
                    vertical,
                    operation,
                });
            }
        };
        for (vertical, labels) in [
            (false, ["Left", "Center", "Right"]),
            (true, ["Top", "Middle", "Bottom"]),
        ] {
            ui.horizontal_wrapped(|ui| {
                for (label, operation) in labels.into_iter().zip([Start, Center, End]) {
                    button(ui, label, vertical, operation);
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            button(ui, "Space X", false, Space);
            button(ui, "Space Y", true, Space);
        });
    }
    fn selection_actions(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        if self.tool.is_none() && !self.panning && !self.selected.is_empty() {
            ui.add_space(8.0);
            crate::ui_ext::section_header(ui, "Actions", palette);
            ui.horizontal(|ui| {
                if ui
                    .add(clip_ui::buttons::ButtonRole::Destructive.button_with_icon(
                        Some(Icon::Trash),
                        "Delete",
                        palette,
                    ))
                    .on_hover_text("Delete selection")
                    .clicked()
                {
                    self.queue(Change::Delete {
                        ids: self.selected.clone(),
                    });
                }
                if self.single().is_some_and(Item::is_shape)
                    && self.can_label()
                    && ui
                        .add(clip_ui::buttons::ButtonRole::Secondary.button("Add label", palette))
                        .on_hover_text("Add a centered label to the selected shape")
                        .clicked()
                {
                    self.new_text([0.0; 2], self.selected.first().cloned());
                }
            });
        }
    }
}
