//! Shared workspace and tool navigation. Parameter choices and on/off toggles use buttons.
use crate::icons::Icon;
use crate::ui_appearance::WorkbenchColors;
use crate::ui_ext::{
    BUTTON_PADDING_X, COMPACT_CONTROL_HEIGHT, CONTROL_CORNER_RADIUS, CONTROL_HEIGHT,
    CONTROL_ICON_SIZE, SPACE_SM, SPACE_XS, contrast_text_c32,
};
use egui::{Color32, CornerRadius, Id, Key, Rect, Response, Sense, Stroke, TextStyle, Ui, Vec2};
use little_clip_core::palette::AppPalette;

const CLOSE_BUTTON_WIDTH: f32 = 22.0;
const OVERFLOW_MENU_WIDTH: f32 = 28.0;
const OVERFLOW_CHEVRON_WIDTH: f32 = 22.0;

pub struct Tab<'a, T> {
    value: T,
    label: &'a str,
    icon: Option<Icon>,
}

impl<'a, T> Tab<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self {
            value,
            label,
            icon: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    fn spacing(compact: bool) -> (f32, f32) {
        if compact {
            (6.0, SPACE_XS)
        } else {
            (BUTTON_PADDING_X, SPACE_SM)
        }
    }

    fn natural_width(&self, ui: &Ui, closable: bool, compact: bool) -> f32 {
        let (pad_x, icon_gap) = Self::spacing(compact);
        let font = TextStyle::Button.resolve(ui.style());
        let text_width = ui.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(self.label.to_owned(), font, Color32::WHITE)
                .size()
                .x
        });
        let icon_width = self.icon.map_or(0.0, |_| CONTROL_ICON_SIZE + icon_gap);
        let close_width = if closable { CLOSE_BUTTON_WIDTH } else { 0.0 };
        (text_width.ceil() + icon_width + close_width + 2.0 * pad_x + 2.0).max(CONTROL_HEIGHT)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Drawing keeps target, geometry, content and palette explicit at the rendering boundary"
    )]
    fn show(
        &self,
        ui: &mut Ui,
        selected: bool,
        vertical: bool,
        width: Option<f32>,
        focused: bool,
        closable: bool,
        compact: bool,
        palette: &AppPalette,
    ) -> (Response, bool) {
        let colors = WorkbenchColors::from_palette(palette);
        let font = TextStyle::Button.resolve(ui.style());
        let (pad_x, icon_gap) = Self::spacing(compact);
        let icon_width = self.icon.map_or(0.0, |_| CONTROL_ICON_SIZE + icon_gap);
        let close_width = if closable { CLOSE_BUTTON_WIDTH } else { 0.0 };
        let natural_width = self.natural_width(ui, closable, compact);
        let size = Vec2::new(
            width
                .unwrap_or(natural_width)
                .min(ui.max_rect().width().max(1.0))
                .max(1.0),
            CONTROL_HEIGHT,
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::CLICK);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Tab, response.enabled(), selected, self.label)
        });

        let hover_bg = if palette.is_dark {
            Color32::from_gray(44)
        } else {
            Color32::from_gray(236)
        };
        let background = if selected {
            colors.raised
        } else if response.hovered() {
            hover_bg
        } else {
            Color32::TRANSPARENT
        };
        let fg_surface = if background == Color32::TRANSPARENT {
            colors.recessed
        } else {
            background
        };
        let foreground = contrast_text_c32(
            fg_surface,
            Some(if selected {
                colors.text_primary
            } else {
                colors.text_secondary
            }),
            palette,
        );

        let text_width = (rect.width() - icon_width - close_width - 2.0 * pad_x).max(1.0);
        let measured = ui.fonts_mut(|fonts| {
            fonts.layout_no_wrap(self.label.to_owned(), font.clone(), foreground)
        });
        let (galley, is_elided) = if measured.size().x > text_width + 1.0 {
            let mut text_job =
                egui::text::LayoutJob::simple(self.label.to_owned(), font, foreground, text_width);
            text_job.wrap.max_rows = 1;
            text_job.wrap.break_anywhere = true;
            let elided = ui.fonts_mut(|fonts| fonts.layout_job(text_job));
            let truncated = elided.elided || measured.size().x > text_width + 1.0;
            (elided, truncated)
        } else {
            (measured, false)
        };

        let clip = rect.intersect(ui.clip_rect());
        let painter = ui.painter().with_clip_rect(clip);
        let rounding = if vertical {
            CornerRadius {
                nw: 0,
                ne: CONTROL_CORNER_RADIUS as u8,
                sw: 0,
                se: CONTROL_CORNER_RADIUS as u8,
            }
        } else {
            CornerRadius {
                nw: CONTROL_CORNER_RADIUS as u8,
                ne: CONTROL_CORNER_RADIUS as u8,
                sw: 0,
                se: 0,
            }
        };

        if background != Color32::TRANSPARENT {
            painter.rect_filled(rect, rounding, background);
        }
        if selected {
            if vertical {
                painter.line_segment(
                    [rect.left_top(), rect.left_bottom()],
                    Stroke::new(2.0_f32, colors.accent),
                );
            } else {
                // Frame top and sides cleanly while leaving the bottom edge open onto the indicator.
                let radius = rounding.nw as f32;
                painter.line_segment(
                    [
                        egui::pos2(rect.left() + 0.5, rect.bottom() - 2.0),
                        egui::pos2(rect.left() + 0.5, rect.top() + radius),
                    ],
                    Stroke::new(1.0_f32, colors.border_subtle),
                );
                painter.line_segment(
                    [
                        egui::pos2(rect.left() + radius, rect.top() + 0.5),
                        egui::pos2(rect.right() - radius, rect.top() + 0.5),
                    ],
                    Stroke::new(1.0_f32, colors.border_subtle),
                );
                painter.line_segment(
                    [
                        egui::pos2(rect.right() - 0.5, rect.top() + radius),
                        egui::pos2(rect.right() - 0.5, rect.bottom() - 2.0),
                    ],
                    Stroke::new(1.0_f32, colors.border_subtle),
                );
            }
        }

        let indicator = if vertical {
            Rect::from_min_size(
                rect.min,
                Vec2::new(if selected { 3.0 } else { 1.0 }, rect.height()),
            )
        } else {
            Rect::from_min_size(
                egui::pos2(
                    rect.left(),
                    rect.bottom() - if selected { 2.0 } else { 1.0 },
                ),
                Vec2::new(rect.width(), if selected { 2.0 } else { 1.0 }),
            )
        };
        if selected {
            painter.rect_filled(indicator, CornerRadius::ZERO, colors.accent);
        } else if vertical {
            painter.rect_filled(indicator, CornerRadius::ZERO, colors.border_subtle);
        }

        let content_width = galley.size().x + icon_width + close_width;
        let min_x = rect.left() + pad_x;
        let max_x = (rect.right() - pad_x - content_width).max(min_x);
        let content_x = if vertical {
            min_x
        } else {
            (rect.center().x - content_width * 0.5).clamp(min_x, max_x)
        };

        if let Some(icon) = self.icon {
            icon.image_tinted(CONTROL_ICON_SIZE, foreground).paint_at(
                ui,
                Rect::from_min_size(
                    egui::pos2(content_x, rect.center().y - CONTROL_ICON_SIZE * 0.5),
                    Vec2::splat(CONTROL_ICON_SIZE),
                ),
            );
        }
        painter.galley_with_override_text_color(
            egui::pos2(
                content_x + icon_width,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            foreground,
        );
        if focused && selected {
            let focus_rect = if vertical {
                rect.shrink2(egui::vec2(3.0, 2.0))
            } else {
                Rect::from_min_max(
                    rect.min + egui::vec2(2.0, 2.0),
                    egui::pos2(rect.right() - 2.0, rect.bottom() - 4.0),
                )
            };
            if focus_rect.is_positive() {
                painter.rect_stroke(
                    focus_rect,
                    CornerRadius::from(3),
                    Stroke::new(1.5_f32, colors.focus),
                    egui::StrokeKind::Inside,
                );
            }
        }
        let close_clicked =
            closable && tab_close_button(ui, rect, response.id, self.label, foreground, palette);
        let response = if is_elided {
            response.on_hover_text(self.label)
        } else {
            response
        };
        (response, close_clicked)
    }
}

