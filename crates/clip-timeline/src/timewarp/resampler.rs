use super::{MAX_RATE, MIN_RATE, TimeWarp};
use soxr::{
    Soxr,
    format::Stereo,
    params::{QualityRecipe, QualitySpec, RuntimeSpec},
};
use std::{ops::Range, sync::Arc};

type Frame = [f32; 2];
const INPUT_BLOCK: usize = 1_024;
const RATE_BLOCK: u64 = 64;
const AUDACITY_PCM_BLOCK: usize = 44_100 * 5;

/// Forward stereo time-track transport with block-size-independent rate changes.
///
/// The source callback supplies consecutive project audio samples. The output
/// is on a uniform audible-time grid and includes the compensated end of the
/// resampling filter. Playback rate and pitch change together.
pub struct Resampler {
    warp: Arc<TimeWarp>,
    filter: Option<Soxr<Stereo<f32>>>,
    source_rate: f64,
    output_rate: f64,
    origin: f64,
    length: u64,
    written: u64,
    ratio_until: u64,
    drained: bool,
    input: Samples,
}

impl Resampler {
    /// The source range is in source-rate project frames (end exclusive).
    pub fn new(
        warp: Arc<TimeWarp>,
        source_rate: u32,
        output_rate: u32,
        source: Range<i64>,
    ) -> Result<Self, String> {
        let (source_rate, output_rate) = sample_rates(source_rate, output_rate)?;
        let (min_rate, max_rate) = warp.rate_bounds();
        let rate_ratio = source_rate / output_rate;
        if min_rate * rate_ratio < 1. / 256. || max_rate * rate_ratio > 256. {
            return Err("Time-track conversion ratio exceeds the supported range".into());
        }
        let filter = if rate_ratio == 1. && min_rate == 1. && max_rate == 1. {
            None
        } else {
            Some(new_filter((max_rate * rate_ratio).max(1.))?)
        };
        let mut resampler = Self {
            warp,
            filter,
            source_rate,
            output_rate,
            origin: 0.,
            length: 0,
            written: 0,
            ratio_until: 0,
            drained: false,
            input: Samples::new(0..0),
        };
        resampler.seek(source)?;
        Ok(resampler)
    }

    /// Reset the filter and begin at a new project range. The source closure
    /// must support this range. The new audible frame zero is the range start.
    pub fn seek(&mut self, source: Range<i64>) -> Result<(), String> {
        validate_range(&source)?;
        let start = source.start as f64 / self.source_rate;
        let end = source.end as f64 / self.source_rate;
        let origin = self.warp.wall_at(start);
        let length = (self.warp.wall_duration(start, end) * self.output_rate).round();
        if length >= u64::MAX as f64 || !length.is_finite() || length < 0. {
            return Err("Time-track output duration is out of range".into());
        }
        if let Some(filter) = &mut self.filter {
            filter.clear().map_err(|error| error.to_string())?;
        }
        self.input.seek(source);
        self.origin = origin;
        self.length = length as u64;
        self.written = 0;
        self.ratio_until = 0;
        self.drained = false;
        Ok(())
    }

    pub fn output_len(&self) -> u64 {
        self.length
    }

    /// Project coordinate of the next audible sample, independent of read-ahead.
    pub fn source_time(&self) -> f64 {
        if self.written == self.length {
            return self.input.end as f64 / self.source_rate;
        }
        self.warp.source_at(self.output_time(self.written))
    }

    /// Write as much of the next output block as exists. A nonempty request
    /// returns zero at EOF. Slice elements beyond the returned count are kept.
    pub fn read(
        &mut self,
        output: &mut [[f32; 2]],
        mut source: impl FnMut(i64, &mut [[f32; 2]]) -> Result<(), String>,
    ) -> Result<usize, String> {
        let count = (self.length - self.written).min(output.len() as u64) as usize;
        if count == 0 {
            return Ok(0);
        }
        if self.filter.is_none() {
            source(self.input.next, &mut output[..count])?;
            self.input.next += count as i64;
            self.written += count as u64;
            return Ok(count);
        }
        let mut done = 0;
        while done < count {
            if self.written == self.ratio_until {
                self.set_ratio()?;
            }
            let step = (self.ratio_until - self.written).min((count - done) as u64) as usize;
            let made = self.convert(&mut output[done..done + step], &mut source)?;
            self.written += made as u64;
            done += made;
        }
        Ok(done)
    }

