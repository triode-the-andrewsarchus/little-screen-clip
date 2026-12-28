//! Shared pan/zoom mapping for native diagram canvases.
mod overview;
use egui::{Pos2, Rect};
use little_clip_render::diagram::DrawingLayout;
const MIN_SCALE: f64 = 0.001;

#[derive(Default)]
pub(crate) struct Camera {
    pub fitted: bool,
    fitted_size: egui::Vec2,
    manual: bool,
    center: [f64; 2],
    pub(crate) scale: f64,
}

impl Camera {
    pub fn controls(&mut self, ui: &mut egui::Ui, palette: &little_clip_core::palette::AppPalette) {
        use clip_ui::ui_ext::{ZoomAction, zoom_control_bar};
        let scale = match zoom_control_bar(ui, self.zoom_percent().round() as u32, palette) {
            Some(ZoomAction::ZoomIn) => self.scale * 1.25,
            Some(ZoomAction::ZoomOut) => self.scale / 1.25,
            Some(ZoomAction::Fit) => {
                self.fitted = false;
                return;
            }
            None => return,
        };
        self.zoom_to(scale);
    }

    pub fn zoom_to(&mut self, scale: f64) {
        self.scale = scale.clamp(MIN_SCALE, 16.);
        self.manual = true;
    }

    /// Bring the selected object back into the visible canvas without
    /// zooming the user out of the surrounding diagram. Reports a pan so
    /// callers that manage their own fit mode can retain the new position.
    pub fn reveal(&mut self, bounds: Rect, rect: Rect) -> bool {
        let screen = self.screen_rect(bounds, rect);
        if rect.shrink(12.).contains_rect(screen) {
            return false;
        }
        let delta = rect.center() - screen.center();
        self.pan(delta);
        delta != egui::Vec2::ZERO
    }

    /// Auto-layout diagrams can change their extents on every edit. Follow the
    /// new paper size until the user pans or zooms, then respect their view.
    pub fn follow_layout(&mut self, layout: DrawingLayout, rect: Rect, fresh: bool) {
        if fresh && !self.manual {
            self.fit(layout, rect);
        } else {
            self.fit_if_ready(layout, rect, fresh);
        }
    }

    /// A freeform drawing keeps its mapping through edits. Refit when the
    /// canvas itself changes size, unless the user picked a view.
    pub fn needs_fit(&self, rect: Rect) -> bool {
        !self.fitted || (!self.manual && self.fitted_size != rect.size())
    }

