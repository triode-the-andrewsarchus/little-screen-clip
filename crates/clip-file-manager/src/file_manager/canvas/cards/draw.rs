use super::*;
use egui::{Color32, FontId, Stroke, StrokeKind};

impl Card {
    pub(in crate::file_manager::canvas) fn paint(
        &self,
        ui: &mut Ui,
        rect: Rect,
        palette: &AppPalette,
        maps: &mut files::geography::Strips,
    ) {
        let c = WorkbenchColors::from_palette(palette);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 3., c.recessed);
        if rect.width() < 12. || rect.height() < 8. {
            return;
        }
        let rect = rect.shrink(3.);
        match self {
            Self::Workflow(graph, texture) => {
                let mut body = rect;
                if let Some(tex) = texture {
                    let size = tex.resolution_vec2();
                    let fit = size * (rect.height() / size.y).min(rect.width() * 0.4 / size.x);
                    painter.image(
                        tex.id(),
                        Rect::from_min_size(rect.min, fit),
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    body.min.x += fit.x + 4.;
                }
                files::reference::graph(ui, body, graph, c)
            }
            Self::Character(card, portrait) => {
                files::character_card::strip(ui, rect, Some(portrait), card, c);
            }
            Self::Record(record) => record.paint(ui, rect, c),
            Self::License(matched) => {
                painter.text(
                    rect.min,
                    egui::Align2::LEFT_TOP,
                    &matched.template.title,
                    FontId::proportional(15.),
                    c.text_primary,
                );
                files::license_strip::paint(
                    ui,
                    rect.shrink2(vec2(0., 12.)).translate(vec2(0., 12.)),
                    c,
                    *matched,
                );
            }
            Self::Sheet(sheet) => {
                clip_studios::spreadsheet_view::paint_sheet_corner(ui, rect, sheet, palette)
            }
            Self::Board(board) => {
                let scene = &board.scene;
                scene.paint(ui, rect, scene.fit(rect), c, None, None);
            }
            Self::Analysis(timeline) => analysis(ui, rect, timeline, c),
            Self::Base(summary) => files::bases::show_list(ui, rect, summary, c),
            Self::Map(map) => map.paint_map(ui, rect, maps, c),
            Self::Samples(regions) => samples(&painter, rect, regions, palette),
            Self::Code(lines) => {
                let size = (rect.width() / 40.).clamp(7., 16.);
                for (i, line) in lines.iter().enumerate() {
                    let at = rect.min + vec2(0., (size + 2.) * i as f32);
                    if at.y >= rect.bottom() {
                        break;
                    }
                    let job = line.layout(&FontId::monospace(size), c.text_secondary, palette);
                    painter.galley(at, painter.layout_job(job), c.text_primary);
                }
            }
            Self::Wave(peaks, colors) => {
                let step = rect.width() / peaks.len() as f32;
                for (i, peak) in peaks.iter().enumerate() {
                    let center = rect.left_center() + vec2(step * (i as f32 + 0.5), 0.);
                    let half = vec2(0., (peak * rect.height() * 0.45).max(0.75));
                    let color = colors
                        .get(i)
                        .map(|&[r, g, b]| Color32::from_rgb(r, g, b))
                        .unwrap_or(c.accent);
                    painter.line_segment(
                        [center - half, center + half],
                        Stroke::new(step.max(1.), color),
                    );
                }
            }
            Self::Label(text) => painter.galley(
                rect.min,
                painter.layout(
                    text.clone(),
                    FontId::proportional(13.),
                    c.text_primary,
                    rect.width(),
                ),
                c.text_primary,
            ),
        }
    }
}

fn analysis(
    ui: &Ui,
    rect: Rect,
    session: &files::signal_view::session::Timeline,
    c: WorkbenchColors,
) {
    let painter = ui.painter_at(rect);
    let span = &session.span;
    let domain = session.recordings.iter().fold(span.clone(), |d, (_, r)| {
        d.start.min(r.start)..d.end.max(r.end)
    });
    let width = domain.end - domain.start;
    if !width.is_finite() || width <= 0. {
        return;
    }
    let x = |t: f64| rect.left() + ((t - domain.start) / width) as f32 * rect.width();
    let count = session.recordings.len();
    painter.text(
        rect.left_top(),
        egui::Align2::LEFT_TOP,
        format!("{count} recordings · {} equations", session.equations),
        FontId::proportional(13.),
        c.text_primary,
    );
    let top = rect.top() + 20.;
    if top >= rect.bottom() {
        return;
    }
    let row = ((rect.bottom() - top) / count.max(1) as f32).min(32.);
    let area = Rect::from_min_max(pos2(x(span.start), top), pos2(x(span.end), rect.bottom()));
    painter.rect_filled(area, 1., c.accent.gamma_multiply(0.18));
    for (i, (label, range)) in session.recordings.iter().enumerate() {
        let y = top + row * (i + 1) as f32;
        painter.rect_filled(
            Rect::from_min_max(
                pos2(x(range.start), y - (row * 0.4).min(6.)),
                pos2(x(range.end), y),
            ),
            1.,
            c.accent,
        );
        if row >= 22. {
            painter.text(
                pos2(rect.left(), y - row),
                egui::Align2::LEFT_TOP,
                label,
                FontId::proportional(11.),
                c.text_secondary,
            );
        }
    }
}

// Horizontal pitch, vertical velocity. Stacked regions remain distinguishable
// even when an instrument has several recordings per key.
fn samples(
    p: &egui::Painter,
    rect: Rect,
    regions: &[little_clip_core::multisample::Region],
    palette: &AppPalette,
) {
    let lo = regions.iter().map(|r| r.key[0]).min().unwrap_or(0);
    let hi = regions.iter().map(|r| r.key[1]).max().unwrap_or(127);
    let step = rect.width() / (1. + f32::from(hi) - f32::from(lo)).max(1.);
    for region in regions {
        let [left, right] = region
            .key
            .map(|key| rect.left() + f32::from(key.saturating_sub(lo)) * step);
        let [bottom, top] = region
            .velocity
            .map(|v| rect.bottom() - f32::from(v) * rect.height() / 128.);
        let cell = Rect::from_min_max(
            pos2(left, top - rect.height() / 128.),
            pos2(right + step, bottom),
        );
        let (r, g, b) = palette.midi_note_color(0, 0, 1, region.root, 100);
        p.rect_filled(cell, 1., Color32::from_rgb(r, g, b));
        p.rect_stroke(
            cell,
            1.,
            Stroke::new(1., Color32::from_black_alpha(120)),
            StrokeKind::Inside,
        );
    }
}