/// A tab's independent close target, with its own focus, tooltip and accessible name.
fn tab_close_button(
    ui: &mut Ui,
    tab: Rect,
    id: Id,
    label: &str,
    foreground: Color32,
    palette: &AppPalette,
) -> bool {
    let rect = Rect::from_min_max(
        egui::pos2(tab.right() - CLOSE_BUTTON_WIDTH, tab.top()),
        tab.max,
    );
    let response = ui.interact(rect, id.with("close"), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("Remove {label}"),
        )
    });
    let colors = WorkbenchColors::from_palette(palette);
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let icon_color = if response.hovered() || response.has_focus() {
        painter.rect_filled(rect.shrink(3.0), 3.0, colors.danger.gamma_multiply(0.22));
        colors.danger
    } else {
        foreground
    };
    Icon::Close
        .image_tinted(12.0, icon_color)
        .paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(12.0)));
    response.on_hover_text(format!("Remove {label}")).clicked()
}

/// A single-row scrollable/overflowing tab strip, or a vertical tool rail.
/// Returns only actual selection changes.
pub struct TabBar<'a, T> {
    id: Id,
    selected: T,
    tabs: &'a [Tab<'a, T>],
    palette: &'a AppPalette,
    equal_widths: bool,
    vertical: bool,
    fill_width: bool,
}

