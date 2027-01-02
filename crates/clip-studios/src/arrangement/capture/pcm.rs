use super::{Fault, State, Take, device};
use clip_timeline::Audio;
use rodio::cpal::{DeviceId, FromSample, InputStreamTimestamp, Sample, traits::StreamTrait};
use rtrb::{Consumer, Producer, RingBuffer};
use std::{
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering::{Relaxed, Release},
        },
    },
    thread,
    time::{Duration, Instant},
};

// Reserve at most 64 MiB for PCM. Audio::planar can briefly copy that PCM as it
// freezes each channel and builds its waveform summary on the recording worker.
const TAKE_SAMPLES: usize = 64 * 1024 * 1024 / size_of::<f32>();
const QUEUE_SAMPLES: usize = 1024 * 1024;
const BATCH_SAMPLES: usize = 2048;
const IDLE_POLL: Duration = Duration::from_millis(5);
const NO_DATA_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn record(
    selected: Option<DeviceId>,
    channels: Vec<usize>,
    state: Arc<State>,
    cancel: &AtomicBool,
) -> Result<Take, String> {
    if state.stopped() {
        return Err("Recording stopped before audio input was opened".into());
    }
    let needed = channels
        .iter()
        .copied()
        .max()
        .ok_or("Select an input channel")?
        + 1;
    let (device, config) = device::select(selected, needed)?;
    let rate = config.sample_rate();
    let count = channels.len();
    let limit = TAKE_SAMPLES / count;
    let buffered = ((rate as usize / 4).max(1024) * count).min(QUEUE_SAMPLES);
    let (input, mut pcm) = buffers(channels, config.channels().into(), buffered, limit, &state);
    if state.stopped() {
        return Err("Recording stopped before audio input was opened".into());
    }
    let stream = device::open(&device, &config, input, Arc::clone(&state))?;
    // Some hosts begin capture when the stream is built. Preserve any samples already
    // delivered if startup reports a device fault or Stop arrives during the open.
    let played = if state.stopped() {
        Ok(())
    } else {
        stream.play()
    };
    if played.is_err() {
        state.fail(Fault::Device);
    }
    state.rate.store(rate, Relaxed);
    pcm.collect(&state);
    // End device callbacks before draining any samples that were already accepted.
    drop(stream);
    if cancel.load(Relaxed) {
        return Err("Recording was cancelled".into());
    }
    pcm.drain(&state);
    if let Err(error) = played
        && state.frames.load(Relaxed) == 0
    {
        return Err(format!("Could not start audio input: {error}"));
    }
    pcm.finish(rate, &state)
}

fn buffers(
    channels: Vec<usize>,
    input_channels: usize,
    capacity: usize,
    limit: usize,
    state: &Arc<State>,
) -> (Input, Pcm) {
    let (tx, rx) = RingBuffer::new(capacity);
    let (stamp_tx, stamp_rx) = RingBuffer::new(1);
    let count = channels.len();
    (
        Input {
            channels,
            input_channels,
            remaining: limit,
            samples: tx,
            stamp: stamp_tx,
            sent_stamp: false,
            state: Arc::clone(state),
        },
        Pcm {
            samples: rx,
            stamp: stamp_rx,
            channels: vec![Vec::new(); count],
            limit,
            exhausted: false,
        },
    )
}

pub(super) struct Input {
    channels: Vec<usize>,
    input_channels: usize,
    remaining: usize,
    samples: Producer<f32>,
    stamp: Producer<Instant>,
    sent_stamp: bool,
    state: Arc<State>,
}

