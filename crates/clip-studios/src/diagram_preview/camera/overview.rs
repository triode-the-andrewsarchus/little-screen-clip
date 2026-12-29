//! Shared overview for scrolled boards and native artwork. World positions
//! stay in f64 even on a diagram far from the origin. Only the small map's
//! local coordinates are converted to egui points.
use super::{Camera, DrawingLayout, Pos2, Rect};
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, Painter, PointerButton, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use little_clip_core::palette::AppPalette;

const PRIMARY: PointerButton = PointerButton::Primary;

pub(crate) struct Overview {
    region: Rect,
    panel: Rect,
    layout: DrawingLayout,
    pub captured: bool,
}

impl Camera {
    /// Register this above the canvas before using the camera to paint. A
    /// pointer release can carry the last motion as well as the click.
    pub(crate) fn overview(
        &mut self,
        ui: &egui::Ui,
        viewport: Rect,
        layout: DrawingLayout,
    ) -> Option<Overview> {
        let id = ui.scope_id().with("canvas_navigator");
        let captured = |hit: &egui::Response| {
            hit.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_down())
                || hit.clicked_by(PRIMARY)
                || hit.drag_stopped_by(PRIMARY)
        };
        // Centering a small, offscreen drawing can bring it entirely
        // into view on press. Keep the map until that gesture ends.
        let fits = viewport
            .expand(1.)
            .contains_rect(self.image_rect(layout, viewport));
        if viewport.width() < 360.
            || viewport.height() < 160.
            || (fits && !ui.ctx().read_response(id).as_ref().is_some_and(captured))
        {
            return None;
        }
        let mut overview = Overview::new(viewport, layout)?;
        let hit = ui
            .interact(overview.panel, id, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Crosshair)
            .on_hover_text("Click or drag to center this part of the drawing");
        overview.captured = captured(&hit);
        if overview.captured
            && let Some(pointer) = clip_ui::ui_ext::drag_position(ui, &hit)
        {
            self.center = overview.world(pointer);
            self.manual = true;
        }
        Some(overview)
    }
}

