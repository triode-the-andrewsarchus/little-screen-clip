//! The worker supplies one texture. Resizing or moving the divider only
//! changes the UV coordinates and clipping, never the LUT or its input.
use super::{Align2, FontId, Rect, Ui, WorkbenchColors};
use clip_file_formats::reference::LUT_PHOTO_FRACTION;
use egui::{Color32, Painter, Sense, TextureHandle, pos2, vec2};

fn draw(p: &Painter, tex: &TextureHandle, rect: Rect, uv: Rect) {
    // Bilinear interpolation must not bleed one side of the comparison into the other.
    let inset = vec2(0.5, 0.5) / tex.resolution_vec2();
    p.image(tex.id(), rect, uv.shrink2(inset), Color32::WHITE);
}

fn halves() -> (Rect, Rect) {
    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)).split_left_right_at_fraction(0.5)
}

pub(super) fn strip(ui: &Ui, rect: Rect, tex: &TextureHandle, c: WorkbenchColors) {
    if !rect.is_positive() {
        return;
    }
    let p = ui.painter_at(rect);
    let gap = rect.width().min(128.) * 0.14;
    let available = (rect.width() - gap) * 0.5;
    let ramps = available >= rect.height() * 2.8;
    let width = available.min(if ramps {
        rect.height() * 4. + 4.
    } else {
        rect.height() * 4. / 3.
    });
    let right = rect.left() + width + gap;
    let (before, after) = halves();
    for (x, uv) in [(rect.left(), before), (right, after)] {
        let (photo, ramp) = uv.split_top_bottom_at_fraction(LUT_PHOTO_FRACTION);
        let h = rect.height().min(if ramps {
            (width - 4.) * 0.25
        } else {
            width * 0.75
        });
        let area = Rect::from_min_size(pos2(x, rect.center().y - h * 0.5), vec2(h * 4. / 3., h));
        draw(&p, tex, area, photo);
        if ramps {
            draw(
                &p,
                tex,
                Rect::from_min_size(area.right_top() + vec2(4., 0.), vec2(h * 8. / 3., h)),
                ramp,
            );
        }
    }
    if gap > 12. {
        p.text(
            pos2(right - gap * 0.5, rect.center().y),
            Align2::CENTER_CENTER,
            "→",
            FontId::proportional(15.),
            c.text_secondary,
        );
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    divider: Option<f32>,
}

impl Comparison {
    pub(super) fn show(&mut self, ui: &mut Ui, tex: &TextureHandle) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(self.divider.is_none(), "Side by side")
                .clicked()
            {
                self.divider = None;
            }
            if ui
                .selectable_label(self.divider.is_some(), "Split view")
                .clicked()
            {
                self.divider = Some(0.5);
            }
            if let Some(frac) = &mut self.divider {
                ui.add(
                    egui::Slider::new(frac, 0.0..=1.0)
                        .show_value(false)
                        .text("Original share"),
                );
            }
        });
        let space = ui.available_rect_before_wrap().shrink(8.);
        if space.width() < 32. || space.height() < 32. {
            return;
        }
        let texture = tex.resolution_vec2();
        let side_by_side = self.divider.is_none();
        let bounds = space.size() - vec2(if side_by_side { 12. } else { 0. }, 24.);
        let size = texture * vec2(if side_by_side { 1. } else { 0.5 }, 1.);
        let fit = size * (bounds / size).min_elem();
        let area = Rect::from_center_size(space.center() + vec2(0., 12.), fit);
        let (before, after) = halves();
        let p = ui.painter_at(space);
        let (left, right) = if let Some(frac) = &mut self.divider {
            let drag = ui
                .allocate_rect(area, Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if let Some(cursor) = drag.interact_pointer_pos() {
                *frac = ((cursor.x - area.left()) / area.width()).clamp(0., 1.);
            }
            let x = area.left() + *frac * area.width();
            let (original, graded) = area.split_left_right_at_x(x);
            draw(&p.with_clip_rect(original), tex, area, before);
            draw(&p.with_clip_rect(graded), tex, area, after);
            p.vline(x, area.y_range(), (3., Color32::BLACK));
            p.vline(x, area.y_range(), (1., Color32::WHITE));
            (area.left_top(), area.right_top())
        } else {
            let (a, b) = area.split_left_right_at_fraction(0.5);
            let a = a.translate(vec2(-6., 0.));
            let b = b.translate(vec2(6., 0.));
            draw(&p, tex, a, before);
            draw(&p, tex, b, after);
            (a.left_top(), b.right_top())
        };
        for (anchor, align, text) in [
            (left, Align2::LEFT_BOTTOM, "Original"),
            (right, Align2::RIGHT_BOTTOM, "Graded"),
        ] {
            p.text(
                anchor - vec2(0., 4.),
                align,
                text,
                FontId::proportional(14.),
                ui.visuals().text_color(),
            );
        }
    }
}
