//! Compact passive document and file inspection cards.
use crate::{ScreenRenderer, file_preview::Summary};
use tiny_skia::{Paint, Pixmap, Rect, Transform};

impl ScreenRenderer {
    pub(super) fn draw_file_summary(
        &self,
        pixmap: &mut Pixmap,
        card: &Summary,
        [x, y, w, h]: [f32; 4],
    ) {
        let left = x + 14.0;
        let right = x + w - 14.0;
        let ink = self.color_from_hex(&self.palette.colors.text_primary);
        let muted = self.color_from_hex(&self.palette.colors.text_secondary);
        let accent = self.color_from_hex(&self.palette.harmonies.base);
        self.draw_text_clipped(pixmap, &card.title, left, y + 119., 16., ink, true, right);
        let mut top = y + 130.;
        if !card.subtitle.is_empty() {
            self.draw_text_clipped(
                pixmap,
                &card.subtitle,
                left,
                y + 141.,
                14.,
                muted,
                false,
                right,
            );
            top += 22.;
        }
        let bottom = y + h - 16.;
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
        if card.rows.is_empty()
            || self
                .draw_card_viewport_frame(pixmap, left, top, right - left, bottom - top)
                .is_none()
        {
            return;
        }
        let split = left + (right - left) * 0.42;
        for (index, (name, value)) in card.rows.iter().enumerate() {
            let baseline = top + 19. + index as f32 * 23.;
            if baseline > bottom - 5. {
                break;
            }
            let label_end = if value.is_empty() { right } else { split };
            self.draw_text_clipped(
                pixmap,
                name,
                left + 6.,
                baseline,
                13.,
                muted,
                false,
                label_end - 5.,
            );
            let value_left = if name.is_empty() { left } else { split };
            self.draw_text_clipped(
                pixmap,
                value,
                value_left + 6.,
                baseline,
                13.,
                ink,
                false,
                right - 5.,
            );
        }
    }
}