impl Overview {
    fn new(viewport: Rect, layout: DrawingLayout) -> Option<Self> {
        let [w, h] = layout.size.map(|x| x as f32);
        if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
            return None;
        }
        let limit = (viewport.size() * 0.28).min(vec2(164., 102.));
        let size = vec2(w, h) * (limit.x / w).min(limit.y / h);
        let outer = size.max(vec2(50., 30.)) + Vec2::splat(10.);
        let panel = Rect::from_min_size(viewport.max - outer - Vec2::splat(9.), outer);
        Some(Self {
            region: Rect::from_center_size(panel.center(), size),
            panel,
            layout,
            captured: false,
        })
    }

    fn world(&self, point: Pos2) -> [f64; 2] {
        let fraction = (self.region.clamp(point) - self.region.min) / self.region.size();
        [0, 1].map(|k| self.layout.origin[k] + self.layout.size[k] * f64::from(fraction[k]))
    }

    fn visible(&self, camera: &Camera, r: Rect) -> Rect {
        let project = |point| {
            let world = camera.world(point, r);
            let t =
                [0, 1].map(|k| ((world[k] - self.layout.origin[k]) / self.layout.size[k]) as f32);
            self.region.clamp(self.region.lerp_inside(t))
        };
        let shown = Rect::from_two_pos(project(r.min), project(r.max));
        // A deeply zoomed viewport remains visible as a small marker.
        let size = shown.size().max(Vec2::splat(5.)).min(self.region.size());
        let lo = self.region.min + size * 0.5;
        let hi = (self.region.max - size * 0.5).max(lo);
        let center = shown.center().clamp(lo, hi);
        Rect::from_center_size(center, size)
    }

    pub(crate) fn paint(
        &self,
        paint: &Painter,
        camera: &Camera,
        viewport: Rect,
        colors: &WorkbenchColors,
        draw: impl FnOnce(&Painter, Rect),
    ) {
        paint.rect(
            self.panel,
            5.,
            colors.panel,
            Stroke::new(1., colors.border),
            StrokeKind::Inside,
        );
        let inner = paint.with_clip_rect(self.region);
        draw(&inner, self.region);
        let visible = self.visible(camera, viewport);
        let r = self.region;
        for area in [
            Rect::from_min_max(r.min, pos2(r.right(), visible.top())),
            Rect::from_min_max(pos2(r.left(), visible.bottom()), r.max),
            Rect::from_min_max(pos2(r.left(), visible.top()), visible.left_bottom()),
            Rect::from_min_max(visible.right_top(), pos2(r.right(), visible.bottom())),
        ] {
            if area.is_positive() {
                inner.rect_filled(area, 0., Color32::from_black_alpha(64));
            }
        }
        paint.rect_stroke(
            visible.expand(1.),
            1.,
            (1., colors.panel),
            StrokeKind::Outside,
        );
        paint.rect_stroke(visible, 1., (1.8, colors.accent), StrokeKind::Middle);
    }

    pub(crate) fn artwork(
        &self,
        paint: &Painter,
        camera: &Camera,
        viewport: Rect,
        palette: &AppPalette,
        texture: egui::TextureId,
    ) {
        let colors = WorkbenchColors::from_palette(palette);
        self.paint(paint, camera, viewport, &colors, |inner, r| {
            inner.rect_filled(r, 0., Color32::WHITE);
            inner.image(
                texture,
                r,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER: DrawingLayout = DrawingLayout {
        origin: [1_000_000_000., -1_000_000_000.],
        size: [400., 200.],
    };

    #[test]
    fn a_small_overview_preserves_coordinates_at_large_offsets_and_caps_extreme_pans() {
        let r = Rect::from_min_size(pos2(50., 70.), vec2(730., 480.));
        let map = Overview::new(r, PAPER).unwrap();
        let point = map.region.lerp_inside(vec2(0.75, 0.5));
        let focus = map.world(point);
        assert_eq!(focus, [1_000_000_300., -999_999_900.]);
        assert_eq!(map.world(Pos2::ZERO), PAPER.origin);
        let mut camera = Camera {
            center: focus,
            scale: 8.,
            ..Default::default()
        };
        assert!(map.visible(&camera, r).center().distance(point) < 0.001);
        camera.pan(vec2(12000., -6000.));
        let edge = map.visible(&camera, r);
        assert!(map.region.contains_rect(edge));
        assert_eq!(edge.size(), Vec2::splat(5.));
        let tall = Overview::new(
            r,
            DrawingLayout {
                origin: [0.; 2],
                size: [1., 16000.],
            },
        )
        .unwrap();
        assert!(tall.visible(&camera, r).is_positive());
    }

    #[test]
    fn clicking_and_releasing_after_a_drag_target_the_original_paper_in_one_frame() {
        use egui::{Event, PointerButton};
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let mut camera = Camera::default();
        camera.fit(PAPER, rect);
        let step = |events: Vec<Event>, camera: &mut Camera| {
            let mut map = None;
            let input = egui::RawInput {
                events,
                screen_rect: Some(rect),
                ..Default::default()
            };
            let _ = clip_ui::test_support::run_frame(&ctx, input, |ctx| {
                ctx.root_ui(|ui| {
                    let _ = ui.interact(rect, ui.scope_id().with("paper"), Sense::click_and_drag());
                    map = camera.overview(ui, rect, PAPER);
                });
            });
            map
        };
        assert!(step(vec![], &mut camera).is_none());
        camera.scale = 8.;
        let map = step(vec![], &mut camera).unwrap();
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let a = map.region.lerp_inside(vec2(0.25, 0.25));
        let b = map.region.lerp_inside(vec2(0.75, 0.75));
        step(vec![Event::PointerMoved(a)], &mut camera);
        let click = step(vec![press(a, true), press(a, false)], &mut camera).unwrap();
        assert!(click.captured);
        assert_eq!(camera.world(rect.center(), rect), map.world(a));
        step(vec![press(a, true)], &mut camera);
        step(vec![Event::PointerMoved(map.region.center())], &mut camera);
        let end = step(
            vec![press(b, false), Event::PointerMoved(Pos2::ZERO)],
            &mut camera,
        )
        .unwrap();
        assert!(end.captured);
        assert_eq!(camera.world(rect.center(), rect), map.world(b));
        assert_eq!(camera.scale, 8.);

        camera.scale = 1.;
        camera.pan(vec2(950., 0.));
        let map = step(vec![], &mut camera).unwrap();
        let middle = map.region.center();
        step(vec![Event::PointerMoved(middle)], &mut camera);
        step(vec![press(middle, true)], &mut camera);
        assert!(rect.contains_rect(camera.image_rect(PAPER, rect)));
        assert!(
            step(vec![Event::PointerMoved(a)], &mut camera)
                .unwrap()
                .captured
        );
        assert!(step(vec![press(b, false)], &mut camera).unwrap().captured);
        assert_eq!(camera.world(rect.center(), rect), map.world(b));
        assert!(step(vec![], &mut camera).is_none());
    }
}
