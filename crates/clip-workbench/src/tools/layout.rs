//! A narrow inspector and a work surface with independent scrolling. Long
//! settings lists must not move the preview, capture controls or plot off screen.
use egui::{Rect, ScrollArea, Sense, Ui, UiBuilder, vec2};

pub(super) fn panes(ui: &mut Ui, height: f32, width: f32, contents: impl FnOnce(&mut Ui, &mut Ui)) {
    let total = ui.available_width();
    let gap = 24.;
    let width = width.min(total * 0.45);
    let (area, _) = ui.allocate_exact_size(vec2(total, height.max(150.)), Sense::hover());
    let pane = |ui: &mut Ui, id, rect: Rect| {
        let mut child = ui.new_child(UiBuilder::new().id_salt(id).max_rect(rect));
        child.set_clip_rect(ui.clip_rect().intersect(rect.expand(1.)));
        child
    };
    let mut left = pane(ui, "settings", area.with_max_x(area.left() + width));
    let mut right = pane(ui, "surface", area.with_min_x(area.left() + width + gap));
    ui.painter().vline(
        area.left() + width + gap * 0.5,
        area.y_range(),
        ui.visuals().widgets.noninteractive.bg_stroke,
    );
    contents(&mut left, &mut right);
}

pub(super) fn split(ui: &mut Ui, height: f32, width: f32, contents: impl FnOnce(&mut Ui, &mut Ui)) {
    let scroll = || {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .min_scrolled_height(0.)
    };
    panes(ui, height, width, |left, right| {
        scroll().show(left, |ui| {
            ui.set_min_width(ui.available_width());
            scroll().show(right, |surface| {
                surface.set_min_width(surface.available_width());
                contents(ui, surface);
            });
        });
    });
}

/// Wrap at word boundaries, retaining whitespace and intact grapheme clusters.
pub(super) fn wrap(paragraph: &str, limit: f32, mut width: impl FnMut(&str) -> f32) -> Vec<&str> {
    use unicode_segmentation::UnicodeSegmentation;
    let (mut start, mut offset, mut used) = (0, 0, 0.);
    let mut rows = Vec::new();
    for word in paragraph.split_inclusive(char::is_whitespace) {
        let w = width(word);
        if used > 0. && used + w > limit {
            rows.push(&paragraph[start..offset]);
            start = offset;
            used = 0.;
        }
        if w > limit {
            for grapheme in word.graphemes(true) {
                let glyph = width(grapheme);
                if used > 0. && used + glyph > limit {
                    rows.push(&paragraph[start..offset]);
                    start = offset;
                    used = 0.;
                }
                used += glyph;
                offset += grapheme.len();
            }
        } else {
            used += w;
            offset += word.len();
        }
    }
    rows.push(&paragraph[start..]);
    rows
}
