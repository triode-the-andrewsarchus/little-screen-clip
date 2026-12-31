use super::*;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

const WIDTH: usize = 64;
const FILL: [u8; 3] = [69, 154, 233];
const LINE: [u8; 3] = [247, 110, 91];

fn reference(image: &mut Pixmap, [a, b, c]: [Point; 3]) {
    let mut path = PathBuilder::new();
    path.move_to(a.0, a.1);
    path.line_to(b.0, b.1);
    path.line_to(c.0, c.1);
    path.close();
    let path = path.finish().unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(FILL[0], FILL[1], FILL[2], 235);
    image.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    paint.set_color_rgba8(LINE[0], LINE[1], LINE[2], 220);
    image.stroke_path(
        &path,
        &paint,
        &Stroke {
            width: 1.2,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
}

#[test]
fn small_faces_and_joins_track_the_vector_renderer_on_painted_pixels() {
    for triangle in [
        [(5., 4.), (44., 12.), (15., 51.)],
        [(51., 17.), (31., 22.), (26., 7.)],
        [(12.5, 31.25), (60., 32.), (27., 32.8)],
        [(-4., 25.), (53., 33.), (17., 78.)],
        [(62., 62.), (72., 60.), (57., 29.)],
        [(16.1, 23.35), (15.8, 22.1), (17.2, 25.4)],
    ] {
        let mut expected = Pixmap::new(WIDTH as u32, WIDTH as u32).unwrap();
        reference(&mut expected, triangle);
        let mut actual = vec![[0; 4]; WIDTH * WIDTH];
        Raster::new(&mut actual, WIDTH)
            .unwrap()
            .triangle(triangle, FILL, LINE);

        check_pixels(&actual, &expected);
    }
}

fn check_pixels(actual: &[[u8; 4]], expected: &Pixmap) {
    // Count only the union of painted pixels. A large blank background
    // must never hide a missing edge or an empty preview.
    let mut error = 0;
    let mut painted = 0;
    let mut peak = 0;
    for (pixel, target) in actual.iter().zip(expected.data().as_chunks::<4>().0) {
        if pixel[3] == 0 && target[3] == 0 {
            continue;
        }
        painted += 1;
        for i in 0..4 {
            let delta = pixel[i].abs_diff(target[i]);
            error += usize::from(delta);
            peak = peak.max(delta);
        }
    }
    assert!(
        painted > 0 && error <= painted * 4 * 3 && peak <= 60,
        "{error} total error on {painted} pixels, max {peak}"
    );
}

#[test]
fn independent_edges_match_path_strokes_including_clipping_and_short_segments() {
    let mut expected = Pixmap::new(WIDTH as u32, WIDTH as u32).unwrap();
    let mut actual = vec![[0; 4]; WIDTH * WIDTH];
    let mut raster = Raster::new(&mut actual, WIDTH).unwrap();
    let mut paint = Paint::default();
    paint.set_color_rgba8(LINE[0], LINE[1], LINE[2], 255);
    let stroke = Stroke {
        width: 1.2,
        ..Default::default()
    };
    for (a, b) in [
        ((-9., 8.), (25., 27.)),
        ((62., 40.), (3., 62.)),
        ((33.2, 24.8), (33.2, 14.)),
        ((18., 15.25), (41., 15.25)),
        ((8., 53.), (8.2, 53.6)),
        ((67., -3.), (3., 67.)),
    ] {
        raster.segment(a, b, LINE);
        let mut pen = PathBuilder::new();
        pen.move_to(a.0, a.1);
        pen.line_to(b.0, b.1);
        expected.stroke_path(
            &pen.finish().unwrap(),
            &paint,
            &stroke,
            Transform::identity(),
            None,
        );
    }
    raster.segment((20., 20.), (20., 20.), LINE);
    raster.segment((f32::NAN, 1.), (1., f32::INFINITY), LINE);
    check_pixels(&actual, &expected);
}

#[test]
fn winding_and_clip_order_leave_no_stale_coverage() {
    let [a, b, c] = [(56., 3.), (4., 15.), (40.5, 58.2)];
    let mut expected = vec![[35, 12, 48, 255]; WIDTH * WIDTH];
    let mut pixels = expected.clone();
    Raster::new(&mut expected, WIDTH)
        .unwrap()
        .triangle([a, b, c], FILL, LINE);
    let mut raster = Raster::new(&mut pixels, WIDTH).unwrap();
    for (x, y) in [(-100., 0.), (100., 0.), (0., -100.), (0., 100.)] {
        raster.triangle([a, b, c].map(|(u, v)| (u + x, v + y)), FILL, LINE);
    }
    raster.triangle([a, c, b], FILL, LINE);
    assert!(expected == pixels);
    assert_eq!(pixels[0], [35, 12, 48, 255]);
    assert_ne!(pixels[25 * WIDTH + 25], pixels[0]);
}

#[test]
fn overlapping_translucent_edges_preserve_premultiplied_alpha_and_painter_order() {
    let mut pixels = vec![[0; 4]; WIDTH * WIDTH];
    let mut raster = Raster::new(&mut pixels, WIDTH).unwrap();
    let face = [(-7., 20.), (29.5, 58.), (65., 9.)];
    raster.triangle(face, LINE, FILL);
    raster.triangle(face, FILL, LINE);
    assert!(pixels.iter().all(|p| p[..3].iter().all(|&c| c <= p[3])));
    assert!(pixels.iter().any(|p| p[3] > 0 && p[3] < 120));
    let center = pixels[25 * WIDTH + 25];
    assert!(center[2] > center[0] && center[3] >= 253);
}

#[test]
fn tiny_targets_degenerate_triangles_and_nonfinite_coordinates_are_safe() {
    assert!(Raster::new(&mut [], 0).is_none());
    assert!(Raster::new(&mut [[0; 4]; 3], 2).is_none());
    let mut pixel = [[0; 4]; 1];
    let mut raster = Raster::new(&mut pixel, 1).unwrap();
    for x in [0., 0.01, f32::NAN, f32::INFINITY, f32::MAX] {
        raster.triangle([(0., 0.), (x, 0.), (0., x)], FILL, LINE);
    }
    assert_eq!(pixel[0], [0; 4]);
    Raster::new(&mut pixel, 1)
        .unwrap()
        .triangle([(-9., -9.), (0.5, 9.), (9., -9.)], FILL, LINE);
    assert_eq!(pixel[0][3], 235);
}
