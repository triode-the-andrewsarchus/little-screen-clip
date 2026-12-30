//! A short round-ended trace is a capsule. At thumbnail scale its whole
//! bounding box can be smaller than the path stroker's setup work. Sample
//! those pixels directly. Longer traces and complex primitives stay in Skia.
use super::PcbPrim;
use tiny_skia::{Pixmap, Point, Transform};

const MAX_BOX: usize = 80;

pub(super) fn paint(
    pixmap: &mut Pixmap,
    prim: &PcbPrim,
    color: [u8; 4],
    transform: Transform,
    min_stroke: f64,
) -> bool {
    let (a, b, radius) = match prim {
        PcbPrim::Segment { a, b, width, .. } if a != b => {
            (a, b, width.max(min_stroke).max(0.01) * 0.5)
        }
        PcbPrim::Circle {
            center,
            radius,
            fill: true,
            stroke: 0.,
            ..
        } => (center, center, radius.abs().max(min_stroke * 0.4)),
        _ => return false,
    };
    let transform_point = |&[x, y]: &[f64; 2]| {
        let mut p = Point::from_xy(x as f32, y as f32);
        transform.map_point(&mut p);
        p
    };
    let a = transform_point(a);
    let b = transform_point(b);
    let r = radius as f32 * transform.sx.abs();
    if !a.is_finite() || !b.is_finite() || !r.is_finite() {
        return false;
    }
    let width = pixmap.width() as usize;
    let height = pixmap.height() as usize;
    let left = ((a.x.min(b.x) - r).floor() as usize).min(width);
    let right = ((a.x.max(b.x) + r).ceil() as usize).min(width);
    let top = ((a.y.min(b.y) - r).floor() as usize).min(height);
    let bottom = ((a.y.max(b.y) + r).ceil() as usize).min(height);
    if right == left || top == bottom {
        return true;
    }
    if (right - left) * (bottom - top) > MAX_BOX {
        return false;
    }
    let delta = b - a;
    let inv = 1. / (delta.x * delta.x + delta.y * delta.y).max(f32::MIN_POSITIVE);
    let pixels = pixmap.data_mut();
    for y in top..bottom {
        let line = &mut pixels[4 * (width * y + left)..4 * (width * y + right)];
        for (i, pixel) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let x = (left + i) as f32 - a.x;
            let y = y as f32 - a.y;
            let samples = coverage(x, y, delta, inv, r * r);
            if samples > 0 {
                blend(pixel, color, samples);
            }
        }
    }
    true
}

fn coverage(x: f32, y: f32, d: Point, inv: f32, radius_sq: f32) -> u32 {
    let mut inside = 0;
    for sy in [0.125, 0.375, 0.625, 0.875] {
        let py = y + sy;
        for sx in [0.125, 0.375, 0.625, 0.875] {
            let px = x + sx;
            let t = ((px * d.x + py * d.y) * inv).clamp(0., 1.);
            let dx = px - t * d.x;
            let dy = py - t * d.y;
            inside += u32::from(dx * dx + dy * dy <= radius_sq);
        }
    }
    inside
}

// Source-over with a straight source color and premultiplied destination.
fn blend(pixel: &mut [u8; 4], [r, g, b, a]: [u8; 4], samples: u32) {
    let alpha = (u32::from(a) * samples + 8) / 16;
    for (dst, src) in pixel.iter_mut().zip([r, g, b, 255]) {
        *dst = ((u32::from(src) * alpha + u32::from(*dst) * (255 - alpha) + 127) / 255) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PcbLayerBucket, draw_pcb_prim};
    use super::*;
    const LAYER: PcbLayerBucket = PcbLayerBucket::FrontCopper;

    fn segment(a: [f64; 2], b: [f64; 2], width: f64) -> PcbPrim {
        PcbPrim::Segment {
            layer: LAYER,
            a,
            b,
            width,
        }
    }

    #[test]
    fn tiny_traces_keep_round_ends_and_stay_close_to_path_coverage() {
        let cases = [
            segment([1., 2.5], [8., 2.5], 1.),
            segment([0., 1.], [4., 6.], 1.2),
            segment([-10., 2.], [5., 2.], 1.4),
            segment([5.2, 8.9], [5.2, 5.2], 2.5),
            PcbPrim::Circle {
                layer: LAYER,
                center: [4.1, 4.6],
                radius: 1.6,
                fill: true,
                stroke: 0.,
            },
        ];
        for shape in cases {
            let mut compact = Pixmap::new(10, 10).unwrap();
            let mut full = compact.clone();
            let xf = Transform::from_row(1., 0., 0., -1., 0., 10.);
            let color = [202, 12, 65, 204];
            assert!(paint(&mut compact, &shape, color, xf, 0.9));
            draw_pcb_prim(&mut full, &shape, color, xf, 0.9, false);
            let area = |pix: &Pixmap| {
                pix.pixels()
                    .iter()
                    .map(|p| u32::from(p.alpha()))
                    .sum::<u32>()
            };
            assert!(area(&compact) > 0);
            let delta: u32 = compact
                .pixels()
                .iter()
                .zip(full.pixels())
                .map(|(a, b)| u32::from(a.alpha().abs_diff(b.alpha())))
                .sum();
            assert!(
                delta < area(&full) / 4,
                "{shape:?} · delta {delta} of {}",
                area(&full)
            );
        }
    }

    #[test]
    fn clipping_and_fallback_leave_unpainted_pixels_untouched() {
        let mut pix = Pixmap::new(64, 64).unwrap();
        let xf = Transform::identity();
        assert!(paint(
            &mut pix,
            &segment([-8., 0.], [-4., 4.], 1.),
            [255; 4],
            xf,
            1.
        ));
        assert!(!paint(
            &mut pix,
            &segment([0., 0.], [64., 64.], 2.),
            [255; 4],
            xf,
            1.
        ));
        assert!(pix.data().iter().all(|&b| b == 0));
        let mut pixel = [0; 4];
        blend(&mut pixel, [255, 0, 0, 128], 16);
        assert_eq!(pixel, [128, 0, 0, 128]);
        blend(&mut pixel, [0, 255, 0, 255], 8);
        assert_eq!(pixel, [64, 128, 0, 192]);
    }
}
