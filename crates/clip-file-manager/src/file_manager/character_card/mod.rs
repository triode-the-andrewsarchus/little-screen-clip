//! Strip and read-only inspector for portraits with embedded character data.
mod foil;
#[cfg(test)]
mod tests;
mod viewer;
pub(super) use viewer::{Prepared, Viewer};

use crate::ui_appearance::WorkbenchColors;
use clip_file_formats::character_card::Summary;
use egui::{
    Align2, Color32, FontId, Galley, Id, LayerId, Order, Painter, Rect, TextureHandle, Ui, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::sync::Arc;

fn elided(p: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(1.0));
    p.layout_job(job)
}

pub(super) fn strip(
    ui: &Ui,
    body: Rect,
    texture: Option<&TextureHandle>,
    card: &Summary,
    colors: WorkbenchColors,
) -> Rect {
    let p = ui
        .painter()
        .with_clip_rect(body.expand(4.).intersect(ui.clip_rect()));
    let h = body.height().min(body.width() / foil::ASPECT);
    let size = vec2(h * foil::ASPECT, h);
    let art = Rect::from_min_size(body.min + vec2(3., 0.), size);
    if let Some(texture) = texture {
        foil::paint(&p, art, texture, &card.name, vec2(-0.26, -0.03));
    }
    let text = Rect::from_min_max(pos2(art.right() + 14., body.top()), body.max);
    if text.width() > 32. {
        let p = p.with_clip_rect(text.intersect(p.clip_rect()));
        strip_details(&p, text, card, colors);
    }
    art
}

fn strip_details(p: &Painter, r: Rect, card: &Summary, c: WorkbenchColors) {
    let badge = if r.width() > 340. {
        format!("AI CARD  ·  {}", card.spec)
    } else {
        card.spec.to_owned()
    };
    let label = p.layout_no_wrap(badge, FontId::monospace(11.0), c.link);
    let plate = Rect::from_min_size(r.min, label.size() + vec2(12., 5.));
    p.rect_filled(plate, 4., c.link.gamma_multiply(0.11));
    p.galley(plate.min + vec2(6., 2.5), label, c.link);
    let mut title = format!("  {}", card.name);
    if !card.creator.is_empty() {
        title.push_str(&format!("   ·   {}", card.creator));
    }
    if !card.version.is_empty() {
        title.push_str(&format!("   ·   {}", card.version));
    }
    let name = elided(
        p,
        &title,
        FontId::proportional(15.),
        c.text_primary,
        r.right() - plate.right(),
    );
    p.galley(
        plate.right_center() - vec2(0., name.size().y * 0.5),
        name,
        c.text_primary,
    );
    let bottom_line = r.height() >= 56.0;
    if r.height() > 36.0 {
        let line = elided(
            p,
            &card.description,
            FontId::proportional(13.),
            c.text_secondary,
            r.width(),
        );
        let top = if bottom_line {
            r.center().y - line.size().y * 0.5
        } else {
            plate.bottom() + 2.
        };
        p.galley(pos2(r.left(), top), line, c.text_secondary);
    }
    if bottom_line {
        let message = if card.greetings == 1 {
            "greeting"
        } else {
            "greetings"
        };
        let lore = if card.lore == 1 { "entry" } else { "entries" };
        let stats = format!("{} {message}  ·  {} lore {lore}", card.greetings, card.lore);
        let rect = p.text(
            r.left_bottom() - vec2(0., 2.),
            Align2::LEFT_BOTTOM,
            stats,
            FontId::proportional(12.),
            c.text_secondary,
        );
        let mut x = rect.right() + 13.;
        for tag in &card.tags {
            let tag = p.layout_no_wrap(tag.to_owned(), FontId::proportional(12.), c.text_primary);
            let size = tag.size() + vec2(14., 4.);
            if x + size.x > r.right() {
                break;
            }
            let rect = Rect::from_min_size(pos2(x, r.bottom() - size.y), size);
            p.rect_filled(rect, 7., c.raised);
            p.galley(rect.min + vec2(7., 2.), tag, c.text_primary);
            x = rect.right() + 6.;
        }
    }
}

/// Draw on the passive tooltip layer, without capturing clicks meant for the row.
pub(super) fn popout(
    ui: &Ui,
    anchor: Rect,
    identity: uuid::Uuid,
    card: &Summary,
    texture: &TextureHandle,
    seconds: f32,
) {
    let id = Id::unique(("foil-card", identity));
    let screen = ui.ctx().content_rect().shrink(14.);
    let h = (screen.height() * 0.73)
        .min(screen.width() * 0.84 / foil::ASPECT)
        .min(422.);
    if h < anchor.height() {
        return;
    }
    let size = vec2(h * foil::ASPECT, h);
    let bounds = screen.shrink2(size * 0.12);
    let target = clip_ui::ui_ext::clamp_overlay_rect(anchor.center() - size * 0.5, size, bounds);
    let progress = (seconds / 0.16).clamp(0., 1.);
    let lift = 1. - (1. - progress).powi(3);
    if progress < 1. {
        ui.ctx().request_repaint();
    }
    let rect = Rect::from_center_size(
        anchor.center().lerp(target.center(), lift),
        anchor.size() + (target.size() - anchor.size()) * lift,
    );
    let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, id));
    foil::paint(
        &painter,
        rect,
        texture,
        &card.name,
        foil::tilt(ui, anchor, id),
    );
}
