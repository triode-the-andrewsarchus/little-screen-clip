//! Elevation profile painting and linked time scrubbing.

use super::super::{
    overlay::{self, Hit},
    timeline::interpolate_instant,
};
use super::Viewer;
use crate::{file_manager::ui::preview_hovered, ui_appearance::WorkbenchColors};
use chrono::{DateTime, Utc};
use little_clip_core::geography::Sample;

impl Viewer {
    pub(super) fn profile_hover(
        &mut self,
        ui: &egui::Ui,
        profile: egui::Rect,
        colors: WorkbenchColors,
    ) -> Option<Option<DateTime<Utc>>> {
        let (hit, time) = self.paint_profile(ui, profile, colors)?;
        if Some(hit) != self.current {
            self.current = Some(hit);
            ui.ctx().request_repaint();
        }
        Some(time)
    }
    fn paint_profile(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        colors: WorkbenchColors,
    ) -> Option<(Hit, Option<DateTime<Utc>>)> {
        let feature = &self.document.features[self.selected];
        let units = self.config.geography.units;
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 3.0, colors.recessed);
        let Some([low, high]) = feature.elevation else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "No supplied elevations",
                egui::TextStyle::Body.resolve(ui.style()),
                colors.text_secondary,
            );
            return None;
        };
        painter.text(
            rect.left_top() + egui::vec2(5.0, 3.0),
            egui::Align2::LEFT_TOP,
            format!(
                "Supplied elevation · {} · {}",
                units.elevation_range(low, high),
                units.distance(feature.distance_m)
            ),
            egui::TextStyle::Small.resolve(ui.style()),
            colors.text_secondary,
        );
        let plot = egui::Rect::from_min_max(
            rect.min + egui::vec2(8.0, 28.0),
            rect.max - egui::vec2(8.0, 8.0),
        );
        let pointer = preview_hovered(ui, plot)
            .then(|| ui.input(|i| i.pointer.hover_pos()))
            .flatten();
        let mut nearest = f32::INFINITY;
        let mut hit = None;
        for (path_index, path) in feature.paths.iter().enumerate() {
            let mut previous = None;
            for (index, sample) in path.iter().enumerate() {
                let Some(value) = sample.point.elevation else {
                    previous = None;
                    continue;
                };
                if sample.profile_break {
                    previous = None;
                }
                let scale = low.abs().max(high.abs()).max(1.0);
                let fraction =
                    (value / scale - low / scale) / (high / scale - low / scale).max(1.0 / scale);
                let position = egui::pos2(
                    plot.left()
                        + plot.width() * (sample.distance_m / feature.distance_m.max(1.0)) as f32,
                    plot.bottom() - plot.height() * fraction as f32,
                );
                if let Some(previous) = previous {
                    painter.line_segment(
                        [previous, position],
                        egui::Stroke::new(2.0_f32, colors.accent),
                    );
                }
                painter.circle_filled(position, 2.0, colors.accent);
                previous = Some(position);
                let candidate = Hit {
                    feature: self.selected,
                    path: path_index,
                    point: index,
                };
                if self.current == Some(candidate) {
                    painter.circle_stroke(position, 5.0, egui::Stroke::new(2.0_f32, colors.focus));
                }
                if let Some(pointer) = pointer {
                    let distance = (position.x - pointer.x).abs();
                    if distance < nearest {
                        nearest = distance;
                        hit = Some(candidate);
                    }
                }
            }
        }
        let hit = hit?;
        let path = &feature.paths[hit.path];
        let time = match pointer {
            Some(pointer) if self.interpolate_gpx && nearest > overlay::SNAP_RADIUS => {
                let position = f64::from((pointer.x - plot.left()) / plot.width());
                profile_segment_time(path, hit.point, position * feature.distance_m.max(1.0))
            }
            _ => path[hit.point].point.instant(),
        };
        Some((hit, time))
    }
}

fn profile_segment_time(path: &[Sample], nearest: usize, position: f64) -> Option<DateTime<Utc>> {
    let sample = &path[nearest];
    let (from, to) = if position < sample.distance_m {
        (path.get(nearest.checked_sub(1)?)?, sample)
    } else {
        (sample, path.get(nearest + 1)?)
    };
    let span = to.distance_m - from.distance_m;
    if to.profile_break
        || from.point.elevation.is_none()
        || to.point.elevation.is_none()
        || span <= 0.0
    {
        return None;
    }
    let t = (position - from.distance_m) / span;
    if !(0.0..=1.0).contains(&t) {
        return None;
    }
    Some(interpolate_instant(
        from.point.instant()?,
        to.point.instant()?,
        t,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::geography::Document;

    #[test]
    fn elevation_scrub_interpolates_only_inside_a_contiguous_dated_segment() {
        let gpx = br#"<gpx xmlns="http://www.topografix.com/GPX/1/1"><trk><trkseg>
            <trkpt lat="0" lon="0"><ele>10</ele><time>2024-04-08T16:00:00Z</time></trkpt>
            <trkpt lat="0" lon="1"><ele>30</ele><time>2024-04-08T18:00:00Z</time></trkpt>
            <trkpt lat="0" lon="2"><ele>20</ele></trkpt>
            </trkseg></trk></gpx>"#;
        let mut document = Document::gpx(gpx).unwrap();
        let path = &mut document.features[0].paths[0];
        let middle = path[0].distance_m.midpoint(path[1].distance_m);
        for nearest in [0, 1] {
            assert_eq!(
                profile_segment_time(path, nearest, middle)
                    .unwrap()
                    .to_rfc3339(),
                "2024-04-08T17:00:00+00:00"
            );
        }
        let undated = path[1].distance_m.midpoint(path[2].distance_m);
        assert!(profile_segment_time(path, 1, undated).is_none());
        path[1].profile_break = true;
        assert!(profile_segment_time(path, 1, middle).is_none());
    }
}
