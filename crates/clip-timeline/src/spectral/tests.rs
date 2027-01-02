use super::*;
use std::f32::consts::TAU;

const RATE: u32 = 48_000;
const WINDOW: usize = 2_048;

fn sample(frame: usize, hz: f32) -> f32 {
    (TAU * hz / RATE as f32 * frame as f32).sin()
}

fn input(frames: usize) -> Vec<[f32; 2]> {
    (0..frames)
        .map(|i| {
            let low = 0.4 * sample(i, 375.);
            let high = 0.3 * sample(i, 1_500.);
            [low + high, low - high]
        })
        .collect()
}

fn mask(action: Action) -> Edit {
    Edit {
        start: 0.125,
        end: 0.375,
        low_hz: 1_350.,
        high_hz: 1_650.,
        brush: Default::default(),
        feather_hz: 75.,
        fade_ms: 4.,
        action,
        enabled: true,
    }
}

fn render(edit: Edit, source: &[[f32; 2]], audition: bool, chunk: usize) -> Vec<[f32; 2]> {
    let mut editor = Editor::new(&[edit], RATE, WINDOW).unwrap();
    editor.set_audition_removed(audition);
    let mut out = source.to_vec();
    out.resize(source.len() + editor.latency(), [0.; 2]);
    for (i, block) in out.chunks_mut(chunk).enumerate() {
        editor.process((chunk * i) as i64, block).unwrap();
    }
    out.split_off(editor.latency())
}

fn amplitude(value: &[[f32; 2]], start: usize, end: usize, hz: f32, channel: usize) -> f32 {
    let projection: f32 = (start..end)
        .map(|i| value[i][channel] * sample(i, hz))
        .sum();
    (2. * projection / (end - start) as f32).abs()
}

#[test]
fn reconstruction_latency_at_start_hops_and_tail() {
    let mut engine = Stft::new(RATE, WINDOW).unwrap();
    let mut original = vec![[0.; 2]; WINDOW * 3 + 91];
    for i in [
        0,
        1,
        WINDOW / 4 - 1,
        WINDOW / 4,
        WINDOW - 1,
        WINDOW,
        WINDOW * 3 + 90,
    ] {
        original[i] = [0.8, -0.3];
    }
    let mut block = original.clone();
    block.resize(original.len() + engine.latency(), [0.; 2]);
    for (i, block) in block.chunks_mut(37).enumerate() {
        engine
            .process(i as i64 * 37 - 129, block, |center, _, _| {
                assert_eq!(center.rem_euclid((WINDOW / 4) as i64), 0);
            })
            .unwrap();
    }
    assert!(block[..WINDOW].iter().flatten().all(|x| x.abs() < 2e-7));
    for (a, b) in original
        .iter()
        .flatten()
        .zip(block[WINDOW..].iter().flatten())
    {
        assert!((a - b).abs() < 2e-6);
    }
}

#[test]
fn delete_isolate_and_repair_respect_the_band() {
    let source = input((RATE / 2) as usize);
    let start = RATE as usize / 5;
    let end = RATE as usize * 3 / 10;
    for action in [Action::Delete, Action::Repair, Action::Isolate] {
        let rendered = render(mask(action), &source, false, 453);
        assert_eq!(rendered[..6000], source[..6000]);
        assert_eq!(rendered[18_000..], source[18_000..]);
        for channel in 0..2 {
            let low = amplitude(&rendered, start, end, 375., channel);
            let high = amplitude(&rendered, start, end, 1_500., channel);
            if action == Action::Isolate {
                assert!(low < 0.002 && (high - 0.3).abs() < 0.003, "{low}, {high}");
            } else {
                assert!((low - 0.4).abs() < 0.003 && high < 0.005, "{low}, {high}");
            }
        }
    }
}

#[test]
fn gain_fade_and_removed_audition_sum_to_input() {
    let source = input((RATE / 2) as usize);
    let edit = Edit {
        low_hz: 0.,
        high_hz: RATE as f32 / 2.,
        action: Action::Gain(6.0206),
        ..mask(Action::Delete)
    };
    let rendered = render(edit.clone(), &source, false, 1);
    let removed = render(edit.clone(), &source, true, 4_337);
    assert_eq!(rendered, render(edit.clone(), &source, false, 211));
    for (i, ((input, edited), difference)) in source.iter().zip(&rendered).zip(&removed).enumerate()
    {
        let distance = (i as f32 + 0.5 - 6_000.).min(18_000. - (i as f32 + 0.5));
        let multiplier = 1. + smooth(distance / 192.);
        for c in 0..2 {
            assert!((edited[c] + difference[c] - input[c]).abs() < 2e-6);
            assert!((edited[c] - input[c] * multiplier).abs() < 2e-6);
        }
    }
}

