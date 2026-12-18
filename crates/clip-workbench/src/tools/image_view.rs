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
    native: bool,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            zoom: 1.,
            center: Vec2::splat(0.5),
            split: 0.5,
            native: false,
        }
    }
}
impl Viewport {
    pub(super) fn fit(&mut self) {
        self.native = false;
        self.zoom = 1.;
        self.center = Vec2::splat(0.5);
    }
    /// Keep source samples locked to physical pixels even when the fit
    /// scale changes with the panel dimensions or display scale factor.
    pub(super) fn native_pixels(&mut self, fit_scale: f32, pixels_per_point: f32) {
        self.native = true;
        self.zoom = 1. / (fit_scale * pixels_per_point).max(1e-6);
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
        let fit = (outer.size() / source).min_elem();
        let size = source * fit;
        let ppp = ui.ctx().pixels_per_point();
        if self.native {
            self.native_pixels(fit, ppp);
        }
        if response.hovered()
            && let Some(pointer) = response.hover_pos()
        {
            let scroll = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.y));
            if scroll != 0. {
                self.native = false;
                let next = (self.zoom * (scroll * 0.006).exp())
                    .clamp(self.zoom.min(1.), self.zoom.max(64.));
                self.center += (pointer - outer.center()) / size * (1. / self.zoom - 1. / next);
                self.zoom = next;
            }
        }
        let scaled = size * self.zoom;
        let native = self.native;
        let image = |c: Vec2| {
            let corner = outer.center() - c * scaled;
            let origin = if native {
                pos2(
                    (corner.x * ppp).round() / ppp,
                    (corner.y * ppp).round() / ppp,
                )
            } else {
                corner
            };
            Rect::from_min_size(origin, scaled)
        };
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

#[test]
fn native_pixels_stay_one_to_one_for_small_sources_and_panel_resizes() {
    use egui_kittest::Harness;
    let mut view = Viewport::default();
    view.native_pixels(2., 1.);
    let mut harness = Harness::builder()
        .with_size(vec2(560., 420.))
        .build_ui_state(
            |ui, (view, drawn): &mut (Viewport, Rect)| {
                let (area, resp) =
                    ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
                *drawn = view.navigate(ui, area, &resp, vec2(169., 98.), false).0;
            },
            (view, Rect::NOTHING),
        );
    for size in [vec2(560., 420.), vec2(126., 85.), vec2(415., 242.)] {
        harness.set_size(size);
        harness.run_steps(2);
        let rect = harness.state().1;
        assert!((rect.width() - 169.).abs() < 1e-4);
        assert!((rect.height() - 98.).abs() < 1e-4);
        assert_eq!(rect.left().fract(), 0.);
        assert_eq!(rect.top().fract(), 0.);
    }
    harness.state_mut().0.fit();
    harness.run_steps(2);
    assert!(harness.state().1.width() > 169.);
}
