//! Timed chart controls live only in the diagram editor. Passive previews
//! never advance. Each step uses the same cancellation and publication
//! path as an ordinary render, with at most one job outstanding.
use super::Preview;
use clip_ui::{buttons::ButtonRole, icons::Icon};
use little_clip_core::palette::AppPalette;
use little_clip_render::diagram::ChartFrame;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Playback {
    pub(super) requested: Option<ChartFrame>,
    next: Option<Instant>,
}

impl Playback {
    fn play(&mut self, now: Instant, current: ChartFrame) {
        self.next = Some(now);
        if current.index == ChartFrame::MAX_INDEX {
            self.seek(current, 0);
        }
    }

    fn seek(&mut self, current: ChartFrame, index: u8) {
        self.requested = Some(ChartFrame { index, ..current });
    }

    fn advance(&mut self, now: Instant, current: ChartFrame) -> Option<Duration> {
        let due = self.next?;
        if current.index == ChartFrame::MAX_INDEX && self.requested.is_none() {
            self.next = None;
            return None;
        }
        if now >= due && self.requested.is_none() {
            self.seek(current, current.index + 1);
        }
        if self.requested.is_some() {
            self.next = Some(now + Duration::from_millis(u64::from(current.interval_ms)));
        }
        self.next.map(|t| t.saturating_duration_since(now))
    }

    fn controls(
        &mut self,
        ui: &mut egui::Ui,
        palette: &AppPalette,
        frame: ChartFrame,
        now: Instant,
    ) {
        let button = |icon, name| {
            ButtonRole::Secondary
                .button_with_icon(Some(icon), name, palette)
                .compact()
        };
        let toggle = match self.next {
            Some(_) => button(Icon::Pause, "Pause"),
            None if frame.index == ChartFrame::MAX_INDEX => button(Icon::RotateCcw, "Replay"),
            None => button(Icon::Play, "Play"),
        };
        let playing = self.next.is_some();
        let idle = self.requested.is_none();
        let help = if playing {
            "Pause on this frame"
        } else {
            "Play up to 60 timer steps"
        };
        if ui
            .add_enabled(playing || idle, toggle)
            .on_hover_text(help)
            .clicked()
        {
            if playing {
                self.next = None;
            } else {
                self.play(now, frame);
            }
        }
        if ui
            .add_enabled(
                idle && frame.index < ChartFrame::MAX_INDEX,
                button(Icon::ArrowRight, "Step"),
            )
            .on_hover_text("Advance one chart timer interval")
            .clicked()
        {
            self.next = None;
            self.seek(frame, frame.index + 1);
        }
        if ui
            .add_enabled(idle && frame.index > 0, button(Icon::RotateCcw, "Reset"))
            .on_hover_text("Return to the first frame")
            .clicked()
        {
            self.next = None;
            self.seek(frame, 0);
        }
        let elapsed = f64::from(frame.interval_ms) * f64::from(frame.index) / 1000.;
        ui.monospace(format!("{elapsed:.2} s"));
    }
}

impl Preview {
    fn pause_chart(&mut self) {
        self.playback.next = None;
        if self.playback.requested.take().is_some() {
            // Dropping the task cancels the child. The visible, completed
            // frame remains the authority for the next manual step.
            self.pending = None;
            self.due = None;
            self.stale = false;
        }
    }

    pub(crate) fn chart_controls(&mut self, ui: &mut egui::Ui, palette: &AppPalette) {
        let Some(frame) = self.artwork.chart_frame else {
            return;
        };
        let now = Instant::now();
        let playing = self.playback.next.is_some();
        if playing && !ui.input(|i| i.focused) {
            self.pause_chart();
        }
        let busy = self.pending.is_some() || self.due.is_some();
        ui.horizontal_wrapped(|ui| {
            self.playback.controls(ui, palette, frame, now);
        });
        if busy {
            if playing && self.playback.next.is_none() {
                self.pause_chart();
            }
            return;
        }
        if let Some(delay) = self.playback.advance(now, frame) {
            ui.ctx().request_repaint_after(delay);
        }
        if self.playback.requested.is_some() {
            self.error = None;
            self.due = Some(now);
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: ChartFrame = ChartFrame {
        epoch_ms: 123,
        interval_ms: 1000,
        index: 0,
    };

    #[test]
    fn passive_frames_stay_idle_and_playback_advances_only_at_the_requested_rate() {
        let now = Instant::now();
        let mut clock = Playback::default();
        assert_eq!(clock.advance(now, START), None);
        assert!(clock.requested.is_none());
        clock.play(now, START);
        assert_eq!(clock.advance(now, START), Some(Duration::from_secs(1)));
        let first = clock.requested.take().unwrap();
        assert_eq!(first.index, 1);
        clock.advance(now + Duration::from_millis(975), first);
        assert!(clock.requested.is_none());
        clock.advance(now + Duration::from_secs(1), first);
        assert_eq!(clock.requested.unwrap().index, 2);
    }

    #[test]
    fn pause_cancels_an_unpublished_tick_without_losing_the_displayed_frame() {
        let mut preview = Preview::default();
        preview.artwork.chart_frame = Some(START);
        preview.playback.play(Instant::now(), START);
        preview.playback.seek(START, 1);
        preview.due = Some(Instant::now());
        preview.start_due(&egui::Context::default(), |_| None);
        assert!(!preview.stale);
        preview.pause_chart();
        assert!(preview.due.is_none() && !preview.stale);
        assert_eq!(preview.artwork.chart_frame, Some(START));
        assert!(preview.playback.requested.is_none() && preview.playback.next.is_none());
        preview.playback.play(Instant::now(), START);
        preview.playback.seek(START, 1);
        preview.invalidate();
        assert!(preview.stale && preview.artwork.chart_frame.is_none());
        assert!(preview.playback.requested.is_none() && preview.playback.next.is_none());
    }

    #[test]
    fn playback_stops_at_the_budget_and_can_restart_from_the_same_epoch() {
        let now = Instant::now();
        let end = ChartFrame {
            index: ChartFrame::MAX_INDEX,
            ..START
        };
        let mut clock = Playback::default();
        clock.play(now, START);
        assert_eq!(clock.advance(now, end), None);
        assert!(clock.next.is_none());
        clock.play(now, end);
        clock.advance(now, end);
        assert_eq!(clock.requested, Some(START));
    }
}
