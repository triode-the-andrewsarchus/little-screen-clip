//! Pointer navigation shared by the engineering plots and canvases.

use egui::{Context, PointerButton, Pos2, Rect, Response, Vec2};
use std::ops::Range;

#[derive(Clone, Copy)]
pub(super) enum Wheel {
    Observe,
    Vertical,
    LinkedVertical,
    LinkedBothAxes,
}

pub(super) fn hover_wheel(
    ctx: &Context,
    rect: Rect,
    response: &Response,
    policy: Wheel,
) -> Option<(Pos2, Vec2)> {
    let pointer = response.hover_pos().filter(|point| rect.contains(*point))?;
    let scroll = ctx.input_mut(|input| {
        take_wheel(
            policy,
            input.modifiers.shift,
            &mut input.smooth_scroll_delta,
        )
    });
    Some((pointer, scroll))
}

fn take_wheel(policy: Wheel, shift: bool, delta: &mut Vec2) -> Vec2 {
    match (policy, shift) {
        (Wheel::Observe, _) => *delta,
        (Wheel::LinkedVertical | Wheel::LinkedBothAxes, true) => Vec2::ZERO,
        (Wheel::LinkedBothAxes, false) => std::mem::take(delta),
        _ => Vec2::new(0.0, std::mem::take(&mut delta.y)),
    }
}

pub(super) fn motion(delta: f32, pixels: f32, span_width: f64) -> f64 {
    -f64::from(delta / pixels.max(1.0)) * span_width
}

pub(super) fn time_wheel_scale(scroll: f32) -> f64 {
    f64::from((-scroll * 0.012).exp()).clamp(0.1, 10.0)
}

pub(super) fn fit_span(domain: &Range<f64>, requested: Range<f64>, minimum: f64) -> Range<f64> {
    if !requested.start.is_finite() || !requested.end.is_finite() {
        return domain.clone();
    }
    let width = bounded_width(domain, requested.end - requested.start, minimum);
    place_span(domain, requested.start, width)
}

pub(super) fn zoom_span(
    span: &Range<f64>,
    domain: &Range<f64>,
    minimum: f64,
    anchor: f64,
    scale: f64,
    motion: f64,
) -> Range<f64> {
    let old = span.end - span.start;
    if old <= 0.0 {
        return domain.clone();
    }
    let width = bounded_width(domain, old * scale, minimum);
    let left = anchor - (anchor - span.start) * (width / old) + motion;
    place_span(domain, left, width)
}

fn bounded_width(domain: &Range<f64>, width: f64, minimum: f64) -> f64 {
    let extent = domain.end - domain.start;
    width.clamp(minimum.min(extent), extent)
}

fn place_span(domain: &Range<f64>, left: f64, width: f64) -> Range<f64> {
    let start = left.clamp(domain.start, (domain.end - width).max(domain.start));
    start..(start + width).min(domain.end)
}

#[derive(Clone, Copy)]
pub(super) enum TickOffset {
    Nearest,
    Truncated,
}

/// Convert only widths and offsets to floats, keeping absolute timestamps exact.
pub(super) fn zoom_ticks(
    domain: &Range<i128>,
    old_width: i128,
    min_width: i128,
    anchor: i128,
    fraction: f64,
    scale: f64,
    rounding: TickOffset,
) -> Range<i128> {
    let extent = domain.end - domain.start;
    let width = ((old_width as f64 * scale).round() as i128).clamp(min_width.min(extent), extent);
    let offset = width as f64 * fraction;
    let offset = match rounding {
        TickOffset::Nearest => offset.round(),
        TickOffset::Truncated => offset,
    };
    let start = (anchor.saturating_sub(offset as i128)).clamp(domain.start, domain.end - width);
    start..start + width
}

pub(super) fn brush<T: Copy>(
    ctx: &Context,
    response: &Response,
    anchor: &mut Option<T>,
    at: impl Fn(Pos2) -> T,
) -> Option<(T, T, bool)> {
    let primary = PointerButton::Primary;
    let stopped = response.drag_stopped_by(primary);
    let pointer = response.interact_pointer_pos().or_else(|| {
        if stopped {
            ctx.input(|input| input.pointer.latest_pos())
        } else {
            None
        }
    });
    if response.drag_started_by(primary) {
        *anchor = ctx
            .input(|input| input.pointer.press_origin())
            .or(pointer)
            .map(&at);
    }
    let start = if stopped {
        anchor.take()
    } else if response.dragged_by(primary) {
        *anchor
    } else {
        None
    };
    Some((start?, at(pointer?), stopped))
}

