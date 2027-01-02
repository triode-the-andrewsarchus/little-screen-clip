use super::*;
use std::{f64::consts::TAU, ops::Range, sync::Arc};

const RATE: u32 = 16_000;

fn point(time: f64, rate: f64) -> RatePoint {
    RatePoint { time, rate }
}

#[test]
fn exact_integrals_and_signed_inverse() {
    for (mode, integral) in [
        (Interpolation::Linear, 2. * 2_f64.ln()),
        (Interpolation::Log, 1. / 2_f64.ln()),
    ] {
        let curve = TimeWarp::new(mode, &[point(-1., 1.), point(1., 2.)]).unwrap();
        assert!((curve.wall_duration(-1., 1.) - integral).abs() < 1e-14);
        assert_eq!(curve.wall_at(0.), 0.);
        assert_eq!(curve.source_at(0.), 0.);
        for i in -500..=500 {
            let source = f64::from(i) / 137.;
            assert!((curve.source_at(curve.wall_at(source)) - source).abs() < 2e-14);
        }
    }
}

#[test]
fn jumps_are_right_continuous_and_endpoints_hold() {
    let curve = TimeWarp::new(
        Interpolation::Log,
        &[
            point(-1., 0.5),
            point(0., 0.5),
            point(0., 2.),
            point(1., 2.),
        ],
    )
    .unwrap();
    assert_eq!(curve.rate_at(-2.), 0.5);
    assert_eq!(curve.rate_at(0.), 2.);
    assert_eq!(curve.rate_at(2.), 2.);
    assert_eq!(curve.wall_at(-3.), -6.);
    assert_eq!(curve.wall_at(3.), 1.5);
    assert_eq!(curve.source_at(-6.), -3.);
    assert_eq!(curve.source_at(1.5), 3.);
}

#[test]
fn serde_round_trip_validates_curve_without_persisting_cache() {
    let curve = TimeWarp::new(Interpolation::Linear, &[point(-7., 0.2), point(1., 3.)]).unwrap();
    let document = serde_json::to_string(&curve).unwrap();
    assert!(!document.contains("knots"));
    assert_eq!(serde_json::from_str::<TimeWarp>(&document).unwrap(), curve);
    assert!(serde_json::from_str::<TimeWarp>(&document.replace("0.2", "0.0")).is_err());
    assert!(TimeWarp::new(Interpolation::Log, &[point(3., 1.), point(0., 2.)]).is_err());
    let near_flat = TimeWarp::new(
        Interpolation::Log,
        &[point(-2., 1.), point(2., 1. + f64::EPSILON)],
    )
    .unwrap();
    assert!((near_flat.source_at(near_flat.wall_at(1.25)) - 1.25).abs() < 2e-14);
}

fn tone(start: i64, output: &mut [[f32; 2]]) -> Result<(), String> {
    for (i, frame) in output.iter_mut().enumerate() {
        let t = (start + i as i64) as f64 / f64::from(RATE);
        *frame = [(TAU * 440. * t).sin() as f32, (TAU * 720. * t).cos() as f32];
    }
    Ok(())
}

fn read(curve: Arc<TimeWarp>, range: Range<i64>, chunk: usize) -> Vec<[f32; 2]> {
    let mut engine = Resampler::new(curve, RATE, RATE, range).unwrap();
    let length = engine.output_len() as usize;
    let mut output = vec![[9.; 2]; length + 43];
    let mut actual = 0;
    for block in output.chunks_mut(chunk) {
        let made = engine.read(block, tone).unwrap();
        actual += made;
        if made < block.len() {
            break;
        }
    }
    assert_eq!(actual, length);
    assert_eq!(output[length..], [[9.; 2]; 43]);
    assert_eq!(engine.read(&mut [[9.; 2]; 6], tone).unwrap(), 0);
    output.truncate(length);
    output
}

#[test]
fn constant_warp_changes_pitch_and_drains_to_exact_duration() {
    let curve = Arc::new(TimeWarp::new(Interpolation::Log, &[point(0., 2.)]).unwrap());
    let output = read(curve, 0..i64::from(RATE), 211);
    assert_eq!(output.len(), RATE as usize / 2);
    let interior = &output[800..output.len() - 800];
    let crossings = interior
        .windows(2)
        .filter(|w| w[0][0] < 0. && w[1][0] >= 0.)
        .count();
    let hz = crossings as f64 * f64::from(RATE) / interior.len() as f64;
    assert!((hz - 880.).abs() < 4., "{hz}");
    assert!(output[output.len() - 48..].iter().any(|x| x[0].abs() > 0.2));
}

#[test]
fn varying_warp_is_repeatable_across_output_partitions_and_seeks() {
    let curve = Arc::new(
        TimeWarp::new(
            Interpolation::Linear,
            &[
                point(-0.5, 1.2),
                point(0., 0.55),
                point(0.6, 1.75),
                point(1., 1.),
            ],
        )
        .unwrap(),
    );
    let range = -3_217..11_302;
    let a = read(curve.clone(), range.clone(), 371);
    let b = read(curve.clone(), range.clone(), 17);
    assert_eq!(a, b);
    let mut engine = Resampler::new(curve.clone(), RATE, RATE, 0..200).unwrap();
    engine.read(&mut [[0.; 2]; 100], tone).unwrap();
    engine.seek(range.clone()).unwrap();
    assert!((engine.source_time() - range.start as f64 / f64::from(RATE)).abs() < 1e-14);
    let mut restarted = vec![[0.; 2]; a.len()];
    assert_eq!(engine.read(&mut restarted, tone).unwrap(), a.len());
    assert_eq!(a, restarted);
}

#[test]
fn identity_has_exact_stereo_samples_at_negative_positions() {
    let curve = Arc::new(TimeWarp::default());
    let original = read(curve, -1_401..999, 301);
    let mut expected = vec![[0.; 2]; 2_400];
    tone(-1_401, &mut expected).unwrap();
    assert_eq!(original, expected);
}

#[test]
fn audacity_pcm_schedule_matches_direct_source_packet_filtering() {
    let curve = Arc::new(
        TimeWarp::new(
            Interpolation::Log,
            &[point(0., 1.2), point(0.8, 0.58), point(1.4, 1.16)],
        )
        .unwrap(),
    );
    let mut input = vec![[0.; 2]; 25_418];
    tone(0, &mut input).unwrap();
    let mut engine =
        AudacityResampler::new(curve.clone(), RATE, RATE, 0..input.len() as i64, 2.).unwrap();
    let mut rendered = Vec::new();
    let mut chunk = [[0.; 2]; 379];
    loop {
        let n = engine.read(&mut chunk, tone).unwrap();
        rendered.extend_from_slice(&chunk[..n]);
        if n < chunk.len() {
            break;
        }
    }
    use soxr::{Soxr, format::Stereo};
    let mut filter = Soxr::<Stereo<f32>>::variable_rate(2., 1.).unwrap();
    let mut stock = vec![[0.; 2]; 80_000];
    let mut frames = 0;
    for (i, packet) in input.chunks(1024).enumerate() {
        let start = (i * 1024) as f64 / f64::from(RATE);
        let end = (i * 1024 + packet.len()) as f64 / f64::from(RATE);
        let ratio = (end - start) / curve.wall_duration(start, end);
        filter.set_io_ratio(ratio, 0).unwrap();
        let progress = filter.process(packet, &mut stock[frames..]).unwrap();
        assert_eq!(progress.input_frames, packet.len());
        frames += progress.output_frames;
    }
    frames += filter.drain(&mut stock[frames..]).unwrap();
    assert_eq!(rendered, stock[..frames]);
}