    fn output_time(&self, frame: u64) -> f64 {
        self.origin + frame as f64 / self.output_rate
    }

    fn set_ratio(&mut self) -> Result<(), String> {
        let end = (self.written + RATE_BLOCK).min(self.length);
        let from = self.output_time(self.written);
        let to = self.output_time(end);
        // Holding the average ratio across a short audible block preserves
        // its exact project-time endpoints under both interpolation modes.
        let distance = self.warp.source_at(to) - self.warp.source_at(from);
        let ratio = distance * self.source_rate / (end - self.written) as f64;
        if let Some(filter) = &mut self.filter {
            filter
                .set_io_ratio(ratio, 0)
                .map_err(|error| error.to_string())?;
        }
        self.ratio_until = end;
        Ok(())
    }

    fn convert(
        &mut self,
        output: &mut [Frame],
        source: &mut impl FnMut(i64, &mut [Frame]) -> Result<(), String>,
    ) -> Result<usize, String> {
        if self.drained {
            output.fill([0.; 2]);
            return Ok(output.len());
        }
        if self.input.pending.is_empty() {
            self.input.refill(source)?;
        }
        let filter = self.filter.as_mut().ok_or("Missing time-track resampler")?;
        if self.input.pending.is_empty() {
            let written = filter.drain(output).map_err(|error| error.to_string())?;
            if written == 0 {
                // libsoxr can round its final output frame differently at EOF.
                self.drained = true;
                output.fill([0.; 2]);
                return Ok(output.len());
            }
            return Ok(written);
        }
        self.input.convert(filter, output)
    }
}

/// Audacity's PCM export scheduling for a single stereo track.
///
/// Changes the variable resampling ratio at input-packet boundaries and
/// preserves the WAV mixer's output block size. The exact number of output
/// frames is established by the native filter drain. Use [Resampler] when the
/// stream needs a predetermined analytic duration.
pub struct AudacityResampler {
    warp: Arc<TimeWarp>,
    filter: Soxr<Stereo<f32>>,
    source_rate: f64,
    output_rate: f64,
    input: Samples,
    output: Vec<Frame>,
    ready: Range<usize>,
    drained: bool,
}

impl AudacityResampler {
    /// `rate_upper` is the Audacity time track's saved upper playback range.
    /// Supply one track's consecutive samples at its own sample rate.
    pub fn new(
        warp: Arc<TimeWarp>,
        source_rate: u32,
        output_rate: u32,
        source: Range<i64>,
        rate_upper: f64,
    ) -> Result<Self, String> {
        validate_range(&source)?;
        let (source_rate, output_rate) = sample_rates(source_rate, output_rate)?;
        let ratio = rate_upper * source_rate / output_rate;
        if !(MIN_RATE..=MAX_RATE).contains(&rate_upper) || !(1. / 256. ..=256.).contains(&ratio) {
            return Err("Unsupported Audacity time-track resampler range".into());
        }
        Ok(Self {
            warp,
            filter: new_filter(ratio)?,
            source_rate,
            output_rate,
            input: Samples::new(source),
            output: vec![[0.; 2]; AUDACITY_PCM_BLOCK],
            ready: 0..0,
            drained: false,
        })
    }

    pub fn seek(&mut self, source: Range<i64>) -> Result<(), String> {
        validate_range(&source)?;
        self.filter.clear().map_err(|error| error.to_string())?;
        self.input.seek(source);
        self.ready = 0..0;
        self.drained = false;
        Ok(())
    }

