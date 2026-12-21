//! Galactic offsets live outside the UTC timeline and never reach an ephemeris.
use super::{Track, map_camera, scale::Calendar};
use clip_geography::sky::cosmos::{Epoch, LY_PER_PC};
use egui::{Align2, Button, FontId, Rect, Sense, Ui, vec2};

const LIMIT: f64 = 3000.;

pub(in crate::file_manager::geography) struct Galactic {
    myr: f64,
    scale: f64,
    playing_since: Option<f64>,
}

impl Default for Galactic {
    fn default() -> Self {
        Self {
            myr: 0.,
            scale: 0.5,
            playing_since: None,
        }
    }
}

impl Galactic {
    pub fn epoch(&self) -> Epoch {
        if self.myr == 0. {
            Epoch::default()
        } else {
            Epoch::at_myr(self.myr)
        }
    }

    pub fn pause(&mut self) {
        self.playing_since = None;
    }

    pub fn advance(&mut self, active: bool, now: f64) {
        if !active {
            *self = Self::default();
        } else if let Some(last) = self.playing_since {
            // Advance by 24 screen points per second, even when the scale changes.
            self.myr = (self.myr + (now - last).clamp(0., 0.1) * 24. * self.scale).min(LIMIT);
            self.playing_since = (self.myr < LIMIT).then_some(now);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, rect: Rect) {
        if rect.width() < 32. || rect.height() < 36. {
            return;
        }
        let mut area = rect;
        if rect.width() > 250. {
            area.max.x -= 120.;
        }
        let response = ui.interact(rect, ui.scope_id().with("galactic-time"), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Grab)
            .on_hover_ui(|ui| {
                ui.label("Drag left for later or right for earlier. Scroll to change scale and playback speed. Double-click for the present.");
                ui.label("Myr = million years, Gyr = billion years.");
                ui.label("Stars drift through the arms, the bar turns independently and the outer warp precesses. Globular orbits use a simplified gravitational field. Stream evolution and the constant approach of Andromeda are illustrative.");
            });
        self.scale = (self.scale / map_camera::scroll_zoom(&response).powf(2.5)).clamp(0.001, 20.);
        if response.double_clicked() {
            *self = Self::default();
            ui.ctx().request_repaint();
        } else if response.dragged_by(egui::PointerButton::Primary) {
            self.pause();
            self.myr =
                (self.myr - f64::from(response.drag_delta().x) * self.scale).clamp(-LIMIT, LIMIT);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            ui.ctx().request_repaint();
        }
        let (track, painter) = Track::new(ui, rect, self.myr, self.scale);
        track.paint(&painter, &Calendar::Galactic, [-LIMIT, LIMIT], None);
        let compact = (250.0..=460.).contains(&rect.width());
        let center = if compact {
            area.center_top()
        } else {
            rect.center_top()
        };
        painter.text(
            center + vec2(0., 6.),
            Align2::CENTER_TOP,
            label(self.myr, self.scale),
            FontId::monospace(13.),
            ui.visuals().strong_text_color(),
        );
        if rect.width() > 460. {
            painter.text(
                rect.left_top() + vec2(12., 7.),
                Align2::LEFT_TOP,
                Calendar::Galactic.caption(track.span()),
                FontId::proportional(11.),
                ui.visuals().text_color(),
            );
        }
        if rect.width() > 780. {
            let distance = f64::from(self.epoch().andromeda_distance_pc()) * LY_PER_PC / 1e6;
            painter.text(
                rect.right_top() + vec2(-132., 7.),
                Align2::RIGHT_TOP,
                format!("Milky Way to M31   {distance:.3} Mly"),
                FontId::proportional(11.),
                ui.visuals().text_color(),
            );
        }
        if rect.width() > 250. {
            self.controls(ui, rect);
        }
        if self.playing_since.is_some() {
            ui.ctx().request_repaint();
        }
    }

    fn controls(&mut self, ui: &mut Ui, rect: Rect) {
        let button =
            |offset| Rect::from_center_size(rect.right_top() + vec2(offset, 13.), vec2(52., 20.));
        let playing = self.playing_since.is_some();
        if ui
            .put(
                button(-90.),
                Button::new(if playing { "Pause" } else { "Play" }),
            )
            .on_hover_text(format!(
                "Advance {:.3} million years per second",
                self.scale * 24.
            ))
            .clicked()
        {
            if self.myr >= LIMIT {
                self.myr = 0.;
            }
            self.playing_since = (!playing).then(|| ui.input(|i| i.time));
            ui.ctx().request_repaint();
        }
        if ui.put(button(-33.), Button::new("Today")).clicked() {
            self.myr = 0.;
            self.pause();
            ui.ctx().request_repaint();
        }
    }
}

pub(super) fn label(myr: f64, resolution: f64) -> String {
    if myr.abs() < 0.0005 {
        return "Present".into();
    }
    let (value, step, unit) = if myr.abs() >= 1000. {
        (myr / 1000., resolution / 1000., "Gyr")
    } else {
        (myr, resolution, "Myr")
    };
    let decimals = (-step.log10()).ceil().max(0.) as usize;
    format!("{value:+.decimals$} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dragging_playing_and_returning_to_today_use_the_same_clock() {
        use egui::{Event, PointerButton, RawInput};
        let ctx = egui::Context::default();
        let mut clock = Galactic::default();
        let rect = Rect::from_min_size(egui::pos2(8., 8.), vec2(860., 63.));
        let mut frame = |time, point, pressed: Option<bool>| {
            let mut events = vec![Event::PointerMoved(point)];
            if let Some(pressed) = pressed {
                events.push(Event::PointerButton {
                    pos: point,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            clock.advance(true, time);
            let mut output = ctx.run_ui(
                RawInput {
                    screen_rect: Some(rect.expand(8.)),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| clock.show(ui, rect),
            );
            output.textures_delta.clear();
            clock.myr
        };
        let p = rect.center();
        frame(0., p, None);
        frame(0.1, p, Some(true));
        let moved = p - vec2(200., 0.);
        frame(0.2, moved, None);
        assert_eq!(frame(0.3, moved, Some(false)), 100.);
        let play = rect.right_top() + vec2(-90., 13.);
        frame(0.4, play, Some(true));
        frame(0.5, play, Some(false));
        assert!(frame(0.6, play, None) > 100.);
        let reset = rect.right_top() + vec2(-33., 13.);
        frame(0.7, reset, Some(true));
        frame(0.8, reset, Some(false));
        assert_eq!(frame(0.9, reset, None), 0.);
    }

    #[test]
    fn playback_stops_at_limit_and_leaving_resets_time() {
        let mut clock = Galactic {
            myr: 2999.,
            scale: 2.,
            playing_since: Some(1.),
        };
        clock.advance(true, 1.1);
        assert_eq!(clock.myr, LIMIT);
        assert!(clock.playing_since.is_none());
        clock.advance(false, 1.2);
        assert_eq!(clock.epoch().pattern, 0.);
        assert_eq!(label(-2500., 10.), "-2.50 Gyr");
        assert_eq!(label(0.125, 0.001), "+0.125 Myr");
    }
}