impl Input {
    pub fn push<T: Sample>(&mut self, samples: &[T], stamp: InputStreamTimestamp)
    where
        f32: FromSample<T>,
    {
        if self.state.stopped() {
            return;
        }
        let count = self.channels.len();
        let requested = (samples.len() / self.input_channels).min(self.remaining);
        let frames = requested.min(self.samples.slots() / count);
        if frames > 0 && !self.sent_stamp {
            let now = Instant::now();
            let elapsed = stamp
                .callback
                .duration_since(&stamp.capture)
                .unwrap_or_default();
            let _ = self.stamp.push(now.checked_sub(elapsed).unwrap_or(now));
            self.sent_stamp = true;
        }
        let selected = samples.chunks_exact(self.input_channels).flat_map(|frame| {
            self.channels.iter().map(move |&source| {
                frame
                    .get(source)
                    .map_or(0.0, |&value| finite(f32::from_sample(value)))
            })
        });
        // Queue whole frames directly into preallocated storage. Only this callback writes
        // it, so available slots can only increase while it prepares the write.
        let queued = self
            .samples
            .write_chunk_uninit(frames * count)
            .map_or(0, |chunk| chunk.fill_from_iter(selected) / count);
        self.remaining -= queued;
        if queued < requested {
            self.state.fail(Fault::Overrun);
        } else if self.remaining == 0 {
            self.state.fail(Fault::Limit);
        } else if !samples.len().is_multiple_of(self.input_channels) {
            self.malformed();
        }
    }

    pub fn malformed(&self) {
        self.state.fail(Fault::Format);
    }
}

fn finite(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

struct Pcm {
    samples: Consumer<f32>,
    stamp: Consumer<Instant>,
    channels: Vec<Vec<f32>>,
    limit: usize,
    exhausted: bool,
}

impl Pcm {
    fn collect(&mut self, state: &State) {
        let mut last_data = Instant::now();
        while !state.stopped() {
            if self.drain(state) {
                last_data = Instant::now();
            } else if last_data.elapsed() >= NO_DATA_TIMEOUT {
                state.fail(Fault::NoData);
            } else {
                thread::sleep(IDLE_POLL);
            }
        }
    }

    fn drain(&mut self, state: &State) -> bool {
        if self.exhausted {
            return false;
        }
        let available = self.samples.slots();
        if available == 0 {
            return false;
        }
        if let Ok(stamp) = self.stamp.pop() {
            let _ = state.first_sample.set(stamp);
        }
        let mut batch = [0.; BATCH_SAMPLES];
        let count = self.channels.len();
        let batch_len = (batch.len() / count) * count;
        for offset in (0..available).step_by(batch_len) {
            let len = (available - offset).min(batch_len);
            let (samples, _) = self.samples.pop_partial_slice(&mut batch[..len]);
            if !self.append(samples, state) {
                self.exhausted = true;
                state.fail(Fault::Memory);
                break;
            }
        }
        true
    }

    fn append(&mut self, samples: &[f32], state: &State) -> bool {
        let count = self.channels.len();
        let total = self.channels[0].len() + samples.len() / count;
        for channel in &mut self.channels {
            if channel.capacity() < total {
                let capacity = total
                    .max(channel.capacity().saturating_mul(2))
                    .min(self.limit);
                if channel.try_reserve_exact(capacity - channel.len()).is_err() {
                    return false;
                }
            }
        }
        for (index, (channel, peak)) in self.channels.iter_mut().zip(&state.peak).enumerate() {
            let mut magnitude = 0.0_f32;
            let values = samples
                .iter()
                .skip(index)
                .step_by(count)
                .copied()
                .inspect(|value| {
                    magnitude = magnitude.max(value.abs());
                });
            channel.extend(values);
            peak.fetch_max(magnitude.to_bits(), Relaxed);
        }
        state.frames.store(total as u64, Release);
        true
    }

    fn finish(self, rate: u32, state: &State) -> Result<Take, String> {
        let warning = state.warning();
        if self.channels[0].is_empty() {
            return Err(warning.unwrap_or_else(|| "No audio was captured".into()));
        }
        Ok(Take {
            audio: Audio::planar(rate, self.channels)?,
            first_sample: *state
                .first_sample
                .get()
                .ok_or("Missing capture timestamp")?,
            warning,
        })
    }
}

#[cfg(test)]
mod tests;
