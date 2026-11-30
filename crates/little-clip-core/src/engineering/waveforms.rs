//! Bounded scope windows and peak-preserving waveform overviews.

use super::{
    jls,
    scope::{self, Channel},
};
use crate::file_source::{FileSource, ReadCheck};
use std::{
    fs::File,
    io::Write,
    ops::Range,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const CHUNK: u64 = 16384;
const PREVIEW_BINS: u64 = 192;
// At most 128 KiB of per-sample peaks across all channels of a short preview.
const PREVIEW_EXACT_SAMPLES: u64 = 16 * 1024;
const PREVIEW_WINDOW: u64 = 48;
const STRIP_BINS: u64 = 4096;
const STRIP_PEAK_BUDGET: u64 = 24 * 1024;
const INDEX_BINS: u64 = 16384;
const REFINEMENT_SAMPLES: u64 = 16 * 1024 * 1024;
const MAX_EXPORT_ROWS: u64 = 1_000_000;

fn sequence_bins(bins: u64, segments: u64) -> u64 {
    (bins * 4 / segments.max(1)).clamp(bins / 12, bins)
}

/// One interval's measured extrema in the channel's physical unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

impl Default for Peak {
    fn default() -> Self {
        Self {
            min: f32::INFINITY,
            max: f32::NEG_INFINITY,
        }
    }
}

impl Peak {
    pub fn add(&mut self, samples: &[f32]) {
        for &sample in samples {
            self.min = self.min.min(sample);
            self.max = self.max.max(sample);
        }
    }

    pub fn valid(self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min <= self.max
    }

    pub fn merge(&mut self, other: Self) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }
}

/// Equally spaced summaries over a half-open sample interval.
pub struct Envelope {
    pub start: u64,
    pub step: u64,
    pub peaks: Vec<Peak>,
    /// Every sample in each peak interval contributed to its extrema.
    pub exact: bool,
}

impl Envelope {
    /// Derive bounded display columns without losing a recorded peak.
    pub fn columns(&self, range: Range<u64>, columns: usize) -> Vec<Peak> {
        let length = range.end.saturating_sub(range.start);
        let n = (columns as u64).max(1).min(length);
        if n == 0 {
            return Vec::new();
        }
        let mut output = Vec::with_capacity(n as usize);
        for index in 0..n {
            let start = range.start + boundary(length, index, n);
            let end = range.start + boundary(length, index + 1, n);
            let first = (start.saturating_sub(self.start) / self.step).min(self.peaks.len() as u64);
            let last = end
                .saturating_sub(self.start)
                .div_ceil(self.step)
                .min(self.peaks.len() as u64);
            let mut merged = Peak::default();
            for peak in &self.peaks[first as usize..last as usize] {
                merged.merge(*peak);
            }
            output.push(merged);
        }
        output
    }

    pub fn extrema(&self) -> Peak {
        self.peaks
            .iter()
            .copied()
            .fold(Peak::default(), |mut a, b| {
                a.merge(b);
                a
            })
    }
}

/// Compact sampled view for the little screen and Files strip.
pub struct Overview {
    pub model: String,
    pub channels: Vec<Channel>,
    pub envelopes: Vec<Envelope>,
}

impl Overview {
    pub fn duration_seconds(&self) -> f64 {
        time_span(&self.channels).end - time_span(&self.channels).start
    }

    pub fn sampled(&self) -> bool {
        self.envelopes.iter().any(|envelope| !envelope.exact)
    }
}

pub fn time_span(channels: &[Channel]) -> Range<f64> {
    let mut first = f64::INFINITY;
    let mut last = f64::NEG_INFINITY;
    for channel in channels {
        first = first.min(channel.start_seconds);
        last = last.max(channel.time_at(channel.sample_count));
    }
    first..last.max(first + f64::EPSILON)
}

/// Formats an engineering value using a power-of-1000 SI prefix.
pub fn display_value(value: f64, unit: &str) -> String {
    display_axis_value(value, f64::INFINITY, unit)
}