    /// Keeps a pending Fit request until its current-source layout arrives.
    /// Stale frames retain the existing camera mapping during replacement.
    pub fn fit_if_ready(&mut self, layout: DrawingLayout, rect: Rect, fresh: bool) {
        if self.needs_fit(rect) && (fresh || self.scale < MIN_SCALE) {
            self.fit(layout, rect);
            // A first stale image still needs a finite display mapping. Its
            // temporary fit must not consume the pending current-source fit.
            self.fitted = fresh;
        }
    }
    pub fn zoom_percent(&self) -> f64 {
        self.scale * 100.0
    }
    pub fn fit(&mut self, layout: DrawingLayout, rect: Rect) {
        self.manual = false;
        self.fitted_size = rect.size();
        self.center = [
            layout.origin[0] + layout.size[0] / 2.0,
            layout.origin[1] + layout.size[1] / 2.0,
        ];
        self.scale = ((f64::from(rect.width()) / layout.size[0])
            .min(f64::from(rect.height()) / layout.size[1])
            * 0.92)
            .clamp(MIN_SCALE, 8.0);
        self.fitted = true;
    }
    pub fn screen(&self, point: [f64; 2], rect: Rect) -> Pos2 {
        rect.center()
            + egui::vec2(
                ((point[0] - self.center[0]) * self.scale) as f32,
                ((point[1] - self.center[1]) * self.scale) as f32,
            )
    }
    /// Maps worker-derived source bounds through the same camera as the artwork.
    pub fn screen_rect(&self, bounds: Rect, rect: Rect) -> Rect {
        Rect::from_two_pos(
            self.screen([f64::from(bounds.left()), f64::from(bounds.top())], rect),
            self.screen(
                [f64::from(bounds.right()), f64::from(bounds.bottom())],
                rect,
            ),
        )
    }
    pub fn world(&self, point: Pos2, rect: Rect) -> [f64; 2] {
        [
            self.center[0] + f64::from(point.x - rect.center().x) / self.scale,
            self.center[1] + f64::from(point.y - rect.center().y) / self.scale,
        ]
    }
    pub fn image_rect(&self, layout: DrawingLayout, rect: Rect) -> Rect {
        Rect::from_min_size(
            self.screen(layout.origin, rect),
            egui::vec2(
                (layout.size[0] * self.scale) as f32,
                (layout.size[1] * self.scale) as f32,
            ),
        )
    }
    pub fn pan(&mut self, delta: egui::Vec2) {
        self.manual |= delta != egui::Vec2::ZERO;
        self.center[0] -= f64::from(delta.x) / self.scale;
        self.center[1] -= f64::from(delta.y) / self.scale;
    }
    pub fn input(&mut self, ui: &egui::Ui, response: &egui::Response, rect: Rect) {
        if response.hovered() {
            let scroll = clip_ui::ui_ext::wheel_delta_including_start(ui.ctx()).y;
            if scroll != 0.0
                && let Some(pointer) = ui.input(|input| input.pointer.hover_pos())
            {
                let before = self.world(pointer, rect);
                self.zoom_to(self.scale * (f64::from(scroll) * 0.003).exp());
                let after = self.world(pointer, rect);
                self.center = [
                    self.center[0] + before[0] - after[0],
                    self.center[1] + before[1] - after[1],
                ];
            }
        }
        if response.dragged_by(egui::PointerButton::Middle) {
            self.pan(ui.input(|input| input.pointer.delta()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_first_wheel_delta_zooms_around_the_pointer() {
        let context = egui::Context::default();
        let point = egui::pos2(160., 195.);
        let bounds = Rect::from_min_size(Pos2::ZERO, egui::vec2(500., 350.));
        let mut camera = Camera {
            scale: 1.,
            ..Default::default()
        };
        let world = camera.world(point, bounds);
        let mut wheel = clip_ui::test_support::scroll(egui::vec2(0., -150.));
        if let egui::Event::MouseWheel { phase, .. } = &mut wheel {
            *phase = egui::TouchPhase::Start;
        }
        for events in [vec![egui::Event::PointerMoved(point)], vec![wheel]] {
            let input = egui::RawInput {
                screen_rect: Some(bounds),
                events,
                ..Default::default()
            };
            let _ = clip_ui::test_support::run_frame(&context, input, |ctx| {
                ctx.root_ui(|ui| {
                    let response = ui.interact(
                        bounds,
                        ui.scope_id().with("camera"),
                        egui::Sense::click_and_drag(),
                    );
                    camera.input(ui, &response, bounds);
                });
            });
        }
        assert!((camera.scale - (-0.45f64).exp()).abs() < 1e-10);
        assert!(camera.screen(world, bounds).distance(point) < 0.001);
    }

    #[test]
    fn changed_auto_layout_and_resized_viewports_follow_fit_until_navigated() {
        let viewport = Rect::from_min_size(Pos2::ZERO, egui::vec2(500., 300.));
        let mut camera = Camera::default();
        let mut paper = DrawingLayout {
            origin: [100., 0.],
            size: [100., 80.],
        };
        camera.follow_layout(paper, viewport, true);
        paper.size = [950., 820.];
        let narrow = viewport.shrink(50.);
        camera.follow_layout(paper, narrow, true);
        assert!(narrow.contains_rect(camera.image_rect(paper, narrow)));
        camera.pan(egui::vec2(80., 20.));
        let panned = camera.world(narrow.center(), narrow);
        paper.size = [200., 1300.];
        camera.follow_layout(paper, narrow, true);
        assert_eq!(panned, camera.world(narrow.center(), narrow));
        camera.fitted = false;
        camera.follow_layout(paper, narrow, false);
        assert_eq!(panned, camera.world(narrow.center(), narrow));
        camera.follow_layout(paper, narrow, true);
        assert!(narrow.contains_rect(camera.image_rect(paper, narrow)));
    }
    #[test]
    fn first_stale_image_has_a_finite_mapping_without_consuming_fit() {
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 400.0));
        let layout = DrawingLayout {
            origin: [1000.0, 500.0],
            size: [100.0, 80.0],
        };
        let mut camera = Camera::default();
        camera.fit_if_ready(layout, rect, false);
        assert!(!camera.fitted);
        assert!(rect.contains_rect(camera.image_rect(layout, rect)));
        assert!(
            camera
                .world(rect.center(), rect)
                .iter()
                .all(|value| value.is_finite())
        );
        camera.fit_if_ready(layout, rect, true);
        assert!(camera.fitted);
    }

    #[test]
    fn pending_fit_retains_stale_mapping_and_consumes_only_one_fresh_layout() {
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 400.0));
        let old = DrawingLayout {
            origin: [1000.0, 500.0],
            size: [100.0, 80.0],
        };
        let next = DrawingLayout {
            origin: [0.0; 2],
            size: [700.0, 200.0],
        };
        let mut camera = Camera::default();
        camera.fit(old, rect);
        let mapping = camera.image_rect(old, rect);
        camera.fitted = false;
        for stale in [old, next] {
            camera.fit_if_ready(stale, rect, false);
            assert!(!camera.fitted);
            assert_eq!(camera.image_rect(old, rect), mapping);
        }
        camera.fit_if_ready(next, rect, true);
        assert!(camera.fitted);
        assert!(rect.contains_rect(camera.image_rect(next, rect)));
        let mapping = camera.image_rect(next, rect);
        camera.fit_if_ready(old, rect, true);
        assert_eq!(camera.image_rect(next, rect), mapping);
    }

