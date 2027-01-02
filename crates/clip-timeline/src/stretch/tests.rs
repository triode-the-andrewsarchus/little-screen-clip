use super::*;
use std::f64::consts::TAU;

const RATE: u32 = 48_000;
const TONE_HZ: f64 = 440.0;

fn tone(frames: usize, phase: f64) -> Vec<f32> {
    (0..frames)
        .map(|i| (TAU * TONE_HZ * i as f64 / f64::from(RATE) + phase).sin() as f32)
        .collect()
}

fn estimate_frequency(samples: &[f32]) -> f64 {
    let crossings: Vec<_> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
        .map(|(i, pair)| i as f64 - f64::from(pair[0] / (pair[1] - pair[0])))
        .collect();
    (crossings.len() - 1) as f64 * f64::from(RATE) / (crossings.last().unwrap() - crossings[0])
}

#[test]
fn duration_and_pitch_are_independent() {
    let input = tone(24_001, 0.0);
    let cancel = AtomicBool::new(false);
    for (stretch, cents, expected_hz) in [
        (1.6, 0.0, 440.0),
        (1.0, -1200.0, 220.0),
        (0.8, 1200.0, 880.0),
        (1.2, 1200.0, 880.0),
    ] {
        let output = transform(&[&input], RATE, stretch, cents, &cancel).unwrap();
        let samples = &output[0];
        assert_eq!(
            samples.len(),
            (input.len() as f64 * stretch).round() as usize
        );
        let actual_hz = estimate_frequency(&samples[samples.len() / 4..samples.len() * 3 / 4]);
        assert!(
            (actual_hz - expected_hz).abs() < 3.0,
            "measured {actual_hz} Hz"
        );
    }
}

#[test]
fn stereo_preserves_relative_phase() {
    let left = tone(24_001, 0.0);
    let right = tone(24_001, TAU / 4.0);
    let output = transform(&[&left, &right], RATE, 1.3, 1200.0, &AtomicBool::new(false)).unwrap();
    let period = f64::from(RATE) / 880.0;
    let quarter_period = (period / 4.0).round() as usize;
    let start = output[0].len() / 4;
    let end = output[0].len() * 3 / 4;
    let right = &output[1][start..end];
    let left = &output[0][start + quarter_period..end + quarter_period];
    let energy = |samples: &[f32]| samples.iter().map(|x| x * x).sum::<f32>();
    let dot = left.iter().zip(right).map(|(l, r)| l * r).sum::<f32>();
    let correlation = dot / (energy(left) * energy(right)).sqrt();
    assert!(correlation > 0.97, "stereo correlation {correlation}");
}

#[test]
fn transient_times_follow_the_duration_ratio() {
    let mut input = vec![0.0; 48_000];
    input[0] = 1.0;
    input[24_000] = -1.0;
    input[47_999] = 1.0;
    for stretch in [0.125, 0.8, 1.3] {
        let output = transform(&[&input], RATE, stretch, 200.0, &AtomicBool::new(false)).unwrap();
        let samples = &output[0];
        for source in [0, 24_000, 47_999] {
            let expected = (source as f64 * stretch).round() as usize;
            let near = &samples[expected.saturating_sub(96)..(expected + 96).min(samples.len())];
            let peak = near.iter().copied().map(f32::abs).reduce(f32::max).unwrap();
            assert!(
                peak > 0.015,
                "peak {peak} near frame {expected} at ratio {stretch}"
            );
        }
    }
}

#[test]
fn identity_preserves_samples() {
    let samples = [-2.0, -0.0, 0.4, 1.8];
    let output = transform(&[&samples], RATE, 1.0, 0.0, &AtomicBool::new(false)).unwrap();
    let bits = |samples: &[f32]| samples.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&output[0]), bits(&samples));
}

#[test]
fn handles_empty_and_sub_window_inputs() {
    let cancel = AtomicBool::new(false);
    let empty = transform(&[&[], &[]], RATE, 1.5, -300.0, &cancel).unwrap();
    assert_eq!(empty, vec![Vec::<f32>::new(); 2]);

    let mut input = [0.0; 240];
    input[120] = 1.0;
    let output = transform(&[&input], RATE, 0.125, 500.0, &cancel).unwrap();
    assert_eq!(output[0].len(), 30);
    assert!(output[0][15].abs() > 0.05);

    let output = transform(&[&[0.125]], RATE, 0.125, 0.0, &cancel).unwrap();
    assert_eq!(output[0], [0.125]);
}

#[test]
fn an_all_silent_clip_stays_silent() {
    let input = vec![0.0; 12_000];
    let output = transform(&[&input], RATE, 3.2, 900.0, &AtomicBool::new(false)).unwrap();
    assert!(output[0].iter().all(|&s| s == 0.0));
}

#[test]
fn rejects_invalid_requests_and_excessive_work() {
    let cancel = AtomicBool::new(false);
    assert!(transform(&[&[], &[1.0]], RATE, 1.0, 0.0, &cancel).is_err());
    assert!(transform(&[&[f32::INFINITY]], RATE, 1.0, 0.0, &cancel).is_err());
    assert!(transform(&[&[0.1]], RATE, f64::NAN, 0.0, &cancel).is_err());
    assert!(transform(&[&[0.1]], RATE, 1.0, f64::INFINITY, &cancel).is_err());
    assert!(transform(&[&[0.1]], 0, 1.0, 15.0, &cancel).is_err());
    let input = vec![0.0; 1_000_000];
    assert!(transform(&[input.as_slice(); 8], RATE, 8.0, 0.0, &cancel).is_err());
}

#[test]
fn rejects_cancelled_work() {
    let error = transform(&[&[0.5]], RATE, 1.3, 500.0, &AtomicBool::new(true)).unwrap_err();
    assert!(error.contains("cancelled"));
}