/// Formats an engineering axis value to at least the displayed tick spacing.
pub fn display_axis_value(value: f64, spacing: f64, unit: &str) -> String {
    if !value.is_finite() {
        return format!("- {unit}");
    }
    let (scale, prefix) = [
        (1e9, "G"),
        (1e6, "M"),
        (1e3, "k"),
        (1.0, ""),
        (1e-3, "m"),
        (1e-6, "µ"),
        (1e-9, "n"),
        (1e-12, "p"),
    ]
    .into_iter()
    .find(|(scale, _)| value.abs() >= *scale)
    .unwrap_or(if value == 0.0 {
        (1.0, "")
    } else {
        (1e-12, "p")
    });
    let scaled = value / scale;
    let default_decimals = if scaled.abs() >= 100.0 { 1 } else { 3 };
    let decimals = if spacing.is_finite() && spacing > 0.0 {
        let tick_decimals = (-(spacing / scale).log10()).ceil() as usize;
        default_decimals.max(tick_decimals.min(15))
    } else {
        default_decimals
    };
    let number = format!("{scaled:.decimals$}");
    format!(
        "{} {prefix}{unit}",
        number.trim_end_matches('0').trim_end_matches('.')
    )
}

pub fn sample_span(channel: &Channel, time: Range<f64>) -> Range<u64> {
    let index = |time: f64| {
        let lower = ((time - channel.start_seconds) / channel.interval_seconds)
            .floor()
            .clamp(0.0, channel.sample_count as f64) as u64;
        if lower < channel.sample_count && channel.time_at(lower) < time {
            lower + 1
        } else {
            lower
        }
    };
    index(time.start)..index(time.end)
}

fn integrate_sample_cells(
    capture: &jls::Capture,
    index: usize,
    time: &Range<f64>,
    cancel: &AtomicBool,
) -> Result<Option<(f64, bool)>, String> {
    let channel = &capture.channels()[index];
    // Samples describe half-open cells, and either boundary can cut a cell.
    let rows = sample_span(channel, time.clone());
    let leading = (channel.time_at(rows.start) > time.start).then(|| rows.start.saturating_sub(1));
    let trailing = (channel.time_at(rows.end) > time.end).then(|| rows.end.saturating_sub(1));
    let interior = rows.start..trailing.unwrap_or(rows.end);

    let mut fringe = 0.0;
    for row in [leading, trailing.filter(|&row| Some(row) != leading)]
        .into_iter()
        .flatten()
    {
        let samples = capture.read_samples(index, row..row + 1, cancel)?;
        let Some(value) = samples.first().filter(|value| value.is_finite()) else {
            return Ok(None);
        };
        let start = time.start.max(channel.time_at(row));
        let end = time.end.min(channel.time_at(row + 1));
        fringe += f64::from(*value) * (end - start);
    }
    if interior.is_empty() {
        return Ok(Some((fringe, false)));
    }
    if let Some(total) = capture.integral(index, interior.clone(), cancel)? {
        return Ok(Some((total + fringe, false)));
    }
    Ok(capture
        .summary_integral(index, interior, cancel)?
        .map(|total| (total + fringe, true)))
}

/// Source adapter shared by scope and power recording views.
pub enum Capture {
    Scope(scope::Capture),
    Power(jls::Capture),
    Audio(crate::audio::sampled_wave::SampledWave),
}

/// Independent time intervals for the current and recorded power signals.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PowerWindows {
    pub current: Option<Range<f64>>,
    pub power: Option<Range<f64>>,
}

#[derive(Default)]
pub struct PowerTotals {
    pub charge: Option<Integral>,
    pub energy: Option<Integral>,
}

pub struct Integral {
    /// Recorded channel whose sample cells contributed.
    pub channel: usize,
    pub value: f64,
    pub approximate: bool,
    pub partial: bool,
    /// Native time interval covered by the integrated sample cells.
    pub time: Range<f64>,
}

fn power_channel<'a>(channels: &'a [Channel], unit: &str) -> Option<(usize, &'a Channel)> {
    channels
        .iter()
        .enumerate()
        .find(|(_, channel)| channel.unit == unit)
}