    #[test]
    fn resized_paper_refits_on_fresh_pixels_and_respects_manual_navigation() {
        let wide = Rect::from_min_size(Pos2::ZERO, egui::vec2(780., 430.));
        let narrow = Rect::from_min_size(egui::pos2(42., 17.), egui::vec2(348., 190.));
        let paper = DrawingLayout {
            origin: [-80., 30.],
            size: [500., 240.],
        };
        let mut camera = Camera::default();
        camera.fit(paper, wide);
        let zoom = camera.scale;
        camera.fit_if_ready(paper, narrow, false);
        assert_eq!(camera.scale, zoom);
        camera.fit_if_ready(paper, narrow, true);
        assert!(narrow.contains_rect(camera.image_rect(paper, narrow)));
        camera.fit_if_ready(paper, wide, true);
        assert_eq!(camera.scale, zoom);
        camera.pan(egui::vec2(40., 10.));
        let center = camera.center;
        camera.fit_if_ready(paper, narrow, true);
        assert_eq!((camera.scale, camera.center), (zoom, center));
        camera.fit(paper, narrow);
        camera.zoom_to(1.);
        camera.fit_if_ready(paper, wide, true);
        assert_eq!(camera.zoom_percent(), 100.);
    }

    #[test]
    fn fit_keeps_a_large_native_diagram_inside_the_viewport() {
        let rect = Rect::from_min_size(egui::pos2(20.0, 30.0), egui::vec2(800.0, 400.0));
        let layout = DrawingLayout {
            origin: [0.0; 2],
            size: [16384.0; 2],
        };
        let mut camera = Camera::default();
        camera.fit(layout, rect);
        let image = camera.image_rect(layout, rect);
        assert!(rect.contains_rect(image));
        assert!(image.height() >= rect.height() * 0.9);
        assert!(camera.scale < 0.1);
    }
}
