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
