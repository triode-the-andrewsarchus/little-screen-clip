//! One last zoom stop, outside the physical camera's range. Units here are
//! shell generations and, beyond the last one, stanzas.
use super::{Color32, FontId, Rect, System, egui, gpu, star_camera};

const LAST: f32 = 100.;
const STANZAS: [&str; 7] = [
    "The universe does not know an end\nHow could it, it knows nothing\nIt does not know our awe of its own vastness",
    "The universe contains endless stars and endless worlds\nI sometimes feel saddened,\nfor how little of it I will see",
    "But then I think of the things man has made\nThe knowledge we have gained\nOur endless desire and determination",
    "Our lust for exploration",
    "There is no God nor cosmic plan\nOur existence is probablistic\nWe are the universe studying itself",
    "We are the turtles\nAnd we will dig into atoms\nAnd we will explore the heavens\nWe will find what it contains",
    "All the way Down.",
];

#[derive(Default)]
pub(super) struct Descent {
    position: f32,
    target: f32,
    last_frame: f64,
    last_scroll: f64,
    returning: Option<usize>,
    duet_start: f64,
}

impl System {
    pub fn paint_beyond_web(
        &mut self,
        ui: &mut egui::Ui,
        maps: &std::sync::Arc<super::assets::MapCache>,
    ) -> bool {
        if !self.beyond_web() {
            return false;
        }
        let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        if !rect.is_positive() {
            return true;
        }
        let response = ui.interact(
            rect,
            ui.scope_id().with("turtles"),
            egui::Sense::click_and_drag(),
        );
        self.navigate_camera(&response);
        if !self.beyond_web() {
            // Fall through to painting the chart immediately, without a blank frame.
            return false;
        }
        ui.advance_cursor_after_rect(rect);
        if self.turtles.position >= LAST + 3. {
            maps.request_maps(ui.ctx(), false, [599]);
        }
        self.turtles.paint(ui, rect, maps, &mut self.symbol);
        true
    }

    pub(super) fn beyond_web(&self) -> bool {
        self.turtles.target > 0. || self.turtles.position > 0.
    }

    pub(super) fn navigate_camera(&mut self, response: &egui::Response) -> super::Wheel {
        let now = response.ctx.input(|i| i.time);
        let limit = Some(star_camera::MAX_RANGE_PC);
        let at_limit = self.star_camera.range() == limit;
        if self.beyond_web()
            && response
                .ctx
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.turtles = Descent {
                last_scroll: now,
                ..Default::default()
            };
            response.ctx.request_repaint();
            return super::Wheel::Idle;
        }
        if at_limit {
            let active = self.beyond_web();
            self.turtles.step(now, scroll(response));
            if active || self.beyond_web() {
                if !self.beyond_web() {
                    response.ctx.request_repaint();
                }
                return super::Wheel::Idle;
            }
        }
        let wheel = self.navigate_chart(response);
        if !at_limit && self.star_camera.range() == limit {
            // Reaching the stop consumes the gesture even if the camera
            // arrived on a smoothed frame between two raw wheel events.
            self.turtles = Descent {
                last_scroll: now,
                ..Default::default()
            };
        }
        wheel
    }
}

// Egui's ordinary zoom is smoothed across many frames. Count direct input
// instead, so that neither that tail nor OS momentum turns another page.
fn scroll(response: &egui::Response) -> f32 {
    if !response.hovered() {
        return 0.;
    }
    response.ctx.input(|i| {
        i.events
            .iter()
            .map(|event| match event {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    source,
                    ..
                } if *source != egui::MouseWheelSource::Momentum => {
                    -delta.y
                        * match unit {
                            egui::MouseWheelUnit::Point => 1. / 40.,
                            egui::MouseWheelUnit::Line => 1.,
                            egui::MouseWheelUnit::Page => 6.,
                        }
                }
                egui::Event::Zoom(factor) => -factor.ln() * 5.,
                _ => 0.,
            })
            .sum()
    })
}

impl Descent {
    fn step(&mut self, now: f64, delta: f32) {
        let dt = (now - self.last_frame).clamp(0., 0.08) as f32;
        self.last_frame = now;
        let fresh = now - self.last_scroll > 0.18;
        if delta != 0. {
            self.last_scroll = now;
        }
        if self.position == 0. && self.target == 0. {
            if fresh && delta > 0. {
                self.target = 1.;
            }
            return;
        }
        if delta != 0. {
            self.steer(delta, fresh);
        }
        self.advance(dt);
    }

