//! Piano geometry shared by musical pitch selection and sampler zones.
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use little_clip_core::audio::CHROMATIC_NOTE_NAMES;

pub(super) fn note(key: u8) -> String {
    format!(
        "{}{}",
        CHROMATIC_NOTE_NAMES[key as usize % 12],
        key as i16 / 12 - 1
    )
}

fn sharp(k: u8) -> bool {
    matches!(k % 12, 1 | 3 | 6 | 8 | 10)
}

pub(super) struct Piano {
    low: u8,
    high: u8,
    whites: f32,
}
impl Piano {
    pub(super) fn new(low: u8, high: u8) -> Self {
        let low = low - u8::from(sharp(low));
        let high = high + u8::from(sharp(high));
        let whites = (low..=high).filter(|k| !sharp(*k)).count() as f32;
        Self { low, high, whites }
    }
    // White keys before this note, plus half a key for white-key centers.
    pub(super) fn center(&self, k: u8) -> f32 {
        let whites_before =
            |n: u8| (n / 12) * 7 + [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6][n as usize % 12];
        (f32::from(whites_before(k) - whites_before(self.low)) + if sharp(k) { 0. } else { 0.5 })
            / self.whites
    }
    pub(super) fn boundary(&self, key: u8) -> f32 {
        if key <= self.low {
            0.
        } else if key > self.high {
            1.
        } else {
            self.center(key - 1).midpoint(self.center(key))
        }
    }
    pub(super) fn draw(
        &self,
        ui: &mut Ui,
        height: f32,
        highlight: impl Fn(u8) -> Option<Color32>,
    ) -> Option<u8> {
        self.draw_with_hover(ui, height, highlight, |k| {
            format!("{}   ·   MIDI {k}", note(k))
        })
    }
    pub(super) fn draw_with_hover(
        &self,
        ui: &mut Ui,
        height: f32,
        highlight: impl Fn(u8) -> Option<Color32>,
        describe: impl Fn(u8) -> String,
    ) -> Option<u8> {
        let (area, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(area);
        let w = area.width() / self.whites;
        let mut hover = None;
        let mut picked = None;
        let label_color = Color32::from_gray(29);
        for black in [false, true] {
            for k in (self.low..=self.high).filter(|k| sharp(*k) == black) {
                let x = egui::lerp(area.x_range(), self.center(k));
                let size = if black {
                    vec2(w * 0.6, height * 0.6)
                } else {
                    vec2((w - 1.).max(1.), height)
                };
                let key = Rect::from_min_size(pos2(x - size.x * 0.5, area.top()), size);
                let active = highlight(k);
                let bg = if black {
                    Color32::from_gray(25)
                } else {
                    Color32::from_gray(218)
                };
                p.rect_filled(key, 3., active.unwrap_or(bg));
                if size.x > 33. || (k % 12 == 0 && size.x > 11.) {
                    let fg = if black && active.is_none() {
                        Color32::WHITE
                    } else {
                        label_color
                    };
                    let label = if black {
                        CHROMATIC_NOTE_NAMES[k as usize % 12].to_owned()
                    } else {
                        note(k)
                    };
                    p.text(
                        key.center_bottom() - vec2(0., 4.),
                        Align2::CENTER_BOTTOM,
                        label,
                        FontId::monospace(12.),
                        fg,
                    );
                }
                if response.hover_pos().is_some_and(|pt| key.contains(pt)) {
                    hover = Some(k);
                }
                if response
                    .interact_pointer_pos()
                    .is_some_and(|pt| key.contains(pt))
                {
                    picked = Some(k);
                }
            }
        }
        if let Some(k) = hover {
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(describe(k));
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_partial_keyboard_has_ordered_centers_and_nonempty_zones() {
        for low in 0..=127 {
            let high = (low + 12).min(127);
            let keyboard = Piano::new(low, high);
            for k in low..=high {
                assert!(keyboard.boundary(k) < keyboard.center(k));
                assert!(keyboard.center(k) < keyboard.boundary(k + 1));
            }
        }
    }
}
