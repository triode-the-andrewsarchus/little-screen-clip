//! Schematic dipole field lines, in units of the body's mean radius.
use super::{Body, EARTH, Id, sunlight};
use eframe::egui::{self, Color32, Rect, Shape, Stroke};
use little_clip_core::geography::basemap::{
    GlobeCamera,
    perspective::{Perspective, coordinates, unit},
};

// Use the axis end above the rotational equator regardless of polarity.
// Longitudes are representative, particularly for the two ice giants.
pub(in crate::file_manager::geography) fn pole(id: Id) -> Option<[f64; 3]> {
    let (tilt, lon) = match id {
        199 => (0., 0.),
        EARTH => (9.4, -72.),
        503 => (10., -20.),
        599 => (9.6, -200.),
        699 => (0.01, 0.),
        799 => (59., -53.),
        899 => (47., -289.),
        _ => return None,
    };
    Some(unit(90. - tilt, lon))
}

#[derive(Clone, Copy)]
pub(in crate::file_manager::geography) struct Layers {
    pub auroras: bool,
    pub field: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self {
            auroras: true,
            field: false,
        }
    }
}

impl Layers {
    pub(in crate::file_manager::geography) fn controls(
        &mut self,
        ui: &mut egui::Ui,
        id: Id,
        camera: &GlobeCamera,
    ) {
        let globe = camera.globe_blend() > 0.99;
        if matches!(id, EARTH | 599 | 699 | 799 | 899) || (id == 503 && globe) {
            ui.checkbox(&mut self.auroras, "Auroras").on_hover_text(
                if id==EARTH {"Show modeled polar lights on the Natural map and globe with Day and night enabled."}
                else {"Show modeled auroras in false color with Day and night enabled."}
            );
        }
        if globe && pole(id).is_some() {
            ui.checkbox(&mut self.field,"Magnetosphere").on_hover_text(
                "Show schematic magnetic field lines. Flow stretches the night side. Tilt is approximate. Line spacing and extent are illustrative."
            );
        }
    }
}

struct Field {
    axis: [f64; 3],
    sun: [f64; 3],
}

impl Field {
    fn point(&self, meridian: [f64; 3], apex: f64, lat: f64) -> [f64; 3] {
        // Dipole field lines obey r = L cos²(latitude). Bend the outer
        // portion downstream, leaving the two footpoints fixed.
        let (s, c) = lat.sin_cos();
        let r = apex * c * c;
        let bend = 0.56 * (r - 1.).max(0.).powf(1.3);
        std::array::from_fn(|i| r * (self.axis[i] * s + meridian[i] * c) - self.sun[i] * bend)
    }
}

pub(in crate::file_manager::geography) fn paint(
    ui: &egui::Ui,
    rect: Rect,
    body: &Body,
    camera: &GlobeCamera,
    day: f64,
) {
    let Some(axis) = pole(body.id) else { return };
    if camera.globe_blend() < 0.99 {
        return;
    }
    let radius = body.radius.unwrap_or(1.) * 1000.;
    let pose = Perspective::new(camera, rect.size().into(), radius);
    let painter = ui.painter_at(rect);
    let field = Field {
        axis,
        sun: body
            .surface_axes(day)
            .to_surface(sunlight(body, day).0.map(f64::from)),
    };
    let (lat, lon) = coordinates(axis);
    let a = unit(lat - 90., lon);
    let b = unit(0., lon + 90.);
    for j in 0..10 {
        let (s, c) = (j as f64 * std::f64::consts::TAU / 10.).sin_cos();
        let meridian = std::array::from_fn(|i| c * a[i] + s * b[i]);
        for apex in [1.28_f64, 1.85, 2.95, 4.8] {
            let stop = (1. / apex.sqrt()).acos();
            let mut points = Vec::new();
            let stroke = Stroke::new(1., Color32::from_rgba_unmultiplied(111, 214, 244, 80));
            for k in 0..=96 {
                let p = field.point(meridian, apex, stop * (k as f64 / 48. - 1.));
                let (lat, lon) = coordinates(p);
                let height = (p.iter().map(|v| v * v).sum::<f64>().sqrt() - 1.) * radius;
                if let Some(xy) = pose
                    .project(lat, lon, height)
                    .filter(|v| v.iter().all(|x| x.abs() < 1e6))
                {
                    points.push(rect.min + egui::Vec2::from(xy));
                } else if !points.is_empty() {
                    painter.add(Shape::line(std::mem::take(&mut points), stroke));
                }
            }
            if points.len() > 1 {
                painter.add(Shape::line(points, stroke));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_footpoints_stay_on_surface_as_the_tail_bends() {
        let field = Field {
            axis: [0., 0., 1.],
            sun: [1., 0., 0.],
        };
        let lat = 0.5_f64.acos();
        let end = field.point([1., 0., 0.], 4., lat);
        assert!((end[0] - 0.5).abs() < 1e-9);
        assert!(field.point([-1., 0., 0.], 4., 0.)[0] < -4.);
        assert!(pole(499).is_none());
    }
}
