use super::{
    filesystem::Entry,
    ui::{ListColumns, information_strip},
};
use crate::ui_appearance::WorkbenchColors;
use clip_file_formats::license::{Match, Quality};
use egui::{Align2, FontId, Rect, Ui, pos2, vec2};

pub(super) fn show(
    ui: &mut Ui,
    row: Rect,
    entry: &Entry,
    columns: Option<ListColumns>,
    colors: WorkbenchColors,
    matched: &Match,
) {
    let license = matched.template;
    let detail = match matched.quality {
        Quality::Exact => license.title.clone(),
        Quality::Formatting => format!("{} · formatting differs", license.title),
        Quality::Notice => format!("{} template · compare notice", license.title),
        Quality::Similar(percent) => format!("{percent}% phrase overlap"),
    };
    let rect = information_strip(ui, row, entry, &detail, columns, colors);
    paint(ui, rect, colors, matched);
}

pub(super) fn paint(ui: &Ui, rect: Rect, colors: WorkbenchColors, matched: &Match) {
    let license = matched.template;
    if !rect.is_positive() {
        return;
    }
    let width = rect.width() / 3.;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4., colors.recessed);
    if matches!(matched.quality, Quality::Similar(_)) {
        let origin = rect.min + vec2(10., 4.);
        painter.text(
            origin,
            Align2::LEFT_TOP,
            format!("Closest template · {}", license.title),
            FontId::proportional(14.),
            colors.warning,
        );
        painter.text(
            origin + vec2(0., 20.),
            Align2::LEFT_TOP,
            "Text differs. Open License to compare changes.",
            FontId::proportional(13.),
            colors.text_primary,
        );
        return;
    }
    let notice = matches!(matched.quality, Quality::Notice);
    let rect = if notice {
        let heading = matched.saved_notice.as_deref().map(|text| {
            painter.layout_no_wrap(
                format!("Template only · Saved notice · {text}"),
                FontId::proportional(13.),
                colors.warning,
            )
        });
        let at = rect.min + vec2(4., 1.);
        let Some(heading) = heading.filter(|g| g.size().x + 8. <= rect.width()) else {
            painter.text(
                at,
                Align2::LEFT_TOP,
                "Notice differs. Open License to compare.",
                FontId::proportional(13.),
                colors.warning,
            );
            return;
        };
        painter.galley(at, heading, colors.warning);
        if rect.height() < 50. {
            return;
        }
        Rect::from_min_max(rect.min + vec2(0., 18.), rect.max)
    } else {
        rect
    };
    for (i, (title, tint, rules)) in clip_studios::text_editor::license::groups(license, colors)
        .into_iter()
        .enumerate()
    {
        let area = Rect::from_min_size(
            rect.min + vec2(i as f32 * width, 0.),
            vec2(width - 3., rect.height()),
        );
        let p = painter.with_clip_rect(area);
        p.rect_filled(
            Rect::from_min_size(area.min, vec2(3., area.height())),
            2.,
            tint,
        );
        let at = area.min + vec2(10., 4.);
        p.text(
            at,
            Align2::LEFT_TOP,
            format!("{title} · {}", rules.len()),
            FontId::proportional(13.),
            colors.text_primary,
        );
        let details = if rules.is_empty() {
            "None listed".into()
        } else {
            rules.join("  ·  ")
        };
        let galley = p.layout(
            details,
            FontId::proportional(12.),
            colors.text_secondary,
            (width - 20.).max(1.),
        );
        p.galley(pos2(at.x, at.y + 19.), galley, colors.text_secondary);
    }
}
