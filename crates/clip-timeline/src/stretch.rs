//! Offline pitch and duration transforms for planar audio.

use std::sync::atomic::{AtomicBool, Ordering};

use audio_stretch::{AudioInput, AudioStretch};

const WORK_BUDGET: usize = 256 * 1024 * 1024;
const MAX_CHANNELS: usize = 8;
const MAX_RATE: u32 = 768_000;
const CHUNK_FRAMES: usize = 4096;

/// Changes the length and pitch of planar audio independently.
///
/// Each channel must have the same number of frames. The returned frame count
/// is the input frame count multiplied by `stretch` and rounded to the nearest
/// integer, with a minimum of one frame for nonempty input. Positive `cents`
/// raises pitch. Channels share the same analysis and timing.
///
/// # Examples
///
/// ```
/// # use std::sync::atomic::AtomicBool;
/// use clip_timeline::stretch::transform;
///
/// let input = [0.0; 512];
/// let output = transform(&[&input], 48_000, 1.5, 300.0, &AtomicBool::new(false))?;
/// assert_eq!(output[0].len(), 768);
/// # Ok::<(), String>(())
/// ```
///
/// # Errors
///
/// Returns an error for nonfinite samples, mismatched channel lengths, cancellation,
/// failed allocations, or requests exceeding the working memory budget. Supports
/// one to eight channels, sample rates up to 768 kHz, duration ratios from 0.125
/// through 8, and pitch changes of up to four octaves in either direction.
pub fn transform(
    channels: &[&[f32]],
    rate: u32,
    stretch: f64,
    cents: f64,
    cancel: &AtomicBool,
) -> Result<Vec<Vec<f32>>, String> {
    check_cancel(cancel)?;
    let (frames, output_frames) = checked_lengths(channels, rate, stretch, cents)?;
    if frames == 0 || (frames == output_frames && cents == 0.0) {
        return channels
            .iter()
            .map(|channel| copy_samples(channel, cancel))
            .collect();
    }

    for channel in channels {
        for block in channel.chunks(CHUNK_FRAMES) {
            check_cancel(cancel)?;
            validate_samples(block)?;
        }
    }

    let mut intermediate = Vec::<Vec<f32>>::new();
    let mut stage_input_frames = frames;
    loop {
        let borrowed;
        let input = if intermediate.is_empty() {
            channels
        } else {
            borrowed = intermediate.iter().map(Vec::as_slice).collect::<Vec<_>>();
            &borrowed
        };

        // The engine's silence shortcut can drop pending attacks when doing
        // more than 2x compression in one stage. Keep the first stages at
        // half length and apply the pitch change once, in the final stage.
        let stage_frames = output_frames.max(stage_input_frames.div_ceil(2));
        let final_stage = stage_frames == output_frames;
        let pitch = if final_stage { cents } else { 0.0 };
        let output = process(input, stage_frames, rate, pitch, cancel)?;
        if final_stage {
            return Ok(output);
        }
        stage_input_frames = stage_frames;
        intermediate = output;
    }
}

fn checked_lengths(
    channels: &[&[f32]],
    rate: u32,
    stretch: f64,
    cents: f64,
) -> Result<(usize, usize), String> {
    let channel_count = channels.len();
    if !(1..=MAX_CHANNELS).contains(&channel_count) {
        return Err("Pitch and duration processing requires one to eight channels".into());
    }
    if !(1..=MAX_RATE).contains(&rate) {
        return Err("Unsupported sample rate for pitch and duration processing".into());
    }
    if !(0.125..=8.0).contains(&stretch) || !(-4800.0..=4800.0).contains(&cents) {
        return Err("Pitch or duration change is outside the supported range".into());
    }
    let frames = channels[0].len();
    if channels.iter().any(|channel| channel.len() != frames) {
        return Err("Audio channels have different lengths".into());
    }
    if frames == 0 {
        return Ok((0, 0));
    }

    let output_frames = (frames as f64 * stretch).round().max(1.0) as usize;
    let mut working_frames = frames.saturating_add(output_frames);
    if output_frames < frames.div_ceil(2) {
        // Two intermediate buffers can be live while advancing a stage.
        working_frames = working_frames
            .saturating_add(frames.div_ceil(2))
            .saturating_add(frames.div_ceil(4));
    }
    let identity = output_frames == frames && cents == 0.0;
    // Cover FFT plans, ring buffers and spectral state per channel.
    let scratch_bytes = if identity {
        0
    } else {
        window_size(frames, rate) * 512
    };
    let work_bytes = working_frames
        .saturating_mul(size_of::<f32>())
        .saturating_add(scratch_bytes)
        .saturating_mul(channel_count);
    if work_bytes > WORK_BUDGET {
        return Err(
            "Pitch and duration processing exceeds the 256 MiB working memory budget".into(),
        );
    }
    Ok((frames, output_frames))
}