impl Capture {
    pub fn model(&self) -> &str {
        match self {
            Self::Scope(capture) => capture.model(),
            Self::Power(capture) => capture.model(),
            Self::Audio(_) => "PCM WAVE",
        }
    }

    pub fn channels(&self) -> &[Channel] {
        match self {
            Self::Scope(capture) => capture.channels(),
            Self::Power(capture) => capture.channels(),
            Self::Audio(capture) => capture.channels(),
        }
    }

    pub fn read_samples(
        &self,
        index: usize,
        range: Range<u64>,
        cancel: &AtomicBool,
    ) -> Result<Vec<f32>, String> {
        match self {
            Self::Scope(capture) => capture.read_samples(index, range, cancel),
            Self::Power(capture) => capture.read_samples(index, range, cancel),
            Self::Audio(capture) => capture.read_samples(index, range, cancel),
        }
    }

    pub fn power_totals(
        &self,
        span: Range<f64>,
        cancel: &AtomicBool,
    ) -> Result<Option<PowerTotals>, String> {
        self.power_totals_for(
            PowerWindows {
                current: Some(span.clone()),
                power: Some(span),
            },
            cancel,
        )
    }

    /// Measures charge and energy only in the requested intervals.
    /// An absent interval skips the corresponding integration.
    pub fn power_totals_for(
        &self,
        windows: PowerWindows,
        cancel: &AtomicBool,
    ) -> Result<Option<PowerTotals>, String> {
        let Self::Power(capture) = self else {
            return Ok(None);
        };
        let mut totals = PowerTotals::default();
        for (unit, requested, output) in [
            ("A", windows.current, &mut totals.charge),
            ("W", windows.power, &mut totals.energy),
        ] {
            let Some(span) = requested
                .filter(|span| !span.is_empty() && span.start.is_finite() && span.end.is_finite())
            else {
                continue;
            };
            let Some((index, channel)) = power_channel(capture.channels(), unit) else {
                continue;
            };
            let time = span.start.max(channel.start_seconds)
                ..span.end.min(channel.time_at(channel.sample_count));
            if time.is_empty() {
                continue;
            }
            *output = integrate_sample_cells(capture, index, &time, cancel)?.map(
                |(value, approximate)| Integral {
                    channel: index,
                    value,
                    approximate,
                    partial: time != span,
                    time,
                },
            );
        }
        Ok(Some(totals))
    }

    fn envelope(
        &self,
        index: usize,
        range: Range<u64>,
        bins: u64,
        refine: bool,
        cancel: &AtomicBool,
    ) -> Result<Envelope, String> {
        match self {
            Self::Scope(_) | Self::Audio(_) => {
                let step = (range.end - range.start).div_ceil(bins).max(1);
                summarize(
                    self,
                    index,
                    range,
                    step,
                    (refine && matches!(self, Self::Scope(_))) || step <= PREVIEW_WINDOW,
                    cancel,
                )
            }
            Self::Power(capture) => {
                let count = range.end - range.start;
                let desired = count.div_ceil(bins).max(1);
                let coarse = capture.envelope(index, range.clone(), bins as usize, cancel)?;
                let affordable = count <= REFINEMENT_SAMPLES / self.channels().len().max(1) as u64;
                if refine && affordable && (!coarse.exact || coarse.step > desired * 2) {
                    summarize(self, index, range, desired, true, cancel)
                } else {
                    Ok(coarse)
                }
            }
        }
    }
}

/// Retains the file observation across deferred waveform reads.
pub struct Recording {
    source: FileSource,
    capture: Capture,
    file: File,
    check: ReadCheck,
}

impl Recording {
    pub fn open(path: &Path, check: ReadCheck, cancel: &AtomicBool) -> Result<Self, String> {
        Self::open_expected(path, None, check, cancel)
    }

