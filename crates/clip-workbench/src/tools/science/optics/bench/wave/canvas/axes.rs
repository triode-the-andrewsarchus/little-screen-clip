//! Gesture geometry lives on the physical pupil. The axis glyphs use the
//! last completed field, so they stay registered to its colors during edits.
use super::*;
use clip_optics::relay::polarized::Orientation;

pub(super) fn steerable(s: &Settings, view: View) -> bool {
    view == View::PupilAxes
        && matches!(
            s.polarized.pupil.pattern.orientation,
            Orientation::Azimuth | Orientation::Grating
        )
}

pub(super) fn drag(s: &mut Settings, origin: [f64; 2], pos: [f64; 2]) {
    let p = &mut s.polarized.pupil.pattern;
    let bounded = |v: [f64; 2]| v.map(|x| x.clamp(-1e5, 1e5));
    match p.orientation {
        Orientation::Azimuth => p.center_mm = bounded(pos),
        Orientation::Grating => {
            let (dx, dy) = (pos[0] - origin[0], pos[1] - origin[1]);
            if dx != 0. || dy != 0. {
                p.center_mm = bounded(origin);
                p.period_mm = dx.hypot(dy).clamp(1e-6, 1e5);
                p.direction_deg = dy.atan2(dx).to_degrees();
            }
        }
        _ => {}
    }
}

pub(super) fn overlay(p: &egui::Painter, map: Map, r: &ResultSet) {
    let (Some(element), Some(mask)) = (r.patterned, r.plane(Plane::Mask)) else {
        return;
    };
    let axis = element.axes(mask.field());
    let visible = map.rect.intersect(p.clip_rect());
    if !visible.is_positive() {
        return;
    }
    // Sample the visible viewport even when zoomed into a large grid.
    let nx = (visible.width() / 27.).round().max(1.) as usize;
    let ny = (visible.height() / 27.).round().max(1.) as usize;
    for y in 0..ny {
        for x in 0..nx {
            let center = visible.lerp_inside(vec2(
                (x as f32 + 0.5) / nx as f32,
                (y as f32 + 0.5) / ny as f32,
            ));
            let i = display::nearest(map.grid, map.point(center));
            let [_, q, u, _] = axis(i);
            if q.hypot(u) < 0.01 {
                continue;
            }
            let arm = Vec2::angled(-0.5 * u.atan2(q) as f32) * 6.5;
            let points = [center - arm, center + arm];
            p.line_segment(points, (3.5, Color32::from_black_alpha(175)));
            p.line_segment(points, (1.6, Color32::WHITE));
        }
    }
    let pattern = element.pattern;
    let start = map.pos(pattern.center_mm);
    match pattern.orientation {
        Orientation::Grating => {
            let direction = Vec2::angled(pattern.direction_deg.to_radians() as f32);
            let end = start + direction * (map.scale() * pattern.period_mm as f32);
            p.line_segment([start, end], (3.5, Color32::BLACK));
            p.line_segment([start, end], (1.7, GOLD));
            p.circle_filled(start, 3., GOLD);
            p.circle_stroke(end, 4., (1.6, GOLD));
        }
        Orientation::Azimuth => {
            p.circle_stroke(start, 6., (3.6, Color32::BLACK));
            p.circle_stroke(start, 6., (1.8, GOLD));
        }
        _ => {}
    }
}

pub(in super::super) fn hint(s: &Settings) -> &'static str {
    match s.polarized.pupil.pattern.orientation {
        Orientation::Azimuth => "Drag on Pupil axes to move the center.",
        Orientation::Grating => "Drag on Pupil axes to set one period and its direction.",
        Orientation::Drawing => {
            "Paint phase on Pupil axes. An offset of 90° turns the local axis by 45°."
        }
        Orientation::Uniform => "Choose a pattern to vary the eigenaxes across the Fourier plane.",
    }
}
