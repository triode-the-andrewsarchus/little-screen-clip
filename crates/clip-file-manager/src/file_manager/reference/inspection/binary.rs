//! Class proportions and Shannon entropy share the same file offset axis.
use super::*;
use clip_file_formats::inspection::binary::{CLASSES, Profile};
use egui::{Mesh, Sense, Stroke};

const COLORS: [Color32; 6] = [
    Color32::from_rgb(89, 106, 143),
    Color32::from_rgb(219, 165, 76),
    Color32::from_rgb(50, 174, 150),
    Color32::from_rgb(146, 208, 222),
    Color32::from_rgb(206, 106, 109),
    Color32::from_rgb(156, 120, 211),
];

pub(in crate::file_manager) fn ribbon(ui: &Ui, rect: Rect, profile: &Profile, c: WorkbenchColors) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 0, c.recessed);
    let mut mesh = Mesh::default();
    let mut curve = Vec::with_capacity(profile.windows.len() * 2);
    let x = |offset| {
        rect.left() + rect.width() * (offset as f64 / profile.total.end.max(1) as f64) as f32
    };
    for w in &profile.windows {
        let (left, right) = (x(w.start), x(w.end));
        let y = |entropy: f32| rect.bottom() - 1. - (rect.height() - 2.) * (entropy / 8.);
        curve.push(pos2(left, y(w.boundary_entropy.unwrap_or(w.entropy))));
        curve.push(pos2((left + right) / 2., y(w.entropy)));
        if w.end == profile.total.end {
            curve.push(pos2(right, y(w.entropy)));
        }
        let mut bottom = rect.bottom();
        for (count, color) in w.classes.into_iter().zip(COLORS) {
            if count == 0 {
                continue;
            }
            let top = bottom - rect.height() * (count as f64 / (w.end - w.start) as f64) as f32;
            mesh.add_colored_rect(
                Rect::from_min_max(pos2(left, top), pos2(right, bottom)),
                color,
            );
            bottom = top;
        }
    }
    if !curve.is_empty() {
        p.add(egui::Shape::mesh(mesh));
        p.add(egui::Shape::line(
            curve.clone(),
            Stroke::new(2.8, Color32::from_black_alpha(130)),
        ));
        p.add(egui::Shape::line(curve, Stroke::new(1.4, Color32::WHITE)));
    }
}

pub(super) fn show(
    ui: &mut Ui,
    doc: &Report,
    profile: &Profile,
    height: f32,
    c: WorkbenchColors,
    selected: usize,
) -> Option<usize> {
    ui.horizontal_wrapped(|ui| {
        for (name, color) in CLASSES.into_iter().zip(COLORS) {
            ui.colored_label(color, format!("■ {name}"));
        }
        ui.label("― Entropy (0–8 bits/byte)");
    });
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height * 0.58), Sense::click());
    ribbon(ui, rect, profile, c);
    let base = doc.rows.len() - profile.windows.len();
    let mut clicked = None;
    if let Some(pos) = response.hover_pos() {
        let offset =
            ((pos.x - rect.left()) / rect.width().max(1.) * profile.total.end as f32) as u64;
        let i = profile.windows.partition_point(|w| w.end <= offset);
        if let Some(row) = doc.rows.get(base + i) {
            if response.clicked() {
                clicked = Some(base + i);
            }
            response.on_hover_text(format!("{} · {}\n{}", row.name, row.value, row.detail));
        }
    }
    if let Some(w) = profile.windows.get(selected.wrapping_sub(base)) {
        let x = |v| rect.left() + rect.width() * v as f32 / profile.total.end as f32;
        for at in [w.start, w.end] {
            ui.painter_at(rect)
                .vline(x(at), rect.y_range(), Stroke::new(2., c.text_primary));
        }
    }
    ui.weak("Whole-file frequency by byte  ·  00 – FF  ·  linear scale");
    let (bars, hover) =
        ui.allocate_exact_size(vec2(ui.available_width(), height * 0.26), Sense::hover());
    let p = ui.painter_at(bars);
    p.rect_filled(bars, 2, c.recessed);
    let step = bars.width() / 256.;
    let max = profile.histogram.iter().copied().max().unwrap_or(1).max(1) as f32;
    for (i, &n) in profile.histogram.iter().enumerate() {
        let h = bars.height() * n as f32 / max;
        p.rect_filled(
            Rect::from_min_size(
                pos2(bars.left() + step * i as f32, bars.bottom() - h),
                vec2((step - 0.6).max(1.), h),
            ),
            0,
            c.accent,
        );
    }
    if let Some(pos) = hover.hover_pos() {
        let i = (((pos.x - bars.left()) / step) as usize).min(255);
        hover.on_hover_text(format!("0x{i:02X} · {} bytes", profile.histogram[i]));
    }
    clicked
}
