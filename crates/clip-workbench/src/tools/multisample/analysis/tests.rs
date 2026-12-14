use super::*;
use std::f32::consts::TAU;

const RATE: u32 = 48_000;
fn tone(rate: u32, hz: f32, start: usize, end: usize) -> Vec<Frame> {
    (0..end + frames(rate, 120))
        .map(|i| {
            if !(start..end).contains(&i) {
                return [0.; 2];
            }
            let phase = (TAU as f64 * hz as f64 * (i - start) as f64 / rate as f64)
                .rem_euclid(TAU as f64) as f32;
            [
                0.55 * phase.sin() + 0.1 * (phase * 2.).sin(),
                0.4 * (phase + 0.6).cos(),
            ]
        })
        .collect()
}
fn hiss(n: usize, mut seed: u32) -> Vec<Frame> {
    let mut sample = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        0.012 * (seed as i32 as f32 / i32::MAX as f32)
    };
    (0..n).map(|_| [sample(), sample()]).collect()
}
fn mix(a: &[Frame], b: &[Frame]) -> Vec<Frame> {
    a.iter()
        .zip(b)
        .map(|(x, y)| [x[0] + y[0], x[1] + y[1]])
        .collect()
}
fn rms(frames: &[Frame]) -> f32 {
    let [a, b] = power(frames);
    ((a + b) / 2.).sqrt()
}

#[test]
fn trained_gate_tracks_quiet_hold_and_reopens() {
    let noise = hiss(48_000, 99);
    let mut g = Gate::new(RATE, &noise, -70., 100);
    for &frame in &noise {
        g.push(frame);
    }
    assert!(!g.started() && !g.finished());
    let play = |g: &mut Gate, frame: Frame, ms| {
        for _ in 0..frames(RATE, ms) {
            g.push(frame);
        }
    };
    for note in [[0., 0.2], [-0.2, 0.2]] {
        play(&mut g, note, 8);
        assert!(g.started());
        play(&mut g, [0.; 2], 96);
        assert!(!g.finished());
    }
    play(&mut g, [0.; 2], 4);
    assert!(g.finished());
    play(&mut g, [0.25, 0.], 4);
    assert!(!g.finished());
}

#[test]
fn per_channel_floor_preserves_quiet_clean_channel() {
    let mut g = Gate::new(RATE, &[[0.1, 0.]; 128], -54., 100);
    for _ in 0..frames(RATE, 8) {
        g.push([0.1, 0.02]);
    }
    assert!(g.started());
}

#[test]
fn trim_keeps_transient_and_release_without_idle() {
    let mut signal = tone(RATE, 220., 6000, 45000);
    for (i, f) in signal[41000..45000].iter_mut().enumerate() {
        for x in f {
            *x *= 1. - i as f32 / 4000.;
        }
    }
    let idle = hiss(signal.len(), 41);
    let noisy = mix(&signal, &idle);
    for training in [&idle[..], &[][..]] {
        let a = analyze(&noisy, RATE, 57, training).unwrap();
        assert!((5500..=6000).contains(&a.start), "{a:?}");
        assert!((44800..45650).contains(&a.end), "{a:?}");
    }
}

#[test]
fn rejects_silence_and_invalid_inputs() {
    let silence = vec![[0.; 2]; 4096];
    assert!(analyze(&silence, RATE, 69, &[]).is_err());
    assert!(analyze(&[], RATE, 69, &[]).is_err());
    assert!(analyze(&[[f32::NAN; 2]], RATE, 69, &[]).is_err());
    assert!(analyze(&[[1.; 2]], 0, 69, &[]).is_err());
    assert!(denoise(&silence, RATE, &silence, f32::NAN).is_err());
    assert!(denoise(&silence, RATE, &[[0.02; 2]], 1.).is_err());
    let noise = hiss(48000, 4);
    assert!(analyze(&noise, RATE, 69, &noise).is_err());
}