#[test]
fn a_sub_hop_selection_can_edit_the_first_frame_only() {
    let original = vec![[0.5, -0.25]; WINDOW * 2];
    let edit = Edit {
        start: 0.,
        end: 1. / f64::from(RATE),
        low_hz: 0.,
        high_hz: RATE as f32 / 2.,
        brush: Default::default(),
        feather_hz: 0.,
        fade_ms: 0.,
        action: Action::Delete,
        enabled: true,
    };
    let output = render(edit.clone(), &original, false, 237);
    assert_eq!(output[0], [0.; 2]);
    assert_eq!(output[1..], original[1..]);
    assert_eq!(
        render(
            Edit {
                enabled: false,
                ..edit
            },
            &original,
            false,
            237
        ),
        original
    );
}

#[test]
fn seek_inside_an_edit_uses_absolute_time_and_clears_history() {
    let source = input((RATE / 2) as usize);
    let edit = mask(Action::Delete);
    let continuous = render(edit.clone(), &source, false, 1_569);
    let seek = 7_043;
    let mut editor = Editor::new(&[edit], RATE, WINDOW).unwrap();
    editor.process(0, &mut vec![[99.; 2]; 300]).unwrap();
    let mut after_seek = source[seek..].to_vec();
    after_seek.resize(after_seek.len() + WINDOW, [0.; 2]);
    editor.process(seek as i64, &mut after_seek).unwrap();
    assert_eq!(&after_seek[2 * WINDOW..], &continuous[seek + WINDOW..]);
}

#[test]
fn invalid_edits_and_stream_bounds_are_rejected() {
    let valid = mask(Action::Delete);
    assert!(valid.valid());
    for invalid in [
        Edit {
            end: valid.start,
            ..valid.clone()
        },
        Edit {
            high_hz: f32::INFINITY,
            ..valid.clone()
        },
        Edit {
            feather_hz: -1.,
            ..valid.clone()
        },
        Edit {
            fade_ms: f32::NAN,
            ..valid.clone()
        },
        Edit {
            action: Action::Gain(49.),
            ..valid.clone()
        },
    ] {
        assert!(!invalid.valid());
        assert!(Editor::new(&[invalid], RATE, WINDOW).is_err());
    }
    assert!(Stft::new(RATE, 192).is_err());
    assert!(Stft::new(0, WINDOW).is_err());
    let mut engine = Stft::new(RATE, WINDOW).unwrap();
    for start in [i64::MIN, i64::MAX] {
        assert!(engine.process(start, &mut [[0.; 2]], |_, _, _| {}).is_err());
    }
}

#[test]
fn adjacent_time_masks_share_frequency_analysis_but_never_change_each_others_audio() {
    let original = input(24000);
    let left = Edit {
        start: 0.19,
        end: 0.2,
        fade_ms: 0.,
        low_hz: 0.,
        high_hz: 24000.,
        action: Action::Delete,
        ..mask(Action::Delete)
    };
    let right = Edit {
        start: 0.2,
        end: 0.25,
        fade_ms: 3.,
        action: Action::Gain(6.0206),
        ..left.clone()
    };
    let mut editor = Editor::new(&[left, right.clone()], RATE, WINDOW).unwrap();
    let mut both = original.clone();
    both.resize(both.len() + WINDOW, [0.; 2]);
    editor.process(0, &mut both).unwrap();
    let actual = &both[WINDOW..];
    let solo = render(right, &original, false, 45);
    assert_eq!(actual[..9120], original[..9120]);
    assert!(actual[9120..9600].iter().flatten().all(|&v| v == 0.));
    assert!(
        actual[9600..]
            .iter()
            .zip(&solo[9600..])
            .all(|(a, b)| a == b)
    );
}

#[test]
fn learned_noise_and_local_edits_share_one_window_and_recombine_with_the_difference() {
    let source = input(24000);
    let reference: Vec<_> = (0..8000).map(|i| [0.3 * sample(i, 375.); 2]).collect();
    let profile = noise::Profile::learn(RATE, WINDOW, 0, &reference).unwrap();
    let layer = Layer {
        window: WINDOW,
        edits: vec![mask(Action::Delete)],
        noise: Some(RoomTone {
            profile: profile.into(),
            enabled: true,
            settings: Default::default(),
        }),
    };
    let layer: Layer = serde_json::from_slice(&serde_json::to_vec(&layer).unwrap()).unwrap();
    assert!(layer.valid());
    assert_eq!(layer.latency(), WINDOW);
    let run = |audition| {
        let mut processor = layer.processor(RATE).unwrap();
        processor.set_audition_removed(audition);
        let mut frames = source.clone();
        frames.resize(source.len() + WINDOW, [0.; 2]);
        processor.process(0, &mut frames).unwrap();
        frames.split_off(WINDOW)
    };
    let wet = run(false);
    let difference = run(true);
    for ((a, b), dry) in wet
        .iter()
        .flatten()
        .zip(difference.iter().flatten())
        .zip(source.iter().flatten())
    {
        assert!((a + b - dry).abs() < 2e-6);
    }
    assert!(amplitude(&wet, 7500, 16500, 375., 0) < 0.16);
    assert!(amplitude(&wet, 7500, 16500, 1500., 0) < 0.01);
    assert!(amplitude(&wet, 19500, 23500, 1500., 0) > 0.25);
}