    fn steer(&mut self, delta: f32, fresh: bool) {
        if self.target > LAST || self.position > LAST {
            if fresh && self.target == self.position {
                self.turn_page(delta);
            }
        } else if self.position == LAST && self.target == LAST {
            // Land on the last shell even if the return gesture is still going.
            if fresh {
                self.returning = None;
                self.target = if delta > 0. {
                    LAST + 1.
                } else {
                    (LAST + delta).max(0.)
                };
            }
        } else if self.position >= 1. || fresh || delta < 0. {
            // A reversal cancels queued travel. Keep the first turtle visible
            // for one gesture even on high-resolution scrolling devices.
            if (self.target - self.position) * delta < 0. {
                self.target = self.position;
            }
            self.target = (self.target + delta).clamp(0., LAST);
            if self.target < 1. {
                self.target = if delta < 0. { 0. } else { 1. };
            }
        }
    }

    fn turn_page(&mut self, delta: f32) {
        let down = LAST + STANZAS.len() as f32;
        if self.position >= down && delta < 0. {
            // Play the initial fade in reverse with the current ending scene.
            self.returning = Some((self.position - LAST) as usize - 1);
            self.position = LAST + 1.;
            self.target = LAST;
        } else {
            if self.position == down && delta > 0. {
                self.duet_start = self.last_frame;
            }
            self.target = (self.target + delta.signum()).min(down + 1.);
        }
    }

    fn advance(&mut self, dt: f32) {
        let remaining = self.target - self.position;
        let speed = if self.position > LAST || self.target > LAST {
            // Hold the last turtle, fade through black, then bring up the poem.
            if self.returning.is_some() || self.position.min(self.target) >= LAST + 1. {
                1.65
            } else {
                0.36
            }
        } else if self.position < 1. || self.target == 0. && self.position == 1. {
            1.12
        } else {
            (6. * remaining.abs()).clamp(0.45, 8.)
        };
        self.position += remaining.clamp(-speed * dt, speed * dt);
    }

    pub(super) fn paint(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        maps: &super::assets::MapCache,
        symbol: &mut super::super::spacecraft::ModelSlot,
    ) {
        let page = self.position - LAST;
        let verse = Verse::at(page, self.returning);
        let light = if page < 0.65 {
            1. - ease((page - 0.19) / 0.45)
        } else {
            verse.alpha
        };
        if self.position > 0. {
            ui.painter_at(rect).rect_filled(rect, 0., Color32::BLACK);
        }
        // Start decoding one page ahead on the existing mission worker.
        let voyager = if matches!(verse.index, 1 | 2) {
            symbol.get(ui.ctx(), &maps.root, "voyager")
        } else {
            None
        };
        if light > 0. {
            let frame = gpu::DescentFrame {
                depth: self.position.min(LAST),
                seconds: if page >= 0.65 && verse.index == STANZAS.len() {
                    (self.last_frame - self.duet_start) as f32
                } else {
                    self.last_frame as f32
                },
                stanza: if page < 0.65 {
                    0
                } else {
                    verse.index as i32 + 1
                },
                light,
                voyager,
                jupiter: if verse.index == 4 {
                    maps.map(599, false).or_else(|| maps.preview(599))
                } else {
                    None
                },
            };
            if gpu::paint_turtles(ui, rect, frame).is_err() {
                ui.painter_at(rect).text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "OpenGL unavailable · Esc to return",
                    FontId::proportional(16.),
                    Color32::WHITE,
                );
            }
        }
        if page > 0.65 && verse.index < STANZAS.len() {
            verse.paint(&ui.painter_at(rect), rect);
        }
        if self.position != self.target {
            ui.ctx().request_repaint();
        } else {
            let interval = if verse.index == STANZAS.len() { 16 } else { 33 };
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(interval));
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

struct Verse {
    index: usize,
    offset: f32,
    alpha: f32,
}

impl Verse {
    fn at(page: f32, returning: Option<usize>) -> Self {
        let number = page.round().clamp(1., STANZAS.len() as f32 + 1.);
        let offset = page - number;
        let alpha = if page < 1. {
            ease((page - 0.65) / 0.35)
        } else {
            ease(1. - 2. * offset.abs())
        };
        Self {
            index: returning.unwrap_or(number as usize - 1),
            offset,
            alpha,
        }
    }

