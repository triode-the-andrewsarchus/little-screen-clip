//! Frame and amplitude limits shared by waveform display and export.

use little_clip_core::audio::types::FullAudioAnalysis;

/// Timing has to stay finite throughout ruler and frame calculations.
pub(super) fn valid_time_window(start: f32, duration: f32, track_duration: f32) -> bool {
    start.is_finite()
        && duration.is_finite()
        && (start + duration.max(0.0001)).is_finite()
        && track_duration.is_finite()
        && track_duration >= 0.0
}

pub(super) struct WaveformFrames {
    pub total: usize,
    pub rate: f32,
    pub start: usize,
    pub end: usize,
}

impl WaveformFrames {
    pub fn new(analysis: &FullAudioAnalysis, start: f32, duration: f32) -> Option<Self> {
        let total = analysis.total_frames.min(analysis.ch1_samples.len());
        if total == 0 || analysis.sample_rate == 0 {
            return None;
        }
        let rate = analysis.sample_rate as f32;
        Some(Self {
            total,
            rate,
            start: ((start * rate).floor() as usize).min(total),
            end: (((start + duration) * rate).ceil() as usize).min(total),
        })
    }
}

pub(super) fn display_amplitude(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

pub(super) fn waveform_ticks(
    start: f32,
    duration: f32,
    interval: f32,
) -> impl Iterator<Item = f32> {
    let first = (start / interval).floor() * interval;
    let last = start + duration + interval * 0.5;
    std::iter::successors(Some(first), move |previous| {
        let next = previous + interval;
        (next > *previous).then_some(next)
    })
    .take(4096)
    .take_while(move |tick| tick.is_finite() && *tick <= last)
}
