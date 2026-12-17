//! Cursor-anchored image navigation shared by photos and editable surfaces.
use egui::{Color32, Rect, Sense, Ui, Vec2, pos2, vec2};

enum Drag {
    Pan,
    Wipe,
    Edit,
}

pub(super) struct Viewport {
    pub(super) zoom: f32,
    center: Vec2,
    split: f32,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            zoom: 1.,
            center: Vec2::splat(0.5),
            split: 0.5,
        }
    }
}
impl Viewport {
    pub(super) fn fit(&mut self) {
        self.zoom = 1.;
        self.center = Vec2::splat(0.5);
    }
    pub(super) fn navigate(
        &mut self,
        ui: &mut Ui,
        outer: Rect,
        response: &egui::Response,
        source: Vec2,
        split: bool,
    ) -> (Rect, Rect) {
        let action = if split { Drag::Wipe } else { Drag::Pan };
        self.interact(ui, outer, response, source, action)
    }

    /// Keep primary clicks and drags available for manipulating objects.
    pub(super) fn edit(
        &mut self,
        ui: &mut Ui,
        outer: Rect,
        response: &egui::Response,
        source: Vec2,
    ) -> Rect {
        self.interact(ui, outer, response, source, Drag::Edit).0
    }

    fn interact(
        &mut self,
        ui: &mut Ui,
        outer: Rect,
        response: &egui::Response,
        source: Vec2,
        action: Drag,
    ) -> (Rect, Rect) {
        if !outer.is_positive()
            || !outer.is_finite()
            || !source.is_finite()
            || source.min_elem() <= 0.
        {
            let empty = Rect::from_min_size(egui::Pos2::ZERO, Vec2::ZERO);
            return (empty, empty);
        }
        let size = source * (outer.size() / source).min_elem();
        if response.hovered()
            && let Some(pointer) = response.hover_pos()
        {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            let next = (self.zoom * (scroll * 0.006).exp()).clamp(1., 64.);
            self.center += (pointer - outer.center()) / size * (1. / self.zoom - 1. / next);
            self.zoom = next;
        }
        let scaled = size * self.zoom;
        let image = |c: Vec2| Rect::from_min_size(outer.center() - c * scaled, scaled);
        let old = image(self.center);
        let divider = egui::lerp(old.intersect(outer).x_range(), self.split);
        let handle =
            Rect::from_center_size(pos2(divider, outer.center().y), vec2(22., outer.height()));
        let dragging = if matches!(action, Drag::Wipe) {
            let grab = ui
                .interact(handle, ui.scope_id().with("divider"), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if grab.dragged()
                && old.intersect(outer).width() > 0.
                && let Some(pos) = grab.interact_pointer_pos()
            {
                self.split = egui::remap_clamp(pos.x, old.intersect(outer).x_range(), 0.0..=1.0);
            }
            grab.dragged()
        } else {
            false
        };
        let (pan, reset) = match action {
            Drag::Edit => (
                response.dragged_by(egui::PointerButton::Middle),
                response.double_clicked_by(egui::PointerButton::Middle),
            ),
            _ => (response.dragged() && !dragging, response.double_clicked()),
        };
        if pan {
            self.center -= response.drag_delta() / scaled;
        }
        if reset {
            self.fit();
        }
        let edge = (outer.size() * 0.5 / scaled).min(Vec2::splat(0.5));
        self.center = self.center.clamp(edge, Vec2::splat(1.) - edge);
        let image = image(self.center);
        let x = egui::lerp(image.intersect(outer).x_range(), self.split);
        (
            image,
            Rect::from_center_size(pos2(x, outer.center().y), handle.size()),
        )
    }
}

pub(super) fn draw_divider(p: &egui::Painter, outer: Rect, handle: Rect) {
    let divider = handle.center().x;

    let line = [pos2(divider, outer.top()), pos2(divider, outer.bottom())];
    p.line_segment(line, (3., Color32::BLACK));
    p.line_segment(line, (1., Color32::WHITE));
    p.circle_filled(handle.center(), 10., Color32::WHITE);
    p.text(
        handle.center(),
        egui::Align2::CENTER_CENTER,
        "↔",
        egui::FontId::proportional(16.),
        Color32::BLACK,
    );
}

pub(super) fn blink_requested(ui: &Ui) -> bool {
    !ui.ctx().text_edit_focused()
        && !egui::Popup::is_any_open(ui.ctx())
        && ui.input(|i| i.focused && i.key_down(egui::Key::Space))
}
