use super::{Frame, ImageThumbnail, Point, Recording, Topic};
use glam::{Quat, Vec3};
use tiny_skia::{Color, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Project into a unit square with a fixed center and scale across rotations.
pub fn project(points: &[Point], yaw: f32, pitch: f32) -> Vec<([f32; 2], [u8; 3])> {
    let mut low = Vec3::splat(f32::INFINITY);
    let mut high = -low;
    for p in points {
        let v = Vec3::from(p.xyz);
        low = low.min(v);
        high = high.max(v);
    }
    let center = (low + high) * 0.5;
    let extent = (high - low).length().max(1e-6);
    if !extent.is_finite() || !center.is_finite() {
        return Vec::new();
    }
    let turn = Quat::from_rotation_x(pitch) * Quat::from_rotation_z(yaw);
    points
        .iter()
        .filter_map(|point| {
            let v = turn * ((Vec3::from(point.xyz) - center) / extent);
            v.is_finite().then_some((
                [(v.x + 0.5).clamp(0., 1.), (0.5 - v.y).clamp(0., 1.)],
                point.color,
            ))
        })
        .collect()
}

pub(super) fn poster(recording: &Recording) -> Option<ImageThumbnail> {
    let t = recording.topics.get(recording.primary)?;
    let mut pixmap = Pixmap::new(320, 180)?;
    pixmap.fill(Color::from_rgba8(18, 28, 40, 255));
    match t.samples.iter().find_map(|m| m.frame.as_ref()) {
        Some(Frame::Image(img)) => return Some(img.clone()),
        Some(Frame::Points(points)) => {
            for ([x, y], rgb) in project(points, 0., 0.) {
                let x = 70 + (x * 178.) as usize;
                let y = (y * 178.) as usize;
                let start = (y * 320 + x) * 4;
                for at in [start, start + 4, start + 1280, start + 1284] {
                    if let Some(px) = pixmap.data_mut().get_mut(at..at + 3) {
                        px.copy_from_slice(&rgb);
                    }
                }
            }
        }
        None => lanes(recording, t, &mut pixmap),
    }
    Some(ImageThumbnail {
        width: 320,
        height: 180,
        premultiplied_rgba: pixmap.take(),
    })
}

fn lanes(r: &Recording, topic: &Topic, pixmap: &mut Pixmap) {
    let traces: Vec<_> = if !topic.fields.is_empty() {
        (0..topic.fields.len().min(4))
            .map(|i| (topic, Some(i)))
            .collect()
    } else {
        r.topics.iter().take(6).map(|topic| (topic, None)).collect()
    };
    let h = 166. / traces.len().max(1) as f32;
    let duration = r.interval[1].saturating_sub(r.interval[0]).max(1) as f64;
    for (lane, (t, field)) in traces.into_iter().enumerate() {
        let top = 7. + lane as f32 * h;
        let line = |i: usize| field.and_then(|f| t.samples[i].value(f));
        let (lo, hi) = (0..t.samples.len())
            .filter_map(line)
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| {
                (a.min(v), b.max(v))
            });
        let mut path = PathBuilder::new();
        let mut pen = false;
        for (i, s) in t.samples.iter().enumerate() {
            let x = 8. + 304. * ((s.time - r.interval[0]) as f64 / duration) as f32;
            if let Some(v) = line(i) {
                let f = if hi > lo && (hi - lo).is_finite() {
                    ((v - lo) / (hi - lo)) as f32
                } else {
                    0.5
                };
                let y = top + 3. + (1. - f) * (h - 6.);
                if !pen {
                    path.move_to(x, y);
                    pen = true;
                }
                path.line_to(x + 0.8, y);
            } else if field.is_none() {
                path.move_to(x, top + 3.);
                path.line_to(x, top + h - 3.);
            }
        }
        if let Some(path) = path.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(87 + (lane as u8) * 24, 208, 220 - lane as u8 * 21, 255);
            pixmap.stroke_path(
                &path,
                &paint,
                &Stroke {
                    width: 1.8,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }
}
