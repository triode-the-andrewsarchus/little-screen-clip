//! Optional audio estimates, separate from saved whole-track loudness tags.
//! Measure the beginning of a file once, even with several columns enabled.
use super::*;
use ebur128::{EbuR128, Mode};
use little_clip_core::{audio, media_backend};

const RATE: u32 = 48_000;
const ENVELOPE: &[Field] = &[
    Field::IntroSilence,
    Field::Attack,
    Field::PitchHz,
    Field::Harmonicity,
];
const LEVELS: &[Field] = &[Field::SampleLufs, Field::SamplePeak, Field::SampleRange];

pub(super) fn estimates(input: &Input<'_>, out: &mut Summary) {
    let levels = input.wants(LEVELS);
    let envelope = input.wants(ENVELOPE);
    if !envelope && !levels {
        return;
    }
    let channels = if out.count(Field::Channels) == Some(1) {
        1
    } else {
        2
    };
    let Some(data) = av::analysis::samples(input, media_backend::AUDIO_FORMATS, RATE, channels)
    else {
        return;
    };
    if levels {
        loudness(&data, channels, input.cancel, out);
    }
    if envelope && !input.cancel.load(Ordering::Relaxed) {
        onset(
            &data,
            usize::from(channels),
            input.wants(&[Field::PitchHz, Field::Harmonicity]),
            out,
        )
    }
}

fn loudness(data: &[f32], channels: u16, cancel: &AtomicBool, out: &mut Summary) -> Option<()> {
    let mut meter =
        EbuR128::new(channels.into(), RATE, Mode::I | Mode::LRA | Mode::TRUE_PEAK).ok()?;
    let second = RATE as usize * usize::from(channels);
    for chunk in data.chunks(second / 10) {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        meter.add_frames_f32(chunk).ok()?;
    }
    if let Ok(lufs) = meter.loudness_global() {
        out.measurement(Field::SampleLufs, lufs, format!("≈{lufs:.1} LUFS"));
    }
    if data.len() >= second * 4
        && let Ok(lu) = meter.loudness_range()
    {
        out.measurement(Field::SampleRange, lu, format!("≈{lu:.1} LU"));
    }
    let peak = (0..u32::from(channels))
        .filter_map(|i| meter.true_peak(i).ok())
        .fold(0., f64::max);
    let db = 20. * peak.log10();
    out.measurement(Field::SamplePeak, db, format!("≈{db:.1} dBTP"));
    Some(())
}

fn onset(data: &[f32], channels: usize, pitch: bool, out: &mut Summary) {
    // First frame over -60 dBFS on either channel. An entirely silent prefix
    // gives only a lower bound on the length of the intro.
    let Some(first) = data.iter().position(|s| s.abs() >= 0.001) else {
        let t = data.len() as f64 / channels as f64 / f64::from(RATE);
        out.measurement(Field::IntroSilence, t, format!("≥{t:.3} s"));
        return;
    };
    let t = (first / channels) as f64 / f64::from(RATE);
    out.measurement(Field::IntroSilence, t, format!("≈{t:.3} s"));
    // In the first 250 ms, pick the stronger channel. Summing channels here
    // could cancel a stereo sample with inverted phase.
    let start = first / channels * channels;
    let block = &data[start..data.len().min(start + RATE as usize / 4 * channels)];
    let Some((i, peak)) = block
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
    else {
        return;
    };
    let wave = block[i % channels..]
        .iter()
        .step_by(channels)
        .copied()
        .collect::<Vec<_>>();
    let crossing = |fraction: f32| {
        wave.iter()
            .position(|s| s.abs() >= peak.abs() * fraction)
            .unwrap_or_default()
    };
    let ms = (crossing(0.9) - crossing(0.1)) as f64 * 1000. / f64::from(RATE);
    out.measurement(Field::Attack, ms, format!("≈{ms:.2} ms"));
    if pitch {
        periodicity(&wave, out);
    }
}

fn periodicity(wave: &[f32], out: &mut Summary) {
    // Pick a loud, sustained window near the onset and use YIN's normalized
    // difference as a periodicity estimate. Don't invent a pitch for noise.
    let power = |s: &&[f32]| s.iter().map(|n| n * n).sum::<f32>();
    let Some(window) = wave
        .chunks(4096)
        .filter(|w| w.len() >= 2048)
        .max_by(|a, b| power(a).total_cmp(&power(b)))
    else {
        return;
    };
    let Some((hz, clarity)) = audio::detect_pitch_yin(window, RATE as f32) else {
        return;
    };
    out.measurement(Field::PitchHz, hz.into(), format!("≈{hz:.1} Hz"));
    out.measurement(
        Field::Harmonicity,
        clarity.into(),
        format!("≈{:.1}%", 100. * clarity),
    );
}

#[test]
fn silence_tonal_attack_and_opposing_channels() {
    let mut data = vec![0.; 4800 * 2];
    for i in 0..12000 {
        let s = (std::f32::consts::TAU * i as f32 / 96.).sin() * (i as f32 / 2400.).min(1.);
        data.extend([s, -s]);
    }
    let mut out = Summary::default();
    onset(&data, 2, true, &mut out);
    assert_eq!(out.cell(Field::IntroSilence), "≈0.100 s");
    assert_eq!(out.cell(Field::PitchHz), "≈500.0 Hz");
    assert!(out.cell(Field::Attack).starts_with("≈4"), "{out:?}");
    let mut silent = Summary::default();
    onset(&data[..9600], 2, true, &mut silent);
    assert_eq!(silent.cell(Field::IntroSilence), "≥0.100 s");
    assert!(silent.value(Field::PitchHz).is_none());
}