    fn paint(&self, painter: &egui::Painter, rect: Rect) {
        let text = STANZAS[self.index];
        let short = rect.size().min_elem();
        let size = match self.index {
            3 => 0.065 * rect.height(),
            6 => 0.077 * short,
            _ => 0.044 * rect.height(),
        };
        let face = |size| FontId::new(size, egui::FontFamily::Name("Kode Mono".into()));
        let width = painter
            .layout_no_wrap(text.into(), face(size), Color32::WHITE)
            .size()
            .x;
        let size = (size * (rect.width() * 0.89 / width.max(1.)).min(1.)).max(1.);
        let count = text.lines().count();
        for (i, line) in text.lines().enumerate() {
            let color = if self.index >= 6 || i + 1 == count {
                Color32::from_rgb(189, 231, 248)
            } else {
                Color32::from_rgb(242, 238, 255)
            };
            let line =
                painter.layout_no_wrap(line.into(), face(size), color.gamma_multiply(self.alpha));
            let mut pos = rect.center() - line.size() * 0.5;
            if self.index == STANZAS.len() - 1 {
                // Use actual ink bounds to set the line on the crown, independent
                // of font leading, aspect ratio or the display's pixel density.
                pos.y = rect.center().y - 0.056 * short - line.mesh_bounds.bottom();
            } else {
                pos.y += (i as f32 - 0.5 * (count - 1) as f32) * size * 1.54
                    + self.offset * short * 0.04;
            }
            painter.galley(pos, line, Color32::WHITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scroll_and_settle(descent: &mut Descent, lines: f32) {
        descent.step(descent.last_frame + 0.25, lines);
        for _ in 0..1200 {
            descent.step(descent.last_frame + 1. / 60., 0.);
            if descent.target == descent.position {
                return;
            }
        }
        panic!("descent did not settle");
    }

    #[test]
    fn closing_line_returns_directly_to_the_hundredth_shell() {
        let mut descent = Descent::default();
        scroll_and_settle(&mut descent, 12.);
        assert_eq!(descent.position, 1.);
        scroll_and_settle(&mut descent, 98.);
        assert_eq!(descent.position, 99.);
        // Holding the original gesture must stop on the hundredth turtle.
        descent.step(descent.last_frame + 0.25, 6.);
        for _ in 0..300 {
            descent.step(descent.last_frame + 0.015, 0.2);
        }
        assert_eq!(descent.position, LAST);
        assert_eq!(descent.target, LAST);
        for page in 1..=STANZAS.len() {
            scroll_and_settle(&mut descent, 12.);
            assert_eq!(descent.position, LAST + page as f32);
        }
        let mut duet = Descent {
            position: descent.position,
            target: descent.target,
            ..Default::default()
        };
        scroll_and_settle(&mut duet, 1.);
        assert_eq!(duet.position, 108.);
        scroll_and_settle(&mut duet, 1.);
        assert_eq!(duet.position, 108.);
        scroll_and_settle(&mut duet, -1.);
        assert_eq!(duet.position, LAST);
        assert_eq!(duet.returning, Some(7));
        descent.step(descent.last_frame + 0.25, -1.);
        for _ in 0..90 {
            let page = descent.position - LAST;
            assert!(page <= 1.);
            assert_eq!(Verse::at(page, descent.returning).index, 6);
            descent.step(descent.last_frame + 1. / 60., -0.1);
        }
        assert_eq!(descent.position, LAST);
        scroll_and_settle(&mut descent, 1.);
        assert_eq!(descent.position, LAST + 1.);
        scroll_and_settle(&mut descent, 1.);
        scroll_and_settle(&mut descent, -1.);
        assert_eq!(descent.position, LAST + 1.);
        scroll_and_settle(&mut descent, -1.);
        assert_eq!(descent.position, LAST);
        scroll_and_settle(&mut descent, -99.);
        assert_eq!(descent.position, 1.);
        scroll_and_settle(&mut descent, -0.1);
        assert_eq!(descent.position, 0.);
    }

    #[test]
    fn each_stanza_fits_and_the_closing_line_rests_on_the_shell() {
        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);
        for size in [egui::vec2(380., 840.), egui::vec2(1440., 810.)] {
            let rect = Rect::from_min_size(egui::Pos2::ZERO, size);
            for (index, stanza) in STANZAS.iter().enumerate() {
                let output = clip_ui::test_support::run_frame(
                    &ctx,
                    egui::RawInput {
                        screen_rect: Some(rect),
                        ..Default::default()
                    },
                    |ctx| {
                        ctx.root_ui(|ui| {
                            Verse::at(index as f32 + 1., None).paint(ui.painter(), rect)
                        });
                    },
                );
                let mut lines = Vec::new();
                for shape in &output.shapes {
                    if let egui::Shape::Text(text) = &shape.shape {
                        let ink = text.visual_bounding_rect();
                        assert!(rect.contains_rect(ink), "{stanza}");
                        if index == STANZAS.len() - 1 {
                            let crown = rect.center().y - 0.056 * size.min_elem();
                            assert!((ink.bottom() - crown).abs() <= 1.);
                        }
                        lines.push(text.galley.text());
                    }
                }
                assert_eq!(lines.join("\n"), *stanza);
            }
        }
    }

    #[test]
    fn reversing_a_fast_scroll_cancels_the_queue() {
        let mut descent = Descent::default();
        scroll_and_settle(&mut descent, 1.);
        for _ in 0..30 {
            descent.step(descent.last_frame + 1. / 60., 2.);
        }
        let before = descent.position;
        assert!(before > 2. && descent.target > 50.);
        scroll_and_settle(&mut descent, -1.);
        assert!(descent.position < before);
    }
}
