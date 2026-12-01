//! City labels, map scales, and the elevation color legend.

use super::{detail, map_camera, radiation};
use crate::ui_appearance::WorkbenchColors;
use little_clip_core::geography::{
    Sample,
    basemap::{BasemapAssets, GlobeCamera, oilslick_color},
    units::Units,
};
use std::sync::Arc;

pub(super) fn paint_cities(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    camera: &GlobeCamera,
    assets: &BasemapAssets,
    offset: f32,
    (label_limit, detail_tiles): (
        usize,
        &[(
            little_clip_core::geography::basemap::tiles::TileId,
            Arc<detail::Tile>,
        )],
    ),
    draped: Option<map_camera::Draped<'_>>,
) {
    // Natural Earth Populated Places: >= 250k at globe zoom, revealing all towns on close zoom, biggest first
    let min_pop = if camera.zoom < 3.0 {
        250_000
    } else if camera.zoom < 8.0 {
        50_000
    } else {
        0
    };
    let mut occupied: Vec<egui::Rect> = Vec::new();
    for city in &assets.cities {
        if city.pop_max < min_pop {
            break;
        }
        let Some([px, py]) = (match draped {
            Some(pose) => pose.project(city.lat, city.lon),
            None => camera.project(city.lat, city.lon, rect.width(), rect.height()),
        }) else {
            continue;
        };
        let pos = egui::pos2(rect.left() + px + offset, rect.top() + py);
        if !rect.contains(pos) {
            continue;
        }
        let cell = little_clip_core::geography::basemap::tiles::TileId::at(
            detail::LEVEL,
            city.lat,
            city.lon,
        );
        if detail_tiles
            .iter()
            .any(|(id, tile)| *id == cell && tile.has_settlements())
        {
            continue;
        }
        let font_size = if city.pop_max >= 1_000_000 {
            13.5
        } else {
            12.0
        };
        let galley = ui.fonts_mut(|f| {
            f.layout_no_wrap(
                city.name.clone(),
                egui::FontId::proportional(font_size),
                egui::Color32::from_rgb(248, 250, 252),
            )
        });
        let label_pos = pos + egui::vec2(6.0, -galley.size().y * 0.5);
        let pill_rect =
            egui::Rect::from_min_size(label_pos, galley.size()).expand2(egui::vec2(4.0, 1.5));
        let box_rect = pill_rect.expand(4.0);
        if occupied.iter().any(|r| r.intersects(box_rect)) {
            continue;
        }
        occupied.push(box_rect);
        painter.circle_filled(pos, 3.0, egui::Color32::from_rgb(255, 214, 96));
        painter.circle_stroke(
            pos,
            3.0,
            egui::Stroke::new(1.0_f32, egui::Color32::from_black_alpha(180)),
        );
        painter.rect_filled(pill_rect, 3.0, egui::Color32::from_black_alpha(150));
        painter.galley(label_pos, galley, egui::Color32::from_rgb(248, 250, 252));
        if occupied.len() >= label_limit {
            break;
        }
    }
}

pub(super) fn paint_scale_and_contour_overlay(
    ui: &egui::Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    camera: &GlobeCamera,
    contour_interval_m: Option<f32>,
    local_elev_range: [f32; 2],
    units: Units,
    moon: bool,
) {
    use little_clip_core::geography::basemap::perspective::Perspective;

    let size = [rect.width(), rect.height()];
    let radius_m = if moon {
        map_camera::MOON_RADIUS_M
    } else {
        map_camera::EARTH_RADIUS_M
    };
    let meters_per_px = (moon || camera.orbit.active())
        .then(|| Perspective::new(camera, size, radius_m).meters_per_pixel())
        .flatten()
        .filter(|scale| *scale > 0.0)
        .unwrap_or_else(|| radius_m / camera.scale_px(size[0], size[1]).max(1.0));
    let target_m = meters_per_px * 110.0;
    let (nice_m, scale_label) = units.scale_bar(target_m);
    let bar_w = (nice_m / meters_per_px) as f32;

    let mut text = scale_label;
    if let Some(interval) = contour_interval_m {
        text.push_str(&format!(
            "  ·  Contour: {} (index {})  ·  Elev: {}",
            units.elevation(interval as f64),
            units.elevation(interval as f64 * 5.0),
            units.elevation_range(local_elev_range[0] as f64, local_elev_range[1] as f64)
        ));
    }
    let galley = map_badge_text(ui, text);
    let box_w = (bar_w + galley.size().x + 26.0).min(rect.width() - 20.0);
    let box_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 10.0, rect.bottom() - 32.0),
        egui::vec2(box_w, 22.0),
    );
    painter.rect_filled(box_rect, 4.0, egui::Color32::from_black_alpha(165));
    let bar_y = box_rect.center().y + 2.0;
    let bar_x0 = box_rect.left() + 8.0;
    let bar_x1 = bar_x0 + bar_w;
    let stroke = egui::Stroke::new(2.0_f32, egui::Color32::from_rgb(244, 246, 250));
    painter.line_segment(
        [egui::pos2(bar_x0, bar_y), egui::pos2(bar_x1, bar_y)],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(bar_x0, bar_y - 4.0),
            egui::pos2(bar_x0, bar_y + 1.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            egui::pos2(bar_x1, bar_y - 4.0),
            egui::pos2(bar_x1, bar_y + 1.0),
        ],
        stroke,
    );
    painter.galley(
        egui::pos2(bar_x1 + 8.0, box_rect.center().y - galley.size().y * 0.5),
        galley,
        egui::Color32::from_rgb(244, 246, 250),
    );
}

fn map_badge_text(ui: &egui::Ui, text: String) -> Arc<egui::Galley> {
    ui.fonts_mut(|fonts| {
        fonts.layout_no_wrap(
            text,
            egui::FontId::proportional(11.5),
            egui::Color32::from_rgb(244, 246, 250),
        )
    })
}

pub(super) fn paint_oilslick_legend(ui: &mut egui::Ui, colors: WorkbenchColors, units: Units) {
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let bar = egui::Rect::from_min_max(
        rect.min + egui::vec2(4.0, 4.0),
        egui::pos2(
            (rect.right() - 190.0).max(rect.left() + 80.0),
            rect.bottom() - 4.0,
        ),
    );
    let steps = 64usize;
    let step_w = bar.width() / steps as f32;
    for i in 0..steps {
        let elev = if i < 4 {
            0.0
        } else {
            ((i - 4) as f32 / (steps - 4) as f32) * 3500.0
        };
        let [r, g, b] = oilslick_color(elev, 0.9);
        let seg = egui::Rect::from_min_size(
            egui::pos2(bar.left() + i as f32 * step_w, bar.top()),
            egui::vec2(step_w + 0.5, bar.height()),
        );
        painter.rect_filled(seg, 0.0, egui::Color32::from_rgb(r, g, b));
    }
    painter.text(
        egui::pos2(bar.right() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        format!(
            "Oilslick: {} cycle + sea-level break",
            units.elevation(500.0)
        ),
        egui::TextStyle::Small.resolve(ui.style()),
        colors.text_secondary,
    );
}

pub(super) fn show_position(ui: &egui::Ui, name: &str, sample: &Sample) {
    egui::Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        egui::Id::unique("geographic-position"),
        egui::PopupAnchor::Pointer,
    )
    .show(|ui| {
        ui.label(name);
        ui.label(format!("{:.6}, {:.6}", sample.point.lat, sample.point.lon));
        radiation::show_reading(ui, &sample.point);
    });
}
