//! Shared navigation for raster pages in PDFs, notebooks and comic archives.
//! The document owner supplies textures and handles asynchronous page reads.
use egui::{CornerRadius, Stroke, Vec2};

/// Paint a page or index in the same framed region as a document sidebar.
pub fn pane(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    palette: &little_clip_core::palette::AppPalette,
    render: impl FnOnce(&mut egui::Ui),
) {
    let colors = crate::ui_appearance::WorkbenchColors::from_palette(palette);
    crate::shell::StudioPanelLayout::show_region(ui, rect, |ui| {
        egui::Frame::NONE
            .fill(colors.recessed)
            .stroke(Stroke::new(1.0_f32, colors.panel))
            .corner_radius(CornerRadius::from(crate::ui_ext::PANEL_CORNER_RADIUS))
            .inner_margin(egui::Margin::from(crate::ui_ext::SPACE_SM))
            .show(ui, render);
    });
}

fn editing_text(ctx: &egui::Context) -> bool {
    ctx.memory(|memory| memory.focused())
        .is_some_and(|id| egui::TextEdit::load_state(ctx, id).is_some())
}

/// Resolve one-based page navigation. Leave shortcuts to a focused text input.
pub fn page_destination(ctx: &egui::Context, selected: usize, count: usize) -> Option<usize> {
    if editing_text(ctx) || !(1..=count).contains(&selected) {
        return None;
    }

    let mut destination = None;
    ctx.input_mut(|input| {
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
                ..
            } = event
            else {
                return true;
            };
            let page = destination.unwrap_or(selected);
            destination = Some(match key {
                egui::Key::PageDown | egui::Key::ArrowDown | egui::Key::ArrowRight => {
                    page.saturating_add(1).min(count)
                }
                egui::Key::PageUp | egui::Key::ArrowUp | egui::Key::ArrowLeft => {
                    page.saturating_sub(1).max(1)
                }
                egui::Key::Home => 1,
                egui::Key::End => count,
                _ => return true,
            });
            false
        });
    });

    destination
}

fn zoom_key(ui: &egui::Ui) -> Option<clip_ui::ui_ext::ZoomAction> {
    use clip_ui::ui_ext::ZoomAction;
    use egui::{Key, Modifiers};
    if !ui.is_enabled() || editing_text(ui.ctx()) || clip_ui::ui_ext::popup_open(ui.ctx()) {
        return None;
    }
    ui.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Plus)
            || input.consume_key(Modifiers::NONE, Key::Equals)
        {
            Some(ZoomAction::ZoomIn)
        } else if input.consume_key(Modifiers::NONE, Key::Minus) {
            Some(ZoomAction::ZoomOut)
        } else if input.consume_key(Modifiers::COMMAND, Key::Num0) {
            Some(ZoomAction::Fit)
        } else {
            None
        }
    })
}

/// Contained rectangle for a page with the given source dimensions.
pub fn fitted_page_rect(rect: egui::Rect, dimensions: (u32, u32)) -> egui::Rect {
    let (width, height) = dimensions;
    let aspect = if width > 0 && height > 0 {
        width as f32 / height as f32
    } else {
        1.0
    };
    let fitted_size = if rect.width() / aspect <= rect.height() {
        Vec2::new(rect.width(), rect.width() / aspect)
    } else {
        Vec2::new(rect.height() * aspect, rect.height())
    };
    egui::Rect::from_center_size(rect.center(), fitted_size)
}

/// View-local navigation of the selected page, relative to its fitted size.
pub struct PageViewport {
    pub(crate) page_num: Option<usize>,
    pub(crate) zoom: f32,
    pub(crate) pan: Vec2,
    pub(crate) pan_with_primary: bool,
}

impl Default for PageViewport {
    fn default() -> Self {
        Self {
            page_num: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            pan_with_primary: true,
        }
    }
}

impl PageViewport {
    /// Reset the camera only when the reader actually changes pages.
    pub fn select_page(&mut self, page_num: usize) {
        if self.page_num != Some(page_num) {
            *self = Self {
                page_num: Some(page_num),
                ..Self::default()
            };
        }
    }