#[test]
fn seamless_loops_across_pitches_and_sample_rates() {
    for (rate, hz, key) in [
        (44100, 110.5, 45),
        (48000, 442., 69),
        (96000, 65.4, 36),
        (48000, 3520., 105),
        (48000, 27.5, 21),
    ] {
        let signal = tone(rate, hz, 0, rate as usize);
        let a = analyze(&signal, rate, key, &[]).unwrap();
        let (from, to) = a.sustain.unwrap_or_else(|| panic!("no loop at {hz} Hz"));
        assert!(a.start < from && from + frames(rate, 150) < to && to < a.end);
        let seam =
            (signal[from][0] - signal[to][0]).abs() + (signal[from][1] - signal[to][1]).abs();
        assert!(seam < 0.02, "{hz} Hz  {seam}  {a:?}");
        let cycles = (to - from) as f32 * hz / rate as f32;
        assert!((cycles.round() - cycles).abs() < 0.01, "{cycles}");
    }
}
#[test]
fn one_shots_and_unrelated_stereo_do_not_get_false_loops() {
    let short = tone(RATE, 440., 0, 6200);
    assert!(analyze(&short, RATE, 69, &[]).unwrap().sustain.is_none());
    let mut pluck = tone(RATE, 440., 0, 60000);
    for (i, f) in pluck.iter_mut().enumerate() {
        for x in f {
            *x *= (-7. * i as f32 / RATE as f32).exp();
        }
    }
    assert!(analyze(&pluck, RATE, 69, &[]).unwrap().sustain.is_none());
    let mut stereo = tone(RATE, 440., 0, 60000);
    for (s, n) in stereo.iter_mut().zip(hiss(60000, 19)) {
        s[1] = n[1] * 60.;
    }
    assert!(analyze(&stereo, RATE, 69, &[]).unwrap().sustain.is_none());
}
#[test]
fn denoise_is_optional_and_keeps_stereo_phase() {
    let noise = hiss(24000, 29);
    let mut signal = tone(RATE, 440., 0, 36000);
    for sample in &mut signal {
        sample[1] = -sample[0];
    }
    assert_eq!(denoise(&signal, RATE, &noise, 0.).unwrap(), signal);
    assert_eq!(denoise(&signal, RATE, &[], 1.).unwrap(), signal);
    let result = denoise(&signal, RATE, &noise, 1.).unwrap();
    assert_eq!(result.len(), signal.len());
    assert!(result.iter().all(|s| (s[0] + s[1]).abs() < 1e-6));
    assert!((rms(&result) / rms(&signal) - 1.).abs() < 0.01);
}

#[test]
fn suppresses_independent_hiss_and_steady_hum() {
    let hum = |n: usize, offset: usize| {
        (0..n)
            .map(|i| {
                let v = 0.02 * (TAU * 60. * (i + offset) as f32 / RATE as f32).sin();
                [v, -v]
            })
            .collect::<Vec<_>>()
    };
    let noise = mix(&hiss(48000, 1), &hum(48000, 0));
    let test = mix(&hiss(48000, 123), &hum(48000, 751));
    let reduced = denoise(&test, RATE, &noise, 1.).unwrap();
    let half = denoise(&test, RATE, &noise, 0.5).unwrap();
    let db = 20. * (rms(&test) / rms(&reduced)).log10();
    println!("Steady noise reduction {db:.1} dB");
    assert!(db > 12. && rms(&reduced) < rms(&half) && rms(&half) < rms(&test));
    let hiss1 = hiss(48000, 4);
    let hiss2 = hiss(48000, 7);
    let filtered = denoise(&hiss2, RATE, &hiss1, 1.).unwrap();
    let hiss_db = 20. * (rms(&hiss2) / rms(&filtered)).log10();
    println!("Independent hiss reduction {hiss_db:.1} dB");
    assert!(hiss_db > 10.);
}

#[test]
#[ignore = "release-mode timing probe"]
fn bench_analysis() {
    use std::time::Instant;
    let noise = hiss(96000, 129);
    let source = tone(RATE, 440., 6000, 96000);
    let take = mix(&source, &hiss(source.len(), 45));
    let mut gate = Gate::new(RATE, &noise, -48., 100);
    let mut times = [Vec::new(), Vec::new(), Vec::new()];
    for _ in 0..11 {
        let start = Instant::now();
        for frame in &take {
            gate.push(*frame);
        }
        std::hint::black_box(&gate);
        times[0].push(start.elapsed());
        let start = Instant::now();
        let result = analyze(&take, RATE, 69, &noise).unwrap();
        assert!(result.sustain.is_some());
        times[1].push(start.elapsed());
        let start = Instant::now();
        std::hint::black_box(denoise(&take, RATE, &noise, 0.75).unwrap());
        times[2].push(start.elapsed());
    }
    for (kind, mut results) in ["gate", "analysis", "denoise"].into_iter().zip(times) {
        results.sort_unstable();
        println!(
            "{kind}  {} frames  median {:?}  min {:?}",
            take.len(),
            results[5],
            results[0]
        );
    }
}

#[test]
fn non_aligned_edges_do_not_lose_impulses() {
    let mut signal = vec![[0.; 2]; 2049];
    signal[0] = [0.7, -0.25];
    signal[2048] = [-0.5, 0.96];
    let noise = vec![[1e-12; 2]; 2048];
    let result = denoise(&signal, RATE, &noise, 1.).unwrap();
    for (a, b) in signal.iter().flatten().zip(result.iter().flatten()) {
        assert!((a - b).abs() < 1e-5);
    }
}

#[test]
fn rejects_dc_as_a_sustain() {
    assert!(
        analyze(&vec![[0.12, -0.06]; 48000], RATE, 60, &[])
            .unwrap()
            .sustain
            .is_none()
    );
}

#[test]
#[ignore = "optimized full keyboard sweep"]
fn keyboard_sweep() {
    let mut detected = 0;
    for key in 0..=127 {
        let hz = 440. * 2f32.powf((key as f32 - 69.) / 12.);
        let signal = tone(RATE, hz, 6000, 78000);
        let a = analyze(&signal, RATE, key, &[]).unwrap();
        if let Some((start, end)) = a.sustain {
            assert!(a.start < start && start < end && end < a.end);
            detected += 1;
        } else {
            println!("No candidate at MIDI {key}");
        }
    }
    println!("Keyboard sweep: {detected} of 128 synthetic tones");
    assert!(detected >= 120);
}
