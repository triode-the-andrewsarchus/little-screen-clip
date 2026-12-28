//! Mission tracks use heliocentric AU. The Earth chart instead uses local km.
use super::super::spacecraft::{Model, ModelSlot};
use super::{Mark, Projection, System, gpu, map_camera, mission, paint_label};
use clip_geography::solar::{
    AU_KM, SUN, body,
    missions::{MISSIONS, Mission, Tracks},
    position_au,
};
use egui::{Color32, Painter, Pos2, Rect, Response, Stroke, Vec2};
use std::{path::Path, sync::Arc};

pub(super) fn relative(point: [f64; 3], center: i32, day: f64) -> Option<[f64; 3]> {
    if center == SUN {
        return Some(point);
    }
    let origin = position_au(body(center)?, day);
    Some(std::array::from_fn(|i| (point[i] - origin[i]) * AU_KM))
}

pub(super) struct Chart<'a> {
    pub tracks: &'a Tracks,
    pub projection: Projection,
    pub day: f64,
    pub center: i32,
    pub distant: bool,
    pub show_hubble: bool,
}

impl Chart<'_> {
    fn point(&self, mission: &Mission) -> Option<[f64; 3]> {
        if !self.show_hubble && mission.code == super::super::missions::HUBBLE {
            return None;
        }
        let rows = self.tracks.get(&mission.code)?;
        let point = mission.position(rows, self.day)?;
        if self.distant && point[0].hypot(point[1]).hypot(point[2]) < 6. {
            return None;
        }
        relative(point, self.center, self.day)
    }

    // Match the chart's enlarged planet symbols at close zoom. Only one
    // resolved symbol is uploaded, irrespective of the number of visible paths.
    pub fn paint_nearest(
        &self,
        ui: &egui::Ui,
        rect: Rect,
        bodies: &[Mark],
        slot: &mut ModelSlot,
        root: &Path,
    ) -> Option<(i32, f32)> {
        let km_per_point = if self.center == SUN { AU_KM } else { 1. } / self.projection.scale;
        let radius = (1100. / km_per_point.sqrt()).min(39.) as f32;
        if radius < 8. {
            return None;
        }
        let (m, p) = MISSIONS
            .iter()
            .filter_map(|m| {
                let (p, d) = self.projection.project(self.point(m)?);
                (rect.contains(p) && !occulted(p, d, bodies) && !unresolved(p, bodies))
                    .then_some((m, p))
            })
            .min_by(|a, b| {
                a.1.distance_sq(rect.center())
                    .total_cmp(&b.1.distance_sq(rect.center()))
            })?;
        let model = slot.get(ui.ctx(), root, m.model)?;
        symbol(ui, rect, p, model, mission::initial_camera(m), radius);
        Some((m.code, radius))
    }

    pub fn paint(
        &self,
        painter: &Painter,
        response: &Response,
        bodies: &[Mark],
        occupied: &mut Vec<Rect>,
        selected: Option<(i32, f32)>,
    ) -> Option<&'static Mission> {
        let mut hits = Vec::new();
        let mut hover = None;
        for m in MISSIONS {
            let Some(position) = self.point(m) else {
                continue;
            };
            let (point, depth) = self.projection.project(position);
            if !painter.clip_rect().contains(point) {
                continue;
            }
            let size = selected.filter(|(code, _)| *code == m.code).map(|(_, r)| r);
            let focus = size.is_some();
            if occulted(point, depth, bodies)
                || (!focus
                    && (unresolved(point, bodies)
                        || hits.iter().any(|p: &Pos2| p.distance(point) < 8.)))
            {
                continue;
            }
            hits.push(point);
            let tint = Color32::from_rgb(118, 232, 229);
            let label = paint_label(
                painter,
                point,
                size.unwrap_or(3.),
                short_name(m),
                tint,
                occupied,
            );
            let active = response.hover_pos().is_some_and(|p| {
                p.distance(point) < size.unwrap_or(3.).max(7.)
                    || label.is_some_and(|r| r.contains(p))
            });
            if active {
                hover = Some(m);
            }
            if !focus {
                let r = if active { 4.5 } else { 3. };
                painter.circle_filled(point, r + 1., Color32::from_rgb(8, 20, 31));
                painter.circle_stroke(point, r, Stroke::new(1.5, tint));
            }
            occupied.push(Rect::from_center_size(point, Vec2::splat(10.)));
        }
        hover
    }
}

pub(super) fn symbol(
    ui: &egui::Ui,
    rect: Rect,
    point: Pos2,
    model: Arc<Model>,
    mut view: gpu::spacecraft::View,
    radius: f32,
) {
    view.pan = point - rect.center();
    view.zoom = 2. * radius / rect.size().min_elem();
    let _ = gpu::spacecraft::paint(ui, rect, model, view);
}

// Keep selected spacecraft visible at overview scales, while allowing
// resolved bodies to eclipse even a selected spacecraft during playback.
pub(super) fn occulted(point: Pos2, depth: f64, bodies: &[Mark]) -> bool {
    bodies.iter().any(|b| {
        b.physical_radius >= 7. && depth >= b.depth && b.point.distance(point) <= b.physical_radius
    })
}

fn unresolved(point: Pos2, bodies: &[Mark]) -> bool {
    bodies
        .iter()
        .any(|b| b.physical_radius < 7. && b.point.distance(point) < b.radius + 4.)
}

fn short_name(m: &Mission) -> &'static str {
    match m.model {
        "hubble" => "Hubble",
        "webb" => "JWST",
        "roman" => "Roman",
        "parker" => "Parker",
        _ => m.name,
    }
}

impl System {
    pub(super) fn probe_input(&mut self, response: &Response, mission: &'static Mission) {
        response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        let zoom = mission.code != super::super::missions::HUBBLE
            && map_camera::scroll_zoom(response) > 1.;
        if response.clicked() || zoom {
            if let Some(state) = self.mission.as_mut().filter(|s| s.code() == mission.code) {
                state.reset_model();
            } else {
                self.select_mission(mission);
            }
            if zoom && let Some(state) = &mut self.mission {
                state.approach();
            }
            response.ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clip_geography::solar::EARTH;

    #[test]
    fn an_orbiting_telescope_can_transit_and_be_eclipsed() {
        let center = Pos2::new(300., 200.);
        let earth = [Mark::new(body(EARTH).unwrap(), (center, 0.), true, 0.01)];
        assert!(!occulted(center, -70., &earth));
        assert!(occulted(center, 70., &earth));
        assert!(!occulted(center + Vec2::new(68., 0.), 1., &earth));
        assert!(!unresolved(center, &earth));
    }
}
