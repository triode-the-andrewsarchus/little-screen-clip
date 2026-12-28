//! egui shapes one font run at a time but has no paragraph bidi layout.
//! Wrap in logical order, reorder the runs of each line, and let the Arabic
//! shaper handle joining and glyph order inside each run. Copy uses the source.
use crate::tools::layout::wrap;
use egui::{
    Align, Align2, Color32, FontFamily, FontId, Galley, TextEdit, TextFormat, Ui,
    text::{CCursor, CCursorRange, LayoutJob},
    vec2,
};
use std::sync::Arc;
use unicode_bidi::{Level, ParagraphBidiInfo};
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn arabic_font() -> FontId {
    FontId::new(22., FontFamily::Name("Noto Sans Arabic".into()))
}

fn append_line(job: &mut LayoutJob, line: &str, ink: Color32) {
    let bidi = ParagraphBidiInfo::new(line, Some(Level::rtl()));
    let (levels, runs) = bidi.visual_runs(0..line.len());
    for range in runs {
        let font = if levels[range.start].is_rtl() {
            arabic_font()
        } else {
            FontId::proportional(21.)
        };
        let mut format = TextFormat::simple(font, ink);
        format.valign = Align::Center;
        job.append(&line[range], 0., format);
    }
}

// The shaper supplies the mesh for each line. The editor still needs exactly
// one cursor position per *source* character, including joined letters. Its
// extra zero-width continuation glyphs must not become editable characters.
pub(super) fn layout(ui: &Ui, text: &str, width: f32) -> Arc<Galley> {
    let ink = ui.visuals().text_color();
    let mut job = LayoutJob {
        halign: Align::Max,
        ..Default::default()
    };
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let wrapped = wrap(paragraph, (width - 12.).max(25.), |s| {
            ui.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), arabic_font(), ink).size().x)
        });
        let count = wrapped.len();
        for (n, line) in wrapped.into_iter().enumerate() {
            if !lines.is_empty() {
                job.append("\n", 0., TextFormat::simple(arabic_font(), ink));
            }
            if !line.is_empty() {
                append_line(&mut job, line, ink);
            }
            lines.push((line, n + 1 == count));
        }
    }
    let mut shaped = ui.fonts_mut(|f| f.layout_job(job));
    let galley = Arc::make_mut(&mut shaped);
    galley.job = Arc::new(LayoutJob::simple(
        text.to_owned(),
        arabic_font(),
        ink,
        width,
    ));
    let last = lines.len().saturating_sub(1);
    for (i, (placed, (line, end))) in galley.rows.iter_mut().zip(lines).enumerate() {
        placed.ends_with_newline = end && i < last;
        let row = Arc::make_mut(&mut placed.row);
        // The editor measures its cursor from the logical start. Reverse the
        // advances for RTL without mirroring the already-shaped text mesh.
        let Some(mut continuation) = row.glyphs.first().copied() else {
            continue;
        };
        continuation.advance_width = 0.;
        let painted = std::mem::take(&mut row.glyphs);
        let mut letters = painted.into_iter().rev().filter(|g| g.advance_width > 0.);
        let mut x = 0.;
        for cluster in line.graphemes(true) {
            let mut glyph = letters.next().unwrap_or(continuation);
            // Use the positioned boundaries. Raw advances include the trailing
            // space at a soft wrap, which the visual row width excludes.
            if glyph.advance_width > 0. {
                glyph.advance_width = (row.size.x - x - glyph.pos.x.max(0.)).max(0.);
            }
            for ch in cluster.chars() {
                glyph.chr = ch;
                glyph.pos.x = x;
                x += glyph.advance_width;
                row.glyphs.push(glyph);
                glyph = continuation;
            }
        }
    }
    shaped
}

pub(super) fn display(ui: &mut Ui, text: &str) {
    let galley = layout(ui, text, ui.available_width());
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), galley.size().y),
        egui::Sense::hover(),
    );
    ui.painter()
        .galley(rect.right_top(), galley, ui.visuals().text_color());
}

fn mirrored_cursor(galley: &Galley, cursor: CCursor) -> egui::Rect {
    let position = galley.pos_from_cursor(cursor);
    let row = &galley.rows[galley.layout_from_cursor(cursor).row];
    let x = row.rect().left() + row.rect().right() - position.left();
    position.translate(vec2(x - position.left(), 0.))
}

fn pointer_cursor(galley: &Galley, p: egui::Vec2) -> CCursor {
    let cursor = galley.cursor_from_pos(p);
    let row = &galley.rows[galley.layout_from_cursor(cursor).row];
    galley.cursor_from_pos(vec2(row.rect().right() + row.rect().left() - p.x, p.y))
}

