//! Compact passive document and file inspection cards.
use crate::{ScreenRenderer, file_preview::Summary};
use tiny_skia::{Color, Paint, Pixmap, Rect, Transform};

impl ScreenRenderer {
    pub(super) fn draw_file_summary(
        &self,
        pixmap: &mut Pixmap,
        card: &Summary,
        item_title: &str,
        [x, y, w, h]: [f32; 4],
    ) {
        let left = x + 14.0;
        let right = x + w - 14.0;
        let ink = self.color_from_hex(&self.palette.colors.text_primary);
        let muted = self.color_from_hex(&self.palette.colors.text_secondary);
        let mut top = y + 119.;
        let (heading, detail) = if card.title == item_title || card.title.is_empty() {
            card.subtitle
                .split_once(" · ")
                .unwrap_or((&card.subtitle, ""))
        } else {
            (card.title.as_str(), card.subtitle.as_str())
        };
        self.summary_line(pixmap, heading, [left, right, top], 16., true, ink);
        top += 25.;
        if !detail.is_empty() {
            self.summary_line(pixmap, detail, [left, right, top], 14., false, muted);
            top += 22.;
        }
        self.draw_summary_data(pixmap, card, [left, top, right, y + h - 16.]);
    }

    fn summary_line(
        &self,
        pixmap: &mut Pixmap,
        text: &str,
        [x, end, top]: [f32; 3],
        size: f32,
        bold: bool,
        color: Color,
    ) {
        let line = self.truncate_filename_elided(text, end - x, size, bold);
        let accent = self.color_from_hex(&self.palette.harmonies.base);
        self.draw_elided_text_clipped(pixmap, &line, x, top, size, color, accent, bold, end);
    }

    fn draw_summary_data(
        &self,
        pixmap: &mut Pixmap,
        card: &Summary,
        [left, mut top, right, bottom]: [f32; 4],
    ) {
        let accent = self.color_from_hex(&self.palette.harmonies.base);
        if !card.bars.is_empty() {
            let height = 38.;
            let step = (right - left) / card.bars.len() as f32;
            let mut paint = Paint::default();
            paint.set_color(accent);
            for (index, &bar) in card.bars.iter().enumerate() {
                let size = bar.clamp(0., 1.) * height;
                if let Some(rect) = Rect::from_xywh(
                    left + index as f32 * step,
                    top + height - size,
                    step.max(1.),
                    size,
                ) {
                    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                }
            }
            top += height + 8.;
        }
        if card.rows.is_empty() {
            return;
        }
        let size = if right - left > 260. { 14. } else { 13. };
        let (label, value) = card
            .rows
            .iter()
            .filter(|(name, value)| !name.is_empty() && !value.is_empty())
            .fold((0_f32, 0_f32), |(a, b), (name, value)| {
                (
                    a.max(self.measure_text_width(name, size, false)),
                    b.max(self.measure_text_width(value, size, false)),
                )
            });
        let stacked = label + value + 32. > right - left;
        let step = if stacked { 38. } else { 26. };
        let height = (card.rows.len() as f32 * step + 10.).min(bottom - top);
        if self
            .draw_card_viewport_frame(pixmap, left, top, right - left, height)
            .is_none()
        {
            return;
        }
        let ink = self.color_from_hex(&self.palette.colors.text_primary);
        let muted = self.color_from_hex(&self.palette.colors.text_secondary);
        let split = left + label + 18.;
        for (index, (name, value)) in card.rows.iter().enumerate() {
            let y = top + 6. + index as f32 * step;
            if y + step - 4. > bottom {
                break;
            }
            let single = name.is_empty() || value.is_empty();
            if stacked || single {
                self.summary_line(pixmap, name, [left + 7., right - 7., y], size, false, muted);
                let dy = if single { 0. } else { 17. };
                self.summary_line(
                    pixmap,
                    value,
                    [left + 7., right - 7., y + dy],
                    size,
                    false,
                    ink,
                );
            } else {
                self.summary_line(pixmap, name, [left + 7., split - 5., y], size, false, muted);
                self.summary_line(pixmap, value, [split, right - 7., y], size, false, ink);
            }
        }
    }
}