    /// Read a caller-sized output block. With a nonempty slice a short result
    /// marks EOF. Unwritten elements are kept.
    pub fn read(
        &mut self,
        output: &mut [[f32; 2]],
        mut source: impl FnMut(i64, &mut [[f32; 2]]) -> Result<(), String>,
    ) -> Result<usize, String> {
        let mut written = 0;
        while written < output.len() {
            if self.ready.is_empty() && !self.drained {
                self.refill(&mut source)?;
            }
            if self.ready.is_empty() {
                break;
            }
            let count = self.ready.len().min(output.len() - written);
            output[written..written + count]
                .copy_from_slice(&self.output[self.ready.start..self.ready.start + count]);
            self.ready.start += count;
            written += count;
        }
        Ok(written)
    }

    fn refill(
        &mut self,
        source: &mut impl FnMut(i64, &mut [Frame]) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut written = 0;
        while written < self.output.len() {
            self.input.refill(source)?;
            let tail = &mut self.output[written..];
            if self.input.pending.is_empty() {
                let made = self.filter.drain(tail).map_err(|error| error.to_string())?;
                if made == 0 {
                    self.drained = true;
                    break;
                }
                written += made;
            } else {
                let start =
                    (self.input.next - self.input.pending.len() as i64) as f64 / self.source_rate;
                let end = self.input.next as f64 / self.source_rate;
                let seconds = self.warp.wall_duration(start, end);
                let ratio = self.input.pending.len() as f64 / (seconds * self.output_rate);
                self.filter
                    .set_io_ratio(ratio, 0)
                    .map_err(|error| error.to_string())?;
                written += self.input.convert(&mut self.filter, tail)?;
            }
        }
        self.ready = 0..written;
        Ok(())
    }
}

struct Samples {
    next: i64,
    end: i64,
    pending: Range<usize>,
    buffer: [Frame; INPUT_BLOCK],
}

impl Samples {
    fn new(source: Range<i64>) -> Self {
        Self {
            next: source.start,
            end: source.end,
            pending: 0..0,
            buffer: [[0.; 2]; INPUT_BLOCK],
        }
    }

    fn seek(&mut self, source: Range<i64>) {
        self.next = source.start;
        self.end = source.end;
        self.pending = 0..0;
    }

    fn refill(
        &mut self,
        source: &mut impl FnMut(i64, &mut [Frame]) -> Result<(), String>,
    ) -> Result<(), String> {
        let pending = self.pending.len();
        let count = (self.end - self.next).min((INPUT_BLOCK - pending) as i64) as usize;
        if count != 0 {
            self.buffer.copy_within(self.pending.clone(), 0);
            self.pending = 0..pending;
            let input = &mut self.buffer[pending..pending + count];
            input.fill([0.; 2]);
            source(self.next, input)?;
            self.next += count as i64;
            self.pending.end += count;
        }
        Ok(())
    }

    fn convert(
        &mut self,
        filter: &mut Soxr<Stereo<f32>>,
        output: &mut [Frame],
    ) -> Result<usize, String> {
        let result = filter
            .process(&self.buffer[self.pending.clone()], output)
            .map_err(|error| error.to_string())?;
        if result.input_frames == 0 && result.output_frames == 0 {
            return Err("Time-track resampler stalled".into());
        }
        self.pending.start += result.input_frames;
        Ok(result.output_frames)
    }
}

fn new_filter(max_ratio: f64) -> Result<Soxr<Stereo<f32>>, String> {
    Soxr::new_with_params(
        max_ratio,
        1.,
        QualitySpec::variable_rate(QualityRecipe::Bits20),
        RuntimeSpec::new(1),
    )
    .map_err(|error| format!("Cannot start time-track resampler: {error}"))
}

fn sample_rates(source: u32, output: u32) -> Result<(f64, f64), String> {
    if !(1_000..=768_000).contains(&source) || !(1_000..=768_000).contains(&output) {
        return Err("Unsupported time-track resampler sample rate".into());
    }
    Ok((f64::from(source), f64::from(output)))
}

fn validate_range(source: &Range<i64>) -> Result<(), String> {
    const MAX_SOURCE_FRAME: i64 = 1 << 48;
    if source.start > source.end
        || source.start < -MAX_SOURCE_FRAME
        || source.end > MAX_SOURCE_FRAME
    {
        return Err("Invalid time-track source range".into());
    }
    Ok(())
}
