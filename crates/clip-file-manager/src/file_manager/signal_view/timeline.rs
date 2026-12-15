use egui::{PointerButton, Rect, Response};
use little_clip_core::engineering::analysis::Clock;
use std::ops::Range;

use crate::file_manager::{
    navigation::{self, Wheel},
    scope_view::plot,
};

pub(in crate::file_manager) struct Link {
    pub domain: Range<f64>,
    pub clock: Clock,
    pub probe: Option<f64>,
    pub reference: Option<f64>,
    pub landmark: Option<LandmarkMarker>,
    pub shared: Option<Range<f64>>,
    pub evidence: Vec<super::evidence::Marker>,
    pub reveal_input: Option<usize>,
    pub visiting_input: Option<usize>,
    pub share_selection: bool,
}

#[derive(Default)]
pub(in crate::file_manager) struct Interaction {
    pub probe: Option<f64>,
    pub share: Option<Range<f64>>,
    pub derive_predicate: bool,
}

#[derive(Clone, Copy)]
pub(in crate::file_manager) struct LandmarkMarker {
    pub time: f64,
    pub reference: bool,
}

impl Link {
    pub fn clock(link: Option<&Self>) -> Clock {
        link.map(|link| link.clock).unwrap_or_default()
    }

    pub fn share_button(
        link: Option<&Self>,
        ui: &mut egui::Ui,
        selection: Option<&Range<f64>>,
    ) -> Option<Range<f64>> {
        link.filter(|link| link.share_selection)?;
        let share = ui
            .add_enabled(selection.is_some(), egui::Button::new("Share range"))
            .on_hover_text("Compare this interval across recordings")
            .on_disabled_hover_text("Drag across the trace to select a time range");
        if share.clicked() {
            selection.cloned()
        } else {
            None
        }
    }

    pub fn reveal_trace(link: Option<&Self>, ui: &egui::Ui, rect: Rect, channel: usize) {
        if link.and_then(|link| link.reveal_input) == Some(channel) {
            ui.scroll_to_rect(rect, Some(egui::Align::Center));
        }
    }

    pub fn paint_trace_evidence(
        link: Option<&Self>,
        painter: &egui::Painter,
        rect: Rect,
        span: &Range<f64>,
        channel: usize,
    ) {
        for marker in link
            .into_iter()
            .flat_map(|link| &link.evidence)
            .filter(|marker| marker.channel == channel)
        {
            marker.paint(painter, rect, span);
        }
    }

    pub fn paint_markers(&self, painter: &egui::Painter, rect: Rect, span: &Range<f64>) {
        paint_shared(painter, rect, span, self.shared.as_ref());
        if let Some(landmark) = self.landmark.filter(|mark| span.contains(&mark.time)) {
            let (label, color) = if landmark.reference {
                ("Reference landmark", egui::Color32::from_rgb(85, 181, 235))
            } else {
                ("Target landmark", egui::Color32::from_rgb(229, 173, 90))
            };
            paint_marker(painter, rect, span, landmark.time, label, color);
        }
        if self
            .landmark
            .is_none_or(|mark| Some(mark.time) != self.reference)
        {
            paint_reference(painter, rect, span, self.reference);
        }
    }
}

pub(super) fn shared_color(visuals: &egui::Visuals) -> egui::Color32 {
    if visuals.dark_mode {
        egui::Color32::from_rgb(196, 158, 237)
    } else {
        egui::Color32::from_rgb(107, 53, 155)
    }
}

pub(super) fn paint_shared(
    painter: &egui::Painter,
    rect: Rect,
    visible: &Range<f64>,
    shared: Option<&Range<f64>>,
) {
    let Some(shared) = shared else { return };
    let first = shared.start.max(visible.start);
    let last = shared.end.min(visible.end);
    if first >= last {
        return;
    }
    let color = shared_color(&painter.ctx().global_style().visuals);
    let left = plot::x_at(rect, visible, first);
    let right = plot::x_at(rect, visible, last);
    painter.hline(
        left..=right,
        rect.top() + 1.0,
        egui::Stroke::new(2.5, color),
    );
    for time in [shared.start, shared.end] {
        if visible.start <= time && time <= visible.end {
            painter.vline(
                plot::x_at(rect, visible, time),
                rect.y_range(),
                egui::Stroke::new(1.2, color.gamma_multiply(0.70)),
            );
        }
    }
}

pub(in crate::file_manager) fn paint_reference(
    painter: &egui::Painter,
    rect: Rect,
    span: &Range<f64>,
    reference: Option<f64>,
) {
    if let Some(time) = reference.filter(|time| span.contains(time)) {
        let color = egui::Color32::from_rgb(222, 175, 247);
        paint_marker(painter, rect, span, time, "Reference", color);
    }
}

fn paint_marker(
    painter: &egui::Painter,
    rect: Rect,
    span: &Range<f64>,
    time: f64,
    label: &str,
    color: egui::Color32,
) {
    let color =
        clip_ui::ui_ext::trace_ink(painter.ctx().global_style().visuals.extreme_bg_color, color);
    let x = plot::x_at(rect, span, time);

    painter.vline(x, rect.y_range(), egui::Stroke::new(1.3, color));
    let (label_x, align) = if x > rect.left() + rect.width() * 0.66 {
        (x - 4.0, egui::Align2::RIGHT_TOP)
    } else {
        (x + 4.0, egui::Align2::LEFT_TOP)
    };
    painter.text(
        egui::pos2(label_x, rect.top() + 3.0),
        align,
        label,
        egui::FontId::monospace(11.0),
        color,
    );
}

pub(in crate::file_manager) fn fit(
    domain: &Range<f64>,
    requested: Range<f64>,
    interval: f64,
) -> Range<f64> {
    navigation::fit_span(domain, requested, interval * 4.0)
}

pub(in crate::file_manager) fn navigate(
    rect: Rect,
    response: &Response,
    span: &Range<f64>,
    domain: &Range<f64>,
    interval: f64,
    linked: bool,
) -> Option<Range<f64>> {
    let ctx = &response.ctx;
    let policy = if linked {
        Wheel::LinkedBothAxes
    } else {
        Wheel::Observe
    };
    // Leave Shift+wheel available to scroll the stack of linked source lanes.
    let (pointer, scroll) = navigation::hover_wheel(ctx, rect, response, policy)?;
    let drag = if response.dragged_by(PointerButton::Middle) {
        ctx.input(|input| input.pointer.delta().x)
    } else {
        0.0
    };
    let motion = navigation::motion(scroll.x + drag, rect.width(), span.end - span.start);
    (scroll.y != 0.0 || motion != 0.0).then(|| {
        navigation::zoom_span(
            span,
            domain,
            interval * 4.0,
            plot::at(rect, span, pointer.x),
            navigation::time_wheel_scale(scroll.y),
            motion,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_trigger_time_shifts_to_workspace_and_back() {
        let native = -0.125..0.375;
        let clock = Clock::offset(0.5);
        let aligned = clock.workspace_range(&native);
        assert_eq!(aligned, 0.375..0.875);
        assert_eq!(clock.native_range(&aligned), native);
    }

    #[test]
    fn zooming_near_the_late_edge_retains_the_requested_width() {
        assert_eq!(fit(&(0.0..4.0), 3.5..4.5, 0.125), 3.0..4.0);
    }
}