    pub fn open_expected(
        path: &Path,
        expected: Option<&FileSource>,
        check: ReadCheck,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (file, source) = check.open(path, expected, cancel)?;
        let input = file.try_clone().map_err(|error| error.to_string())?;
        let capture = if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("jls"))
        {
            Capture::Power(jls::Capture::open(input)?)
        } else if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
        {
            Capture::Audio(crate::audio::sampled_wave::SampledWave::open(
                input, path, cancel,
            )?)
        } else {
            Capture::Scope(scope::Capture::open(input)?)
        };
        source.check_file(&file)?;
        check.validate(cancel)?;
        Ok(Self {
            source,
            capture,
            file,
            check,
        })
    }

    pub fn set_read_check(&mut self, check: ReadCheck) {
        self.check = check;
    }

    pub fn source(&self) -> &FileSource {
        &self.source
    }

    pub fn channels(&self) -> &[Channel] {
        self.capture.channels()
    }

    pub fn power_recording(&self) -> bool {
        matches!(self.capture, Capture::Power(_))
    }

    /// Nominal extents of the recorded channels used for power totals.
    pub fn power_coverage(&self) -> Option<PowerWindows> {
        if !self.power_recording() {
            return None;
        }
        let extent = |unit| {
            let (_, channel) = power_channel(self.channels(), unit)?;
            let range = channel.start_seconds..channel.time_at(channel.sample_count);
            (!range.is_empty()).then_some(range)
        };
        Some(PowerWindows {
            current: extent("A"),
            power: extent("W"),
        })
    }

    pub fn triggered_segments(&self) -> bool {
        matches!(&self.capture, Capture::Scope(capture) if capture.triggered_segments())
    }

    pub fn checked<T>(
        &self,
        cancel: &AtomicBool,
        read: impl FnOnce(&Capture) -> Result<T, String>,
    ) -> Result<T, String> {
        source_read(&self.source, &self.file, &self.check, cancel, || {
            read(&self.capture)
        })
    }

    pub fn overview(&self, cancel: &AtomicBool) -> Result<Overview, String> {
        let count = self.channels().len();
        let bins = if self.triggered_segments() {
            sequence_bins(PREVIEW_BINS, count as u64)
        } else {
            PREVIEW_BINS
        };
        self.overview_lanes(count, bins, false, cancel)
    }

    /// The first available trigger segment defines the strip's sample domain.
    pub fn preview(&self, cancel: &AtomicBool) -> Result<Overview, String> {
        let count = self.channels().len();
        let segmented = self.triggered_segments();
        let mut overview = self.overview_lanes(
            if segmented { 1 } else { count },
            PREVIEW_BINS,
            true,
            cancel,
        )?;
        if segmented {
            overview.model = format!("{} · {count} segments", overview.model);
        }
        Ok(overview)
    }

    fn overview_lanes(
        &self,
        count: usize,
        bins: u64,
        strip: bool,
        cancel: &AtomicBool,
    ) -> Result<Overview, String> {
        self.checked(cancel, |capture| {
            let channels = &capture.channels()[..count];
            let samples = channels
                .iter()
                .map(|channel| channel.sample_count)
                .fold(0, u64::saturating_add);
            let exact_samples =
                matches!(capture, Capture::Scope(_)) && samples <= PREVIEW_EXACT_SAMPLES;
            // Keep the initial workbench overview cheap. File strips have no
            // later index pass, so use native power summaries or a bounded scan.
            let refine = strip
                && match capture {
                    Capture::Power(_) => true,
                    Capture::Scope(_) => samples <= REFINEMENT_SAMPLES,
                    Capture::Audio(_) => false,
                };
            let bins = if refine {
                STRIP_BINS.min((STRIP_PEAK_BUDGET / count.max(1) as u64).max(1))
            } else {
                bins
            };
            let envelopes = channels
                .iter()
                .enumerate()
                .map(|(index, channel)| {
                    let bins = if exact_samples {
                        channel.sample_count.max(1)
                    } else {
                        bins
                    };
                    capture.envelope(index, 0..channel.sample_count, bins, refine, cancel)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Overview {
                model: capture.model().to_owned(),
                channels: channels.to_vec(),
                envelopes,
            })
        })
    }

    /// Refined overview from stored summaries or a bounded working set.
    pub fn index(&self, cancel: &AtomicBool) -> Result<Vec<Envelope>, String> {
        let sequence = self.triggered_segments();
        let bins = if sequence {
            sequence_bins(INDEX_BINS, self.channels().len() as u64)
        } else {
            INDEX_BINS
        };
        self.checked(cancel, |capture| {
            capture
                .channels()
                .iter()
                .enumerate()
                .map(|(index, channel)| {
                    capture.envelope(index, 0..channel.sample_count, bins, !sequence, cancel)
                })
                .collect()
        })
    }

    /// Download bounded native summaries for a window of a power recording.
    pub fn power_envelopes(
        &self,
        span: Range<f64>,
        cancel: &AtomicBool,
    ) -> Result<Vec<Envelope>, String> {
        self.checked(cancel, |capture| {
            if !matches!(capture, Capture::Power(_)) {
                return Err("This waveform has no native summary index".into());
            }
            capture
                .channels()
                .iter()
                .enumerate()
                .map(|(index, channel)| {
                    capture.envelope(
                        index,
                        sample_span(channel, span.clone()),
                        8192,
                        true,
                        cancel,
                    )
                })
                .collect()
        })
    }

    /// A selected channel region as exact time and calibrated sample columns.
    pub fn export_channel(
        &self,
        channel_index: usize,
        time: Range<f64>,
        cancel: &AtomicBool,
        mut output: impl Write,
    ) -> Result<u64, String> {
        self.checked(cancel, |capture| {
            let channel = capture
                .channels()
                .get(channel_index)
                .ok_or("Missing channel")?;
            let span = sample_span(channel, time);
            let rows = span.end.saturating_sub(span.start);
            if rows == 0 || rows > MAX_EXPORT_ROWS {
                return Err("Select a region of one to one million samples to copy".into());
            }
            writeln!(output, "Time (s),{} ({})", channel.name, channel.unit)
                .map_err(|error| error.to_string())?;
            for chunk in chunks(span, CHUNK) {
                let start = chunk.start;
                let samples = capture.read_samples(channel_index, chunk, cancel)?;
                for (offset, sample) in samples.into_iter().enumerate() {
                    writeln!(
                        output,
                        "{},{}",
                        channel.time_at(start + offset as u64),
                        sample
                    )
                    .map_err(|error| error.to_string())?;
                }
            }
            Ok(rows)
        })
    }
}

