use super::*;
use crate::file_source::{FileSource, ReadCheck};
use little_clip_core::engineering::iq;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let path = &input.entry.path;
    let analysis = input.wants(&[Field::Snr]);
    if iq::is_sigmf_path(path) {
        let source = FileSource::capture_file(input.file)?;
        let recording =
            iq::Recording::open_sigmf(path, Some(&source), ReadCheck::default(), input.cancel)?;
        if Some(recording.pair_revision()) != input.entry.sigmf_pair_revision() {
            return Err("SigMF recording changed since the directory scan".into());
        }
        return recording.checked(input.cancel, |c| {
            describe(out, c, false, analysis, input.cancel);
            Ok(())
        });
    }
    let encoding =
        iq::Encoding::suggest_raw(path, input.file).ok_or("No supported I/Q encoding")?;
    let raw = iq::RawInterpretation {
        encoding,
        sample_rate_hz: None,
        center_hz: None,
    };
    let capture = iq::Capture::open_raw(input.file.try_clone().map_err(|e| e.to_string())?, raw)?;
    describe(out, &capture, input.ext == "iq", analysis, input.cancel);
    Ok(())
}

fn describe(
    out: &mut Summary,
    c: &iq::Capture,
    guessed: bool,
    analysis: bool,
    cancel: &AtomicBool,
) {
    let m = c.metadata();
    let encoding = m.encoding.name();
    out.text(
        Field::Encoding,
        if guessed {
            format!("{encoding} (estimate)")
        } else {
            encoding.to_owned()
        },
    );
    out.number(Field::Channels, 1u64); // The reader accepts one complex pair per frame.
    out.number(Field::Samples, c.sample_count());
    rates(out, m.sample_rate_hz.into_iter());
    if let Some(seconds) = c.duration_seconds() {
        duration(out, seconds);
    }
    if !m.annotations.is_empty() {
        out.number(Field::Annotations, m.annotations.len());
    }
    if let Some(hardware) = &m.hardware {
        out.text(Field::Hardware, hardware);
    }
    if let Some(t) = m.tunings.first() {
        if let Some(hz) = t.center_hz {
            frequency(out, Field::Frequency, hz);
        }
        if let Some(date) = &t.datetime {
            out.recorded(Field::Captured, date);
        }
    }
    if analysis && let Some(db) = tone_snr(c, cancel) {
        out.measurement(Field::Snr, db, format!("≈{db:.1} dB"));
    }
}

// Strongest narrow carrier versus all other power (including interference).
// Use five bins to include Hann leakage. Skip incomplete data, retunes, silence
// and spectra with no peak above the noise predicted in those five bins.
fn tone_snr(c: &iq::Capture, cancel: &AtomicBool) -> Option<f64> {
    let n = c.sample_count().min(8192);
    if n < 256 {
        return None;
    }
    let spectrum = c.spectrum(0..n, cancel).ok()?;
    if spectrum.crosses_tuning || spectrum.finite_samples != n {
        return None;
    }
    let bins = &spectrum.bins_dbfs;
    let (peak, _) = bins.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
    let (mut main, mut other) = (0.0, 0.0);
    for (i, &db) in bins.iter().enumerate() {
        if db <= iq::DBFS_FLOOR {
            continue;
        }
        let power = 10f64.powf(f64::from(db) / 10.);
        let distance = i.abs_diff(peak);
        if distance.min(bins.len() - distance) <= 2 {
            main += power;
        } else {
            other += power;
        }
    }
    let noise = other * bins.len() as f64 / (bins.len() - 5) as f64;
    let signal = main + other - noise;
    (noise > 0. && signal > 0.).then(|| 10. * (signal / noise).log10())
}