#[test]
fn drawing_a_sweep_removes_the_moving_tone_but_preserves_an_adjacent_one() {
    use crate::Point;
    let source: Vec<_> = (0..48000)
        .map(|i| {
            let t = i as f64 / 48000.;
            let phase = std::f64::consts::TAU * (800. * t + 600. * t * t);
            let dry = 0.2 * sample(i, 375.);
            [0.35 * phase.sin() as f32 + dry, dry]
        })
        .collect();
    let mut edit =
        Edit::stroke(&[Point::new(0., 800.), Point::new(1., 2000.)], 190., 24000.).unwrap();
    edit.action = Action::Delete;
    let wet = render(edit.clone(), &source, false, 123);
    let difference = render(edit, &source, true, 357);
    let residual = wet[2000..46000]
        .iter()
        .map(|v| (v[0] - v[1]).powi(2))
        .sum::<f32>()
        / 44000.;
    let leakage_db = 10. * (residual / (0.5 * 0.35 * 0.35)).log10();
    assert!(leakage_db < -54., "sweep residual {leakage_db:.2} dB");
    for i in 2000..46000 {
        assert!(
            (wet[i][0] - source[i][1]).abs() < 0.002,
            "frame {i} {:?}",
            wet[i]
        );
        assert!((wet[i][0] + difference[i][0] - source[i][0]).abs() < 2e-6);
    }
}

#[test]
fn selection_limits_are_enforced_and_legacy_rectangles_round_trip() {
    use crate::Point;
    let old = mask(Action::Delete);
    let encoded = serde_json::to_string(&old).unwrap();
    assert!(!encoded.contains("brush"));
    assert_eq!(old, serde_json::from_str(&encoded).unwrap());
    for end in [-1., 0., f64::NAN, f64::INFINITY] {
        assert!(
            Edit::stroke(&[Point::new(0., 440.), Point::new(end, 440.)], 65., 24000.).is_none()
        );
    }
    let mut e = Edit::stroke(
        &[Point::new(0., -10.), Point::new(1., 30000.)],
        100.,
        24000.,
    )
    .unwrap();
    assert_eq!(e.band_at(0.).low, 0.);
    assert_eq!(e.band_at(1.).high, 24000.);
    e.brush.partials = MAX_PARTIALS;
    let mut json = serde_json::to_value(&e).unwrap();
    assert_eq!(e, serde_json::from_value(json.clone()).unwrap());
    json["brush"]["contour"]["path"]["points"][1]["time"] = 0.5.into();
    assert!(!serde_json::from_value::<Edit>(json).unwrap().valid());
    for n in [0, MAX_PARTIALS + 1] {
        e.brush.partials = n;
        assert!(!e.valid());
    }
}

#[test]
fn partials_and_channel_selection_do_not_leak_into_the_other_component() {
    use crate::equalizer::Channel::*;
    let source = input(24000);
    for (channel, low, high) in [
        (Stereo, [0., 0.], [0., 0.]),
        (Left, [0., 0.4], [0., 0.3]),
        (Right, [0.4, 0.], [0.3, 0.]),
        (Mid, [0., 0.], [0.3, 0.3]),
        (Side, [0.4, 0.4], [0., 0.]),
    ] {
        let mut e = Edit::rectangle(0., 0.5, 275., 475.);
        e.brush.partials = 4;
        e.brush.channel = channel;
        e.action = Action::Delete;
        let wet = render(e, &source, false, 512);
        for c in 0..2 {
            assert!((amplitude(&wet, 6400, 16000, 375., c) - low[c]).abs() < 0.001);
            assert!((amplitude(&wet, 6400, 16000, 1500., c) - high[c]).abs() < 0.001);
        }
    }
}

#[test]
fn the_union_of_overlapping_partials_applies_gain_only_once_and_keeps_gaps() {
    let source = input(24000);
    let mut e = Edit::rectangle(0., 0.5, 0., 750.);
    e.brush.partials = 4;
    e.action = Action::Gain(6.0206);
    let wet = render(e.clone(), &source, false, 512);
    assert!((amplitude(&wet, 6400, 16000, 375., 0) - 0.8).abs() < 0.001);
    e.low_hz = 650.;
    e.high_hz = 850.;
    for mode in [Action::Repair, Action::Isolate] {
        e.action = mode;
        let wet = render(e.clone(), &source, false, 512);
        let low = amplitude(&wet, 6400, 16000, 375., 0);
        let high = amplitude(&wet, 6400, 16000, 1500., 0);
        if mode == Action::Isolate {
            assert!(low < 0.001 && (high - 0.3).abs() < 0.001);
        } else {
            assert!((low - 0.4).abs() < 0.001 && high < 0.005);
        }
    }
}
