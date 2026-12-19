use super::super::super::super::{Project, branch::Mode, capture::solve::Map, sampling::Cache};
use super::*;
use clip_optics::{
    archive::Origin,
    lightfield::{Array, Frame, Stack},
};
use std::sync::Arc;

fn calibrated() -> Stack {
    let a = Array {
        count: [2; 2],
        step: [80.; 2],
        ..Default::default()
    };
    let frames = (0..4)
        .map(|i| {
            let [x, y] = a.position(i).map(|v| (v / 80.) as f32);
            let state = [[0.25; 3], [x * 0.25; 3], [y * 0.25; 3], [0.125; 3]];
            Arc::new(
                Frame::stokes([23, 19], Origin::MeasuredFull, None, &false.into(), |_| {
                    state
                })
                .unwrap(),
            )
        })
        .collect();
    Stack::new(a, 1., frames).unwrap()
}

#[test]
fn detector_replay_reads_the_pupil_view_even_when_the_flat_preview_is_black() {
    let mut p = Project::default();
    let cancel = false.into();
    let progress = Progress::default();
    p.scene[0].half = 9.5;
    p.scene[1].half = 20.;
    p.scene[2].half = 9.5;
    let blank = Map::new(
        [23, 19],
        vec![Default::default(); 23 * 19],
        Origin::Generated,
    );
    let mut cache = Cache::new(Arc::new(RgbaImage::new(23, 19)));
    cache.angular = Some(Arc::new(calibrated()));
    let input = cache.input(Some(&blank), None);
    for mode in [Mode::Direct, Mode::Enumerate] {
        p.scene[0].limits.image = mode;
        let pixels = expose(
            &p.scene,
            &p.imaging,
            input,
            Some(550.),
            Quality::Live,
            &cancel,
            &progress,
        )
        .unwrap()
        .pixels;
        for (x, y) in [(11, 9), (6, 5), (14, 15)] {
            let report = readout(
                Request {
                    scene: &p.scene,
                    input,
                    single: Some(550.),
                    quality: Quality::Live,
                    cancel: &cancel,
                    progress: &progress,
                    query: probe::Query { x, y, channel: 1 },
                },
                &p.imaging,
            )
            .unwrap();
            let actual = gamma_u8_from_linear_f32(report.signal as f32);
            assert!(actual > 10 && actual.abs_diff(pixels[(x, y)][1]) <= 1);
            assert!(report.paths.len() >= 4);
            for (_, path) in &report.paths {
                let leg = &path.legs[0];
                let pupil = leg.start + leg.direction * ((160. - leg.start.x) / leg.direction.x);
                let s = leg.light;
                for (measured, expected) in [
                    (s.q / s.i, pupil.z / 80.),
                    (s.u / s.i, pupil.y / 80.),
                    (s.v / s.i, 0.5),
                ] {
                    assert!(
                        (measured - expected).abs() < 2e-6,
                        "{measured} vs {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn moving_the_plate_refocuses_two_virtual_objects_at_the_thin_lens_conjugates() {
    // A pinhole at u sees a point at depth z along a line intersecting
    // the reference plane at x0 - u*z/(D-z). Use two different colors so
    // we can measure the image size of each point independently.
    let array = Array {
        count: [7; 2],
        step: [4.; 2],
        ..Default::default()
    };
    let cancel = false.into();
    let pitch = 0.25;
    let size = [64, 48];
    let object = [(-2.25, -1., 14.), (2.25, 1., -14.)];
    let distance = 140.;
    let frames = (0..array.views())
        .map(|i| {
            let [u, v] = array.position(i);
            Arc::new(
                Frame::rgb(size, &cancel, |k| {
                    let [x, y] = [k % 64, k / 64].map(|j| j as f64 * pitch);
                    let [r, b] = object.map(|(x0, y0, z)| {
                        let dx = x - 31.5 * pitch - x0 + u * z / (distance - z);
                        let dy = y - 23.5 * pitch - y0 + v * z / (distance - z);
                        (-0.5 * (dx * dx + dy * dy) / 0.32f64.powi(2)).exp() as f32
                    });
                    [r, 0., b]
                })
                .unwrap(),
            )
        })
        .collect();
    let stack = Stack::new(array, pitch, frames).unwrap();
    let blank = Map::new(size, vec![Default::default(); 64 * 48], Origin::Generated);
    let mut cache = Cache::new(Arc::new(RgbaImage::new(64, 48)));
    cache.angular = Some(Arc::new(stack));
    let input = cache.input(Some(&blank), None);
    let mut p = Project::default();
    p.scene[0].half = 6.;
    p.scene[1].half = 11.;
    p.scene[2].half = 6.;
    p.imaging.rays = 16;
    let sizes = object.map(|(_, _, z)| {
        let conjugate = (distance - z) * 70. / (distance - z - 70.);
        p.scene[2].pos.x = p.scene[1].pos.x + conjugate;
        let image = expose(
            &p.scene,
            &p.imaging,
            input,
            None,
            Quality::Full,
            &cancel,
            &Progress::default(),
        )
        .unwrap()
        .linear;
        std::array::from_fn::<_, 2, _>(|j| {
            let (x0, y0, _) = object[j];
            let mut flux = 0.;
            let mut radius = 0.;
            for (x, y, pixel) in image.enumerate_pixels() {
                let dx = (x as f64 - 31.5) * pitch - x0 * conjugate / distance;
                let dy = (y as f64 - 23.5) * pitch + y0 * conjugate / distance;
                let power = f64::from(pixel[2 * j]);
                flux += power;
                radius += power * (dx * dx + dy * dy);
            }
            (radius / flux).sqrt()
        })
    });
    for j in 0..2 {
        assert!(
            sizes[j][j] < 0.65 && sizes[1 - j][j] > 1.15,
            "RMS radii in mm {sizes:?}"
        );
    }
}