pub(super) fn edit(ui: &mut Ui, edit: TextEdit<'_>) -> bool {
    let mut out = ui
        .scope(|ui| {
            // TextEdit owns keyboard, IME, clipboard, undo and logical selection.
            // Render the caret against the right margin of the corresponding row.
            ui.visuals_mut().selection.stroke.color = ui.visuals().text_color();
            ui.visuals_mut().selection.bg_fill = Color32::TRANSPARENT;
            ui.visuals_mut().text_cursor.stroke.color = Color32::TRANSPARENT;
            edit.align(Align2::RIGHT_TOP).show(ui)
        })
        .inner;
    let response = &out.response;
    let galley = &out.galley;
    if galley.rows.is_empty() || !response.has_focus() {
        return response.changed();
    }
    let origin = out.galley_pos.to_vec2() - vec2(galley.rect.left(), 0.);
    let mut range = out
        .cursor_range
        .unwrap_or_else(|| CCursorRange::one(galley.end()));
    if (response.is_pointer_button_down_on() || response.clicked() || response.drag_stopped())
        && let Some(pos) = response.interact_pointer_pos()
    {
        let index = |p: egui::Pos2| pointer_cursor(galley, p.to_vec2() - origin);
        let start = if response.dragged() || response.drag_stopped() {
            ui.input(|i| i.pointer.press_origin())
                .map(index)
                .unwrap_or(range.secondary)
        } else {
            index(pos)
        };
        range = CCursorRange::two(start, index(pos));
        out.state.cursor.set_char_range(Some(range));
        out.state.store(ui.ctx(), response.id);
    }
    let p = ui.painter_at(out.text_clip_rect.expand(1.));
    if range.is_empty() {
        let r = mirrored_cursor(galley, range.primary).translate(origin);
        p.vline(r.left(), r.y_range(), ui.visuals().text_cursor.stroke);
    } else {
        let [a, b] = range.sorted_cursors();
        let first = galley.layout_from_cursor(a).row;
        let last = galley.layout_from_cursor(b).row;
        for i in first..=last {
            let mut r = galley.rows[i].rect();
            if i == first {
                r.max.x = mirrored_cursor(galley, a).left();
            }
            if i == last {
                r.min.x = mirrored_cursor(galley, b).left();
            }
            p.rect_filled(
                r.translate(origin),
                0.,
                ui.visuals().selection.bg_fill.gamma_multiply(0.4),
            );
        }
    }
    response.changed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_does_not_reverse_lines_or_split_joined_marks() {
        let text = "هذه أول جملة من النص";
        let rows = wrap(text, 9., |s| s.graphemes(true).count() as f32);
        assert!(rows[0].starts_with("هذه"));
        assert_eq!(rows.concat(), text);
        assert_eq!(
            wrap("مَرْ", 1., |s| s.graphemes(true).count() as f32),
            ["مَ", "رْ"]
        );
    }

    #[test]
    fn shaped_wrapped_rows_keep_source_char_indices_and_click_direction() {
        let ctx = egui::Context::default();
        clip_ui::ui_ext::configure_workbench_style(&ctx);
        clip_ui::test_support::run_ui(&ctx, Default::default(), |ui| {
            let text = "أنا أحب الموسيقى. هذا يوم جميل أصدقائي الـ23 هنا. مشينا بجانب البحيرة يوم الأحد غداً سنلعب الموسيقى مجدداً\n\nاردو 123";
            let g = layout(ui, text, 490.);
            assert!(g.rows.len() > 3);
            assert_eq!(g.text(), text);
            assert_eq!(g.end().index.0, text.chars().count());
            for row in &g.rows {
                let w: f32 = row.glyphs.iter().map(|g| g.advance_width).sum();
                assert!((w - row.size.x).abs() < 2., "{w} vs {}", row.size.x);
            }
            let first = g.rows[0].rect();
            let start = pointer_cursor(&g, first.right_center().to_vec2());
            assert_eq!(start.index.0, 0);
            let left = pointer_cursor(&g, first.left_center().to_vec2());
            assert!(left.index.0 > 10);
        });
    }

    #[test]
    fn mixed_runs_keep_digits_left_to_right_and_arabic_joined() {
        let mut job = LayoutJob::default();
        append_line(&mut job, "قبل 123 بعد", Color32::WHITE);
        assert_eq!(job.text, " بعد123قبل ");
        assert_eq!(job.sections.len(), 3);
        assert_eq!(
            job.sections[1].format.font_id.family,
            FontFamily::Proportional
        );
    }
}