    pub(crate) fn page_rect(&mut self, viewport: egui::Rect, dimensions: (u32, u32)) -> egui::Rect {
        let size = fitted_page_rect(viewport, dimensions).size() * self.zoom;
        let overflow = ((size - viewport.size()) * 0.5).max(Vec2::ZERO);
        self.pan.x = self.pan.x.clamp(-overflow.x, overflow.x);
        self.pan.y = self.pan.y.clamp(-overflow.y, overflow.y);
        egui::Rect::from_center_size(viewport.center() + self.pan, size)
    }

    /// Display a texture with pointer-centered zoom, pan and double-click reset.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        texture: egui::TextureId,
        dimensions: (u32, u32),
    ) -> egui::Response {
        let (viewport, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.0)),
            egui::Sense::click_and_drag(),
        );
        // Clamp before interaction as well, since the host or page aspect may change.
        self.page_rect(viewport, dimensions);
        if response.hovered() {
            let scroll = clip_ui::ui_ext::wheel_delta_including_start(ui.ctx()).y;
            let zoom = ui.input(|i| i.zoom_delta()) * (scroll * 0.002).exp();
            if zoom != 1.0 {
                let old_zoom = self.zoom;
                self.zoom = (old_zoom * zoom).clamp(0.25, 32.0);
                if let Some(pointer) = response.hover_pos() {
                    self.pan +=
                        (pointer - viewport.center() - self.pan) * (1.0 - self.zoom / old_zoom);
                }
            }
        }
        if response.dragged()
            && (self.pan_with_primary || response.dragged_by(egui::PointerButton::Middle))
        {
            self.pan += response.drag_delta();
        }
        if response.double_clicked() && self.pan_with_primary {
            self.zoom = 1.0;
            self.pan = Vec2::ZERO;
        }
        let page_rect = self.page_rect(viewport, dimensions);
        if page_rect.width() > viewport.width() || page_rect.height() > viewport.height() {
            response.clone().on_hover_cursor(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        ui.painter_at(viewport).image(
            texture,
            page_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        response
    }

    /// Zoom controls shared by page readers. The percentage is relative to fit.
    pub fn zoom_controls(
        &mut self,
        ui: &mut egui::Ui,
        palette: &little_clip_core::palette::AppPalette,
    ) {
        use clip_ui::ui_ext::ZoomAction;
        let action =
            clip_ui::ui_ext::zoom_control_bar(ui, (self.zoom * 100.).round() as u32, palette);
        match action.or_else(|| zoom_key(ui)) {
            Some(ZoomAction::ZoomIn) => self.zoom = (self.zoom * 1.25).min(32.),
            Some(ZoomAction::ZoomOut) => self.zoom = (self.zoom / 1.25).max(0.25),
            Some(ZoomAction::Fit) => {
                self.zoom = 1.;
                self.pan = Vec2::ZERO;
            }
            None => {}
        }
    }

    /// Fit the horizontal axis and start at the top of a tall page.
    pub fn fit_width(&mut self, viewport: egui::Rect, dimensions: (u32, u32)) {
        if !viewport.is_positive() {
            return;
        }
        let fit = fitted_page_rect(viewport, dimensions);
        self.zoom = (viewport.width() / fit.width()).clamp(1., 32.);
        self.pan = egui::vec2(
            0.,
            ((fit.height() * self.zoom - viewport.height()) * 0.5).max(0.),
        );
    }
}

#[test]
fn width_fit_starts_at_page_top_and_stays_centered_on_landscape_pages() {
    let mut view = PageViewport::default();
    let viewport = egui::Rect::from_min_size(egui::pos2(50., 30.), Vec2::splat(600.));
    for dimensions in [(300, 600), (600, 300)] {
        view.fit_width(viewport, dimensions);
        let page = view.page_rect(viewport, dimensions);
        assert_eq!(page.x_range(), viewport.x_range());
        if dimensions.1 > dimensions.0 {
            assert_eq!(page.top(), viewport.top());
        } else {
            assert_eq!(page.center(), viewport.center());
        }
    }
}