fn window_size(frames: usize, rate: u32) -> usize {
    // Use the default Signalsmith window for ordinary clips. A window spanning
    // much more than a short clip would analyze mostly silence.
    ((f64::from(rate) * 0.12) as usize)
        .min(frames.saturating_mul(2))
        .max(16)
}

fn copy_samples(channel: &[f32], cancel: &AtomicBool) -> Result<Vec<f32>, String> {
    let mut output = allocate_channel(channel.len())?;
    for block in channel.chunks(CHUNK_FRAMES) {
        check_cancel(cancel)?;
        validate_samples(block)?;
        output.extend_from_slice(block);
    }
    Ok(output)
}

fn allocate_channel(frames: usize) -> Result<Vec<f32>, String> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(frames)
        .map_err(|_| "Could not allocate transformed audio")?;
    Ok(output)
}

fn validate_samples(samples: &[f32]) -> Result<(), String> {
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err("Audio contains nonfinite samples".into());
    }
    Ok(())
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Pitch and duration processing cancelled".into());
    }
    Ok(())
}

/// Exposes a slice starting at an input position and continues with silence
/// during the stretcher's lookahead past the end of the clip.
struct Input<'a> {
    channels: &'a [&'a [f32]],
    offset: usize,
}

impl AudioInput<f32> for Input<'_> {
    fn channels(&self) -> usize {
        self.channels.len()
    }

    fn sample(&self, channel: usize, index: usize) -> f32 {
        self.channels[channel]
            .get(self.offset + index)
            .copied()
            .unwrap_or(0.0)
    }
}

fn process(
    channels: &[&[f32]],
    output_frames: usize,
    rate: u32,
    cents: f64,
    cancel: &AtomicBool,
) -> Result<Vec<Vec<f32>>, String> {
    let mut output = Vec::with_capacity(channels.len());
    for _ in channels {
        check_cancel(cancel)?;
        let mut samples = allocate_channel(output_frames)?;
        samples.resize(output_frames, 0.0);
        output.push(samples);
    }

    let frames = channels[0].len();
    let window = window_size(frames, rate);
    let mut engine = AudioStretch::<f32>::with_seed(0);
    engine.configure(channels.len(), window, window / 4, false);
    let playback_rate = frames as f64 / output_frames as f64;
    engine.set_transpose_semitones((cents / 100.0) as f32, 0.0);
    // Consume the lookahead first so that output frame zero corresponds to
    // input frame zero. Virtual silence supplies the same lookahead at the end.
    let latency = engine.output_seek_length(playback_rate as f32);
    let mut input = Input {
        channels,
        offset: 0,
    };
    engine.output_seek(&input, latency);
    for start in (0..output_frames).step_by(CHUNK_FRAMES) {
        check_cancel(cancel)?;
        let end = (start + CHUNK_FRAMES).min(output_frames);
        // Derive chunk boundaries from absolute positions to keep rounding
        // bounded to one sample across arbitrarily many chunks.
        let first_frame = (start as f64 * playback_rate).round() as usize;
        let last_frame = (end as f64 * playback_rate).round() as usize;
        input.offset = latency + first_frame;
        let mut slices: Vec<_> = output
            .iter_mut()
            .map(|channel| &mut channel[start..end])
            .collect();
        engine.process(&input, last_frame - first_frame, &mut slices, end - start);
        if slices
            .iter()
            .any(|slice| slice.iter().any(|sample| !sample.is_finite()))
        {
            return Err("Pitch and duration processing produced nonfinite samples".into());
        }
    }
    check_cancel(cancel)?;
    Ok(output)
}

#[cfg(test)]
mod tests;