fn source_read<T>(
    source: &FileSource,
    file: &File,
    check: &ReadCheck,
    cancel: &AtomicBool,
    read: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Waveform read cancelled".into());
    }
    check.validate(cancel)?;
    source.check_file(file)?;
    let result = read()?;
    source.check_file(file)?;
    check.validate(cancel)?;
    Ok(result)
}

fn summarize(
    capture: &Capture,
    channel: usize,
    range: Range<u64>,
    step: u64,
    exact: bool,
    cancel: &AtomicBool,
) -> Result<Envelope, String> {
    let count = range.end.saturating_sub(range.start);
    let mut peaks = vec![Peak::default(); count.div_ceil(step) as usize];
    if exact {
        for chunk in chunks(range.clone(), CHUNK) {
            let mut index = chunk.start - range.start;
            let input = capture.read_samples(channel, chunk, cancel)?;
            let mut samples = input.as_slice();
            while !samples.is_empty() {
                let take = (step - index % step).min(samples.len() as u64) as usize;
                peaks[(index / step) as usize].add(&samples[..take]);
                index += take as u64;
                samples = &samples[take..];
            }
        }
    } else {
        for (bucket, peak) in chunks(range.clone(), step).zip(&mut peaks) {
            let center = bucket.start + (bucket.end - bucket.start) / 2;
            let start = center.saturating_sub(PREVIEW_WINDOW / 2).max(bucket.start);
            let end = (start + PREVIEW_WINDOW).min(bucket.end);
            peak.add(&capture.read_samples(channel, start..end, cancel)?);
        }
    }
    Ok(Envelope {
        start: range.start,
        step,
        peaks,
        exact,
    })
}