/// Affine camera with a fixed screen origin or a fixed world origin.
#[derive(Clone, Copy)]
pub(super) struct CanvasTransform {
    pub world: Pos2,
    pub screen: Pos2,
    pub scale: f32,
}

impl CanvasTransform {
    pub fn point(self, world: Pos2) -> Pos2 {
        self.screen + (world - self.world) * self.scale
    }

    pub fn pan_world(self, delta: Vec2) -> Pos2 {
        self.world - delta / self.scale
    }

    pub fn zoom_screen(self, pointer: Pos2, scale: f32) -> Pos2 {
        self.screen + self.zoom_shift(pointer, scale)
    }

    pub fn zoom_world(self, pointer: Pos2, scale: f32) -> Pos2 {
        self.world - self.zoom_shift(pointer, scale) / scale
    }

    fn zoom_shift(self, pointer: Pos2, scale: f32) -> Vec2 {
        (self.screen - pointer) * (scale / self.scale - 1.0)
    }
}

#[derive(Default)]
pub(super) struct Plane {
    pub(super) factor: Option<f32>,
    pan: Vec2,
}
impl Plane {
    pub fn region(&mut self, ui: &mut egui::Ui, size: Vec2) -> (Rect, Rect) {
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(Vec2::splat(1.)),
            egui::Sense::click_and_drag(),
        );
        let size = size.max(Vec2::splat(1.));
        if response.double_clicked() {
            *self = Self::default()
        }
        if response.dragged() {
            self.pan += response.drag_delta();
        }
        let mut factor = self.factor.unwrap_or(1.);
        if let Some((at, wheel)) = hover_wheel(ui.ctx(), rect, &response, Wheel::Vertical) {
            let next = (factor * (wheel.y * 0.005).exp()).clamp(0.2, 24.);
            self.pan += (at - rect.center() - self.pan) * (1. - next / factor);
            factor = next;
            self.factor = Some(next);
        }
        let fit = (rect.size() / size).min_elem();
        (
            rect,
            Rect::from_center_size(rect.center() + self.pan, size * (fit * factor)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    #[test]
    fn linked_wheel_leaves_shift_scroll_and_unclaimed_axes_available() {
        let delta = vec2(3.0, 12.0);
        for policy in [Wheel::LinkedVertical, Wheel::LinkedBothAxes] {
            let mut remaining = delta;
            assert_eq!(take_wheel(policy, true, &mut remaining), Vec2::ZERO);
            assert_eq!(remaining, delta);
        }
        let mut remaining = delta;
        assert_eq!(
            take_wheel(Wheel::LinkedVertical, false, &mut remaining),
            vec2(0.0, 12.0)
        );
        assert_eq!(remaining, vec2(3.0, 0.0));
        assert_eq!(
            take_wheel(Wheel::LinkedBothAxes, false, &mut remaining),
            vec2(3.0, 0.0)
        );
        assert_eq!(remaining, Vec2::ZERO);
    }

    #[test]
    fn bounded_zoom_holds_the_anchor_even_at_minimum_width() {
        let span = 10.0..14.0;
        let zoomed = zoom_span(&span, &(0.0..30.0), 2.0, 11.0, 0.01, 0.0);
        assert_eq!(zoomed, 10.5..12.5);
        assert_eq!(
            zoom_span(&zoomed, &(0.0..30.0), 2.0, 11.0, 0.01, 0.0),
            zoomed
        );
    }

    #[test]
    fn tick_zoom_preserves_large_absolute_origins() {
        let base = 1_i128 << 100;
        assert_eq!(
            zoom_ticks(
                &(base..base + 100),
                100,
                2,
                base + 25,
                0.25,
                0.5,
                TickOffset::Nearest
            ),
            base + 12..base + 62
        );
    }

    #[test]
    fn both_camera_representations_keep_the_pointer_fixed() {
        let camera = CanvasTransform {
            world: pos2(20.0, 10.0),
            screen: pos2(200.0, 150.0),
            scale: 2.0,
        };
        let world = pos2(24.0, 18.0);
        let pointer = camera.point(world);
        let scale = 4.0;
        let world_zoom = CanvasTransform {
            scale,
            world: camera.zoom_world(pointer, scale),
            ..camera
        };
        let screen_zoom = CanvasTransform {
            scale,
            screen: camera.zoom_screen(pointer, scale),
            ..camera
        };
        assert_eq!(world_zoom.point(world), pointer);
        assert_eq!(screen_zoom.point(world), pointer);
        let panned = CanvasTransform {
            world: camera.pan_world(vec2(6.0, 8.0)),
            ..camera
        };
        assert_eq!(panned.point(world), pointer + vec2(6.0, 8.0));
    }
}