impl<'a, T: Copy + PartialEq> TabBar<'a, T> {
    pub fn new(
        id: impl std::hash::Hash + std::fmt::Debug,
        selected: T,
        tabs: &'a [Tab<'a, T>],
        palette: &'a AppPalette,
    ) -> Self {
        Self {
            id: Id::unique(id),
            selected,
            tabs,
            palette,
            equal_widths: false,
            vertical: false,
            fill_width: false,
        }
    }

    pub fn equal_widths(mut self) -> Self {
        self.equal_widths = true;
        self
    }

    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// Expands the tab baseline track across the full available width when tabs fit.
    pub fn fill_width(mut self) -> Self {
        self.fill_width = true;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Option<T> {
        self.show_impl(ui, false).0
    }

    /// Returns selection and close actions independently, including for inactive tabs.
    ///
    /// Closing a tab never selects it. The caller owns removal and the resulting selection.
    pub fn show_closable(self, ui: &mut Ui) -> (Option<T>, Option<T>) {
        self.show_impl(ui, true)
    }

    fn show_impl(self, ui: &mut Ui, closable: bool) -> (Option<T>, Option<T>) {
        if self.tabs.is_empty() {
            return (None, None);
        }
        ui.push_id(self.id, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let focus_id = ui.make_persistent_id("tab_focus");
            let focused = ui.memory(|memory| memory.has_focus(focus_id));
            let mut changed = None;
            let mut closed = None;
            let colors = WorkbenchColors::from_palette(self.palette);

            let bar_rect = if self.vertical {
                let width = ui.available_width().max(1.0);
                let col = ui.vertical(|ui| {
                    for tab in self.tabs {
                        let selected = tab.value == self.selected;
                        let (response, close_clicked) = tab.show(
                            ui,
                            selected,
                            true,
                            Some(width),
                            focused,
                            closable,
                            false,
                            self.palette,
                        );
                        if close_clicked {
                            closed = Some(tab.value);
                        }
                        if response.clicked() && !selected && !close_clicked {
                            changed = Some(tab.value);
                        }
                    }
                });
                col.response.rect
            } else {
                let available = ui.available_width().max(1.0);
                let natural_widths: Vec<f32> = self
                    .tabs
                    .iter()
                    .map(|tab| tab.natural_width(ui, closable, false))
                    .collect();

                let (fits, compact_mode, active_widths) = if self.equal_widths {
                    let max_natural = natural_widths.iter().copied().fold(0.0_f32, f32::max);
                    let fits = max_natural * self.tabs.len() as f32 <= available + 0.5;
                    (fits, false, natural_widths)
                } else {
                    let total_natural: f32 = natural_widths.iter().sum();
                    if total_natural <= available + 0.5 {
                        (true, false, natural_widths)
                    } else {
                        let compact_widths: Vec<f32> = self
                            .tabs
                            .iter()
                            .map(|tab| tab.natural_width(ui, closable, true))
                            .collect();
                        let total_compact: f32 = compact_widths.iter().sum();
                        if total_compact <= available + 0.5 {
                            (true, true, compact_widths)
                        } else {
                            (false, true, compact_widths)
                        }
                    }
                };

                if fits {
                    let tab_widths: Vec<f32> = if self.equal_widths {
                        let equal = (available / self.tabs.len() as f32).floor().max(1.0);
                        vec![equal; self.tabs.len()]
                    } else {
                        active_widths
                    };
                    let used_width: f32 = tab_widths.iter().sum();
                    let row_width = if self.fill_width || self.equal_widths {
                        available
                    } else {
                        used_width.min(available)
                    };
                    let (row_rect, _) = ui
                        .allocate_exact_size(Vec2::new(row_width, CONTROL_HEIGHT), Sense::hover());
                    let baseline = Rect::from_min_size(
                        egui::pos2(row_rect.left(), row_rect.bottom() - 1.0),
                        Vec2::new(row_rect.width(), 1.0),
                    );
                    ui.painter().with_clip_rect(ui.clip_rect()).rect_filled(
                        baseline,
                        CornerRadius::ZERO,
                        colors.border_subtle,
                    );

                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(row_rect)
                            .layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    child.set_clip_rect(row_rect.intersect(ui.clip_rect()));
                    child.spacing_mut().item_spacing.x = 0.0;
                    for (tab, tab_w) in self.tabs.iter().zip(tab_widths) {
                        let selected = tab.value == self.selected;
                        let (response, close_clicked) = tab.show(
                            &mut child,
                            selected,
                            false,
                            Some(tab_w),
                            focused,
                            closable,
                            compact_mode,
                            self.palette,
                        );
                        if close_clicked {
                            closed = Some(tab.value);
                        }
                        if response.clicked() && !selected && !close_clicked {
                            changed = Some(tab.value);
                        }
                    }
                    row_rect
                } else {
                    let (row_rect, _) = ui
                        .allocate_exact_size(Vec2::new(available, CONTROL_HEIGHT), Sense::hover());
                    let baseline = Rect::from_min_size(
                        egui::pos2(row_rect.left(), row_rect.bottom() - 1.0),
                        Vec2::new(row_rect.width(), 1.0),
                    );
                    ui.painter().with_clip_rect(ui.clip_rect()).rect_filled(
                        baseline,
                        CornerRadius::ZERO,
                        colors.border_subtle,
                    );

                    let show_chevrons = available >= 140.0;
                    let left_ctrl_w = if show_chevrons {
                        OVERFLOW_CHEVRON_WIDTH
                    } else {
                        0.0
                    };
                    let right_ctrl_w = if show_chevrons {
                        OVERFLOW_CHEVRON_WIDTH + OVERFLOW_MENU_WIDTH + SPACE_XS
                    } else {
                        OVERFLOW_MENU_WIDTH
                    };
                    let viewport_w =
                        (row_rect.width() - left_ctrl_w - right_ctrl_w - SPACE_XS).max(1.0);
                    let viewport_rect = Rect::from_min_size(
                        egui::pos2(row_rect.left() + left_ctrl_w, row_rect.top()),
                        Vec2::new(viewport_w, CONTROL_HEIGHT),
                    );

                    let mut offsets = Vec::with_capacity(self.tabs.len());
                    let mut cursor_x = 0.0_f32;
                    for &w in &active_widths {
                        offsets.push((cursor_x, w));
                        cursor_x += w;
                    }
                    let total_content_w = cursor_x;
                    let max_scroll = (total_content_w - viewport_w).max(0.0);

                    let scroll_id = self.id.with("overflow_scroll_x");
                    let prev_sel_id = self.id.with("overflow_prev_selected");
                    let mut scroll_x: f32 = ui.data(|data| data.get_temp(scroll_id)).unwrap_or(0.0);
                    let selected_idx = self.tabs.iter().position(|t| t.value == self.selected);
                    let prev_idx: Option<usize> = ui.data(|data| data.get_temp(prev_sel_id));

                    if let Some(sel_idx) = selected_idx
                        && prev_idx != Some(sel_idx)
                    {
                        let (tab_start, tab_w) = offsets[sel_idx];
                        let tab_end = tab_start + tab_w;
                        if tab_start < scroll_x {
                            scroll_x = tab_start;
                        } else if tab_end > scroll_x + viewport_w {
                            scroll_x = (tab_end - viewport_w).max(0.0);
                        }
                    }

                    if ui.rect_contains_pointer(viewport_rect) {
                        let wheel = ui.input(|i| i.smooth_scroll_delta);
                        if wheel.x.abs() > 0.0 || wheel.y.abs() > 0.0 {
                            scroll_x -= wheel.x + wheel.y;
                        }
                    }
                    scroll_x = scroll_x.clamp(0.0, max_scroll);

                    let step = (viewport_w * 0.6).max(64.0);
                    if show_chevrons {
                        let left_rect = Rect::from_min_size(
                            row_rect.min,
                            Vec2::new(OVERFLOW_CHEVRON_WIDTH, COMPACT_CONTROL_HEIGHT),
                        );
                        let left_btn = Rect::from_center_size(
                            egui::pos2(left_rect.center().x, row_rect.center().y),
                            Vec2::splat(OVERFLOW_CHEVRON_WIDTH),
                        );
                        let mut left_ui =
                            ui.new_child(egui::UiBuilder::new().max_rect(left_btn).layout(
                                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            ));
                        let can_left = scroll_x > 0.5;
                        let resp = left_ui
                            .add_enabled(
                                can_left,
                                crate::ui_ext::icon_button(
                                    Icon::ArrowLeft,
                                    13.0,
                                    colors.panel,
                                    None,
                                    self.palette,
                                )
                                .min_size(Vec2::splat(OVERFLOW_CHEVRON_WIDTH)),
                            )
                            .on_hover_text("Scroll tabs left");
                        if resp.clicked() {
                            scroll_x = (scroll_x - step).max(0.0);
                        }
                    }

                    // Render visible tabs inside clipped viewport
                    let clip = viewport_rect.intersect(ui.clip_rect());
                    for (idx, (tab, (offset_x, tab_w))) in
                        self.tabs.iter().zip(offsets.iter().copied()).enumerate()
                    {
                        let tab_left = viewport_rect.left() - scroll_x + offset_x;
                        let tab_right = tab_left + tab_w;
                        if tab_right <= viewport_rect.left() || tab_left >= viewport_rect.right() {
                            continue;
                        }
                        let tab_rect = Rect::from_min_size(
                            egui::pos2(tab_left, viewport_rect.top()),
                            Vec2::new(tab_w, CONTROL_HEIGHT),
                        );
                        let mut tab_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(tab_rect)
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        tab_ui.set_clip_rect(clip);
                        let selected = Some(idx) == selected_idx;
                        let (response, close_clicked) = tab.show(
                            &mut tab_ui,
                            selected,
                            false,
                            Some(tab_w),
                            focused,
                            closable,
                            compact_mode,
                            self.palette,
                        );
                        if close_clicked {
                            closed = Some(tab.value);
                        }
                        if response.clicked() && !selected && !close_clicked {
                            changed = Some(tab.value);
                        }
                    }

                    // Subtle right/left scroll edge hairlines when overflowing
                    let edge_painter = ui.painter().with_clip_rect(clip);
                    if scroll_x > 0.5 {
                        edge_painter.line_segment(
                            [viewport_rect.left_top(), viewport_rect.left_bottom()],
                            Stroke::new(1.0_f32, colors.border_subtle),
                        );
                    }
                    if scroll_x < max_scroll - 0.5 {
                        edge_painter.line_segment(
                            [viewport_rect.right_top(), viewport_rect.right_bottom()],
                            Stroke::new(1.0_f32, colors.border_subtle),
                        );
                    }

                    if show_chevrons {
                        let right_pos = egui::pos2(
                            viewport_rect.right() + SPACE_XS * 0.5,
                            row_rect.center().y - OVERFLOW_CHEVRON_WIDTH * 0.5,
                        );
                        let right_btn =
                            Rect::from_min_size(right_pos, Vec2::splat(OVERFLOW_CHEVRON_WIDTH));
                        let mut right_ui =
                            ui.new_child(egui::UiBuilder::new().max_rect(right_btn).layout(
                                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            ));
                        let can_right = scroll_x < max_scroll - 0.5;
                        let resp = right_ui
                            .add_enabled(
                                can_right,
                                crate::ui_ext::icon_button(
                                    Icon::ArrowRight,
                                    13.0,
                                    colors.panel,
                                    None,
                                    self.palette,
                                )
                                .min_size(Vec2::splat(OVERFLOW_CHEVRON_WIDTH)),
                            )
                            .on_hover_text("Scroll tabs right");
                        if resp.clicked() {
                            scroll_x = (scroll_x + step).min(max_scroll);
                        }
                    }

                    // Overflow menu listing all tabs
                    let menu_rect = Rect::from_min_size(
                        egui::pos2(
                            row_rect.right() - OVERFLOW_MENU_WIDTH,
                            row_rect.center().y - COMPACT_CONTROL_HEIGHT * 0.5,
                        ),
                        Vec2::new(OVERFLOW_MENU_WIDTH, COMPACT_CONTROL_HEIGHT),
                    );
                    let mut menu_ui =
                        ui.new_child(egui::UiBuilder::new().max_rect(menu_rect).layout(
                            egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                        ));
                    let menu_btn = menu_ui
                        .add(
                            crate::ui_ext::icon_button(
                                Icon::ArrowDown,
                                13.0,
                                colors.raised,
                                None,
                                self.palette,
                            )
                            .min_size(Vec2::new(OVERFLOW_MENU_WIDTH, COMPACT_CONTROL_HEIGHT)),
                        )
                        .on_hover_text("All tabs");
                    egui::Popup::menu(&menu_btn)
                        .close_behavior(egui::PopupCloseBehavior::CloseOnClick)
                        .show(|ui| {
                            egui::ScrollArea::vertical()
                                .max_height(320.0)
                                .show(ui, |ui| {
                                    ui.set_min_width(180.0);
                                    for (idx, tab) in self.tabs.iter().enumerate() {
                                        let is_selected = Some(idx) == selected_idx;
                                        ui.horizontal(|ui| {
                                            let row_btn = if let Some(icon) = tab.icon {
                                                let fg = if is_selected {
                                                    colors.accent
                                                } else {
                                                    colors.text_primary
                                                };
                                                egui::Button::image_and_text(
                                                    icon.image_tinted(CONTROL_ICON_SIZE, fg),
                                                    egui::RichText::new(tab.label).color(fg),
                                                )
                                                .selected(is_selected)
                                            } else {
                                                egui::Button::selectable(is_selected, tab.label)
                                            };
                                            if ui.add(row_btn).clicked() && !is_selected {
                                                changed = Some(tab.value);
                                                ui.close();
                                            }
                                            if closable
                                                && ui
                                                    .add(
                                                        crate::ui_ext::icon_button(
                                                            Icon::Close,
                                                            12.0,
                                                            colors.panel,
                                                            Some(colors.danger),
                                                            self.palette,
                                                        )
                                                        .min_size(Vec2::splat(22.0)),
                                                    )
                                                    .on_hover_text(format!("Remove {}", tab.label))
                                                    .clicked()
                                            {
                                                closed = Some(tab.value);
                                            }
                                        });
                                    }
                                });
                        });

                    ui.data_mut(|data| {
                        data.insert_temp(scroll_id, scroll_x);
                        data.insert_temp(prev_sel_id, selected_idx);
                    });

                    row_rect
                }
            };

            // The strip is one keyboard stop. Its focused indicator follows the active tab.
            let response = ui.interact(bar_rect, focus_id, Sense::focusable_noninteractive());
            if response.gained_focus() {
                ui.ctx().request_repaint();
            }
            if response.has_focus() {
                ui.memory_mut(|memory| {
                    memory.set_focus_lock_filter(
                        focus_id,
                        egui::EventFilter {
                            horizontal_arrows: !self.vertical,
                            vertical_arrows: self.vertical,
                            ..Default::default()
                        },
                    )
                });
                if let Some(index) = self.tabs.iter().position(|tab| tab.value == self.selected)
                    && let Some(target) = self.keyboard_target(ui, index)
                    && self.tabs[target].value != self.selected
                {
                    changed = Some(self.tabs[target].value);
                }
            }
            (changed, closed)
        })
        .inner
    }

    fn keyboard_target(&self, ui: &mut Ui, index: usize) -> Option<usize> {
        let previous = if self.vertical {
            Key::ArrowUp
        } else {
            Key::ArrowLeft
        };
        let next = if self.vertical {
            Key::ArrowDown
        } else {
            Key::ArrowRight
        };
        ui.input_mut(|input| {
            if input.consume_key(egui::Modifiers::NONE, previous) {
                Some((index + self.tabs.len() - 1) % self.tabs.len())
            } else if input.consume_key(egui::Modifiers::NONE, next) {
                Some((index + 1) % self.tabs.len())
            } else if input.consume_key(egui::Modifiers::NONE, Key::Home) {
                Some(0)
            } else if input.consume_key(egui::Modifiers::NONE, Key::End) {
                Some(self.tabs.len() - 1)
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, Pos2, RawInput};
    use little_clip_core::config::WorkbenchAppearance;

    fn render(
        ctx: &egui::Context,
        selected: usize,
        width: f32,
        vertical: bool,
        events: Vec<Event>,
    ) -> (egui::FullOutput, Option<usize>) {
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let tabs = [
            Tab::new(0, "First").icon(Icon::Image),
            Tab::new(1, "Second"),
            Tab::new(2, "Third"),
        ];
        let mut changed = None;
        let output = crate::test_support::run_frame(
            ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 400.0))),
                events,
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let bar =
                            TabBar::new("test_tabs", selected, &tabs, &palette).equal_widths();
                        changed = if vertical {
                            bar.vertical().show(ui)
                        } else {
                            bar.show(ui)
                        };
                    })
                });
            },
        );
        (output, changed)
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn closing_an_inactive_tab_does_not_select_it() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let tabs = [Tab::new(0, "First.wav"), Tab::new(1, "Second.wav")];
        let frame = |events| {
            let mut actions = (None, None);
            let output = crate::test_support::run_frame(
                &ctx,
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 240.0))),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    ctx.root_ui(|ui| {
                        egui::CentralPanel::default().show(ui, |ui| {
                            actions = TabBar::new("closable", 0, &tabs, &palette).show_closable(ui);
                        })
                    });
                },
            );
            (output, actions)
        };
        let (output, _) = frame(vec![]);
        let second_text = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == "Second.wav" => {
                    Some(Rect::from_min_size(text.pos, text.galley.size()))
                }
                _ => None,
            })
            .expect("second tab label must be rendered");
        // Close button sits immediately to the right of the tab text inside its padding.
        let pos = egui::pos2(
            second_text.right() + BUTTON_PADDING_X + 6.0,
            second_text.center().y,
        );
        for pressed in [true, false] {
            let (_, actions) = frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
            assert_eq!(
                actions.0, None,
                "closing an inactive layer must not select it"
            );
            assert_eq!(actions.1, (!pressed).then_some(1));
        }
    }

    #[test]
    fn content_sized_tabs_show_their_full_labels() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Light);
        let tabs = [
            Tab::new(0, "[V]iew").icon(Icon::Image),
            Tab::new(1, "[C]rop").icon(Icon::Crop),
            Tab::new(2, "Auto-Actions [F3]").icon(Icon::Settings),
        ];
        let output = crate::test_support::run_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 400.0))),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        TabBar::new("natural_tabs", 0, &tabs, &palette).show(ui);
                    })
                });
            },
        );
        for shape in &output.shapes {
            if let egui::epaint::Shape::Text(text) = &shape.shape {
                assert!(
                    !text.galley.elided,
                    "tab label was needlessly truncated: {}",
                    text.galley.text()
                );
                assert!(
                    shape
                        .clip_rect
                        .contains_rect(Rect::from_min_size(text.pos, text.galley.size()))
                );
            }
        }
    }

    #[test]
    fn narrow_tab_bars_stay_single_row_and_inside_host() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        for (width, vertical) in [(180.0, false), (900.0, false), (180.0, true)] {
            let (output, changed) = render(&ctx, 0, width, vertical, Vec::new());
            assert!(changed.is_none());
            let first = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::epaint::Shape::Text(t) if t.galley.text() == "First" => {
                        Some(Rect::from_min_size(t.pos, t.galley.size()))
                    }
                    _ => None,
                })
                .expect("first tab visible");
            for shape in &output.shapes {
                if let egui::epaint::Shape::Text(t) = &shape.shape {
                    assert!(shape.clip_rect.right() <= width + 0.5);
                    if !vertical {
                        assert!(
                            (t.pos.y - first.top()).abs() <= 4.0,
                            "tab row wrapped vertically at width={width}: {first:?} vs {}",
                            t.galley.text()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn fill_width_tabs_paint_full_width_baseline() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let tabs = [Tab::new(0, "One"), Tab::new(1, "Two")];
        let mut bar_width = 0.0;
        let output = crate::test_support::run_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 200.0))),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        bar_width = ui.available_width();
                        TabBar::new("full_width_tabs", 0, &tabs, &palette)
                            .fill_width()
                            .show(ui);
                    })
                });
            },
        );
        let has_full_baseline = output.shapes.iter().any(|s| match &s.shape {
            egui::epaint::Shape::Rect(rect) => {
                (rect.rect.height() - 1.0).abs() < 0.1
                    && (rect.rect.width() - bar_width).abs() < 1.0
            }
            _ => false,
        });
        assert!(has_full_baseline, "expected baseline spanning {bar_width}");
    }

    #[test]
    fn clicking_another_tab_changes_selection_and_active_click_is_a_noop() {
        use egui_kittest::{Harness, kittest::Queryable};

        let palette = AppPalette::default();
        let tabs = [Tab::new(0, "First"), Tab::new(1, "Second")];
        let mut harness = Harness::builder()
            .with_context_setup(crate::ui_ext::configure_workbench_style)
            .build_ui_state(
                |ui, (selected, changes)| {
                    if let Some(next) =
                        TabBar::new("test_tabs", *selected, &tabs, &palette).show(ui)
                    {
                        *selected = next;
                        *changes += 1;
                    }
                },
                (0, 0),
            );

        harness.get_by_label("Second").click();
        harness.run();
        assert_eq!(*harness.state(), (1, 1));

        harness.get_by_label("Second").click();
        harness.run();
        assert_eq!(*harness.state(), (1, 1));
    }

    #[test]
    fn focused_tabs_support_arrows_home_end_and_wraparound() {
        for vertical in [false, true] {
            let ctx = egui::Context::default();
            let _ = render(&ctx, 0, 900.0, vertical, Vec::new());
            let _ = render(&ctx, 0, 900.0, vertical, vec![key(Key::Tab)]);
            assert!(ctx.memory(|memory| memory.focused().is_some()));
            let _ = render(&ctx, 0, 900.0, vertical, Vec::new());
            let next = if vertical {
                Key::ArrowDown
            } else {
                Key::ArrowRight
            };
            let previous = if vertical {
                Key::ArrowUp
            } else {
                Key::ArrowLeft
            };
            let mut selected = 0;
            for (pressed, expected) in [
                (next, 1),
                (Key::End, 2),
                (next, 0),
                (previous, 2),
                (Key::Home, 0),
            ] {
                let (_, change) = render(&ctx, selected, 900.0, vertical, vec![key(pressed)]);
                assert_eq!(
                    change,
                    Some(expected),
                    "vertical={vertical}, key={pressed:?}, focus={:?}",
                    ctx.memory(|memory| memory.focused())
                );
                selected = expected;
            }
        }
    }

    #[test]
    fn tab_bar_tightens_padding_before_activating_overflow() {
        let ctx = egui::Context::default();
        crate::ui_ext::configure_workbench_style(&ctx);
        let palette = crate::ui_appearance::palette(WorkbenchAppearance::Dark);
        let labels = [
            "[V]iew",
            "[C]rop",
            "Des[K]ew",
            "[F]lip/Rotate",
            "[X] Redact",
            "[M]arkup",
            "[P]ick Color",
            "Re[S]ize",
            "Conver[T]",
            "[O]CR",
            "[B]arcode",
            "[R]emove BG",
            "[D]epth Map",
            "Decorrelation Stretch",
            "Film [L]ook",
            "Creative FX",
        ];
        let tabs: Vec<_> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| Tab::new(i, label).icon(Icon::Image))
            .collect();

        let mut total_normal = 0.0_f32;
        let mut total_compact = 0.0_f32;
        let _ = crate::test_support::run_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(2400.0, 200.0))),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    total_normal = tabs.iter().map(|t| t.natural_width(ui, false, false)).sum();
                    total_compact = tabs.iter().map(|t| t.natural_width(ui, false, true)).sum();
                });
            },
        );
        assert!(total_compact < total_normal - 100.0);

        let mid_width = ((total_compact + total_normal) * 0.5).ceil();
        let mid_output = crate::test_support::run_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(mid_width + 32.0, 200.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.set_width(mid_width);
                        TabBar::new("density_fit", 0, &tabs, &palette)
                            .fill_width()
                            .show(ui);
                    });
                });
            },
        );
        let painted_mid: Vec<_> = mid_output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        for label in labels {
            assert!(
                painted_mid.iter().any(|t| t == label),
                "expected all tabs to fit at compact width {mid_width}: missing {label} in {painted_mid:?}"
            );
        }

        let narrow_width = (total_compact - 80.0).max(320.0);
        let narrow_output = crate::test_support::run_frame(
            &ctx,
            RawInput {
                screen_rect: Some(Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new(narrow_width + 32.0, 200.0),
                )),
                ..Default::default()
            },
            |ctx| {
                ctx.root_ui(|ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.set_width(narrow_width);
                        TabBar::new("density_overflow", 0, &tabs, &palette)
                            .fill_width()
                            .show(ui);
                    });
                });
            },
        );
        let painted_narrow: Vec<_> = narrow_output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::epaint::Shape::Text(text) => Some(text.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        assert!(
            !painted_narrow.iter().any(|t| t == "Creative FX"),
            "expected overflow below compact width {narrow_width}: {painted_narrow:?}"
        );
    }
}