fn chunks(range: Range<u64>, chunk: u64) -> impl Iterator<Item = Range<u64>> {
    let mut offset = range.start;
    std::iter::from_fn(move || {
        if offset >= range.end {
            return None;
        }
        let next = offset.saturating_add(chunk).min(range.end);
        let result = offset..next;
        offset = next;
        Some(result)
    })
}

fn boundary(length: u64, index: u64, n: u64) -> u64 {
    length / n * index + (length % n * index) / n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_labels_resolve_narrow_spans_at_large_offsets() {
        assert_eq!(display_value(0.007458033, "s"), "7.458 ms");
        assert_eq!(display_axis_value(0.007458033, 83e-9, "s"), "7.45803 ms");
        assert_eq!(display_axis_value(0.007458116, 83e-9, "s"), "7.45812 ms");
        assert_eq!(
            display_axis_value(5800001000.0, 2000.0, "Hz"),
            "5.800001 GHz"
        );
        assert_eq!(
            display_axis_value(5800003000.0, 2000.0, "Hz"),
            "5.800003 GHz"
        );
    }

    #[test]
    fn sample_grid_boundaries_survive_round_tripping_through_time() {
        let channel = Channel {
            name: "CH1".into(),
            unit: "V".into(),
            sample_count: 2_000_000,
            start_seconds: -0.007123456789,
            interval_seconds: 2.7e-9,
        };
        for start in (0..channel.sample_count - 1).step_by(37) {
            let time = channel.time_at(start)..channel.time_at(start + 1);
            assert_eq!(sample_span(&channel, time), start..start + 1);
        }
    }

    #[test]
    fn short_scope_previews_keep_exact_sample_positions_with_a_capture_wide_budget() {
        let directory = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        for count in [8_000, 9_000] {
            let path = directory.path().join(format!("scope-{count}.csv"));
            let mut csv =
                String::from("X,CH1,CH2,Start,Increment,\nSequence,Volt,Volt,0,0.0001,\n");
            for index in 0..count {
                use std::fmt::Write as _;
                let pulse = if index == 4001 { 5 } else { 0 };
                writeln!(csv, "{index},{pulse},0,,,").unwrap();
            }
            std::fs::write(&path, csv).unwrap();
            let recording = Recording::open(&path, ReadCheck::default(), &cancel).unwrap();
            for (overview, bins) in [
                (recording.overview(&cancel).unwrap(), PREVIEW_BINS),
                (recording.preview(&cancel).unwrap(), STRIP_BINS),
            ] {
                let envelope = &overview.envelopes[0];
                if count == 8_000 {
                    assert!(envelope.exact);
                    assert_eq!(envelope.step, 1);
                    assert_eq!(envelope.peaks.len(), count);
                    assert_eq!(envelope.peaks[4001], Peak { min: 5.0, max: 5.0 });
                    assert_eq!(envelope.peaks[4002].max, 0.0);
                } else {
                    assert!(envelope.peaks.len() <= bins as usize);
                    if bins == STRIP_BINS {
                        assert!(envelope.exact);
                        assert_eq!(envelope.peaks[4001 / envelope.step as usize].max, 5.0);
                    }
                }
                assert_eq!(envelope.extrema().max, 5.0);
            }
        }
    }

    #[test]
    fn display_columns_preserve_short_peaks_at_wide_zooms() {
        let envelope = Envelope {
            start: 0,
            step: 10,
            peaks: vec![
                Peak {
                    min: -1.0,
                    max: 1.0,
                },
                Peak {
                    min: -2.0,
                    max: 40.0,
                },
                Peak {
                    min: -3.0,
                    max: 4.0,
                },
            ],
            exact: true,
        };
        let columns = envelope.columns(0..30, 1);
        assert_eq!(
            columns,
            [Peak {
                min: -3.0,
                max: 40.0
            }]
        );
        assert_eq!(
            envelope.columns(10..20, 1),
            [Peak {
                min: -2.0,
                max: 40.0
            }]
        );
    }
}
