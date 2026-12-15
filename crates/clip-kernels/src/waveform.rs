use super::types::PeakBlock;
use std::sync::atomic::{AtomicBool, Ordering};

/// Snaps a time within planar audio samples to the nearest zero crossing.
/// Prefers positive crossings and falls back to the quietest sample if none exists.
pub fn snap_samples_to_zero_crossing(
    ch1: &[f32],
    ch2: Option<&[f32]>,
    sample_rate: u32,
    time_sec: f32,
    search_radius_frames: usize,
) -> f32 {
    let frames = ch2.map_or(ch1.len(), |right| ch1.len().min(right.len()));
    if frames == 0 || sample_rate == 0 {
        return time_sec;
    }

    let target_frame = (time_sec * sample_rate as f32).round().max(0.0) as usize;
    let target_frame = target_frame.min(frames.saturating_sub(1));

    let start_frame = target_frame.saturating_sub(search_radius_frames);
    let end_frame = target_frame
        .saturating_add(search_radius_frames)
        .min(frames.saturating_sub(1));

    if start_frame >= end_frame {
        return target_frame as f32 / sample_rate as f32;
    }

    let mut best_crossing: Option<(usize, f32)> = None;
    let mut best_min_amp = (target_frame, f32::MAX);

    for i in start_frame..end_frame {
        let s1_cur = ch1[i];
        let s1_next = ch1[i + 1];

        let (s2_cur, _s2_next) = if let Some(c2) = ch2 {
            (c2[i], c2[i + 1])
        } else {
            (0.0, 0.0)
        };

        let amp_cur = s1_cur.abs() + s2_cur.abs();
        let dist = (i as isize - target_frame as isize).abs() as f32;

        if amp_cur < best_min_amp.1 {
            best_min_amp = (i, amp_cur);
        }

        // Zero-crossing check on ch1
        let is_crossing = (s1_cur <= 0.0 && s1_next >= 0.0) || (s1_cur >= 0.0 && s1_next <= 0.0);
        if is_crossing {
            let frame_cand = if s1_cur.abs() <= s1_next.abs() {
                i
            } else {
                i + 1
            };
            let is_pos_going = s1_cur <= 0.0 && s1_next >= 0.0;
            let pos_bonus = if is_pos_going { 0.0 } else { 5.0 };
            let cost = dist + pos_bonus;
            if best_crossing.is_none_or(|(_, best_cost)| cost < best_cost) {
                best_crossing = Some((frame_cand, cost));
            }
        }
    }

    let chosen_frame = best_crossing.map_or(best_min_amp.0, |(frame, _)| frame);

    chosen_frame as f32 / sample_rate as f32
}

/// Streaming three-band waveform color shared by studio peaks and file previews.
///
/// Retains crossover filter history between blocks, without retaining audio samples.
pub struct WaveformColor {
    alpha_bass: f32,
    alpha_mid: f32,
    lp_bass: f32,
    lp_mid: f32,
    energy: [f32; 3],
    count: usize,
}

impl WaveformColor {
    /// Creates a bass/mid/treble crossover for the sample rate in Hz.
    pub fn new(sample_rate: f32) -> Self {
        let alpha = |cutoff: f32| {
            (1.0 - (-2.0 * std::f32::consts::PI * cutoff / sample_rate.max(1.0)).exp())
                .clamp(0.001, 0.999)
        };
        Self {
            alpha_bass: alpha(250.0),
            alpha_mid: alpha(2500.0),
            lp_bass: 0.0,
            lp_mid: 0.0,
            energy: [0.0; 3],
            count: 0,
        }
    }
    /// Accumulates one sample; non-finite input is treated as silence.
    #[inline]
    pub fn push(&mut self, sample: f32) {
        let s = if sample.is_finite() { sample } else { 0.0 };
        self.lp_bass += self.alpha_bass * (s - self.lp_bass);
        self.lp_mid += self.alpha_mid * (s - self.lp_mid);
        let bands = [self.lp_bass, self.lp_mid - self.lp_bass, s - self.lp_mid];
        for (energy, band) in self.energy.iter_mut().zip(bands) {
            *energy += band * band;
        }
        self.count += 1;
    }
    /// Accumulates a contiguous channel block and returns its bounded absolute peak.
    pub fn push_samples(&mut self, samples: &[f32]) -> f32 {
        let mut peak = 0.0_f32;
        for &sample in samples {
            self.push(sample);
            if sample.is_finite() {
                peak = peak.max(sample.abs().min(1.0));
            }
        }
        peak
    }
    /// Returns this block's color and clears its energies, preserving filter history.
    pub fn take_color(&mut self) -> [u8; 3] {
        let chunk_len = self.count.max(1) as f32;
        let w_bass = (self.energy[0] / chunk_len).sqrt() * 1.2;
        let w_mid = (self.energy[1] / chunk_len).sqrt() * 1.8;
        let w_treble = (self.energy[2] / chunk_len).sqrt() * 2.6;
        let total_w = w_bass + w_mid + w_treble;

        let rgb = if total_w > 1e-5 {
            let rb = (w_bass / total_w).clamp(0.0, 1.0);
            let rm = (w_mid / total_w).clamp(0.0, 1.0);
            let rt = (w_treble / total_w).clamp(0.0, 1.0);
            let r = ((rb * 1.45 + rm * 0.20) * 255.0).clamp(25.0, 255.0) as u8;
            let g = ((rm * 1.45 + rb * 0.15) * 255.0).clamp(25.0, 255.0) as u8;
            let b = (rt * 1.65 * 255.0).clamp(30.0, 255.0) as u8;
            [r, g, b]
        } else {
            [56, 189, 248]
        };

        self.energy = [0.0; 3];
        self.count = 0;
        rgb
    }
}

pub fn build_peak_pyramid(
    samples: &[f32],
    sample_rate: f32,
) -> (Vec<PeakBlock>, Vec<PeakBlock>, Vec<PeakBlock>) {
    build_peak_pyramid_inner(samples, sample_rate, None).unwrap_or_default()
}

pub fn build_peak_pyramid_cancellable(
    samples: &[f32],
    sample_rate: f32,
    cancelled: &AtomicBool,
) -> Option<(Vec<PeakBlock>, Vec<PeakBlock>, Vec<PeakBlock>)> {
    build_peak_pyramid_inner(samples, sample_rate, Some(cancelled))
}

fn build_peak_pyramid_inner(
    samples: &[f32],
    sample_rate: f32,
    cancelled: Option<&AtomicBool>,
) -> Option<(Vec<PeakBlock>, Vec<PeakBlock>, Vec<PeakBlock>)> {
    let is_cancelled = || cancelled.is_some_and(|flag| flag.load(Ordering::Acquire));
    if samples.is_empty() {
        return Some((Vec::new(), Vec::new(), Vec::new()));
    }

    let mut color = WaveformColor::new(sample_rate);

    // Level 0: 64 samples per block (~1.4ms resolution at 44.1kHz)
    let lvl0_len = samples.len().div_ceil(64);
    let mut lvl0 = Vec::with_capacity(lvl0_len);
    for (chunk_index, chunk) in samples.chunks(64).enumerate() {
        if chunk_index.is_multiple_of(1024) && is_cancelled() {
            return None;
        }
        let mut mn = 0.0f32;
        let mut mx = 0.0f32;

        for &s in chunk {
            if s < mn {
                mn = s;
            }
            if s > mx {
                mx = s;
            }
            color.push(s);
        }
        let rgb = color.take_color();

        lvl0.push(PeakBlock {
            min: mn,
            max: mx,
            rgb,
        });
    }

    // Level 1: 1024 samples per block (16 lvl0 blocks)
    let lvl1_len = lvl0.len().div_ceil(16);
    let mut lvl1 = Vec::with_capacity(lvl1_len);
    for (chunk_index, chunk) in lvl0.chunks(16).enumerate() {
        if chunk_index.is_multiple_of(1024) && is_cancelled() {
            return None;
        }
        let mut mn = 0.0f32;
        let mut mx = 0.0f32;
        let mut r_sum = 0u32;
        let mut g_sum = 0u32;
        let mut b_sum = 0u32;
        for b in chunk {
            if b.min < mn {
                mn = b.min;
            }
            if b.max > mx {
                mx = b.max;
            }
            r_sum += b.rgb[0] as u32;
            g_sum += b.rgb[1] as u32;
            b_sum += b.rgb[2] as u32;
        }
        let count = chunk.len() as u32;
        let rgb = [
            r_sum.checked_div(count).map_or(56, |v| v as u8),
            g_sum.checked_div(count).map_or(189, |v| v as u8),
            b_sum.checked_div(count).map_or(248, |v| v as u8),
        ];
        lvl1.push(PeakBlock {
            min: mn,
            max: mx,
            rgb,
        });
    }

    // Level 2: 16384 samples per block (16 lvl1 blocks)
    let lvl2_len = lvl1.len().div_ceil(16);
    let mut lvl2 = Vec::with_capacity(lvl2_len);
    for (chunk_index, chunk) in lvl1.chunks(16).enumerate() {
        if chunk_index.is_multiple_of(1024) && is_cancelled() {
            return None;
        }
        let mut mn = 0.0f32;
        let mut mx = 0.0f32;
        let mut r_sum = 0u32;
        let mut g_sum = 0u32;
        let mut b_sum = 0u32;
        for b in chunk {
            if b.min < mn {
                mn = b.min;
            }
            if b.max > mx {
                mx = b.max;
            }
            r_sum += b.rgb[0] as u32;
            g_sum += b.rgb[1] as u32;
            b_sum += b.rgb[2] as u32;
        }
        let count = chunk.len() as u32;
        let rgb = [
            r_sum.checked_div(count).map_or(56, |v| v as u8),
            g_sum.checked_div(count).map_or(189, |v| v as u8),
            b_sum.checked_div(count).map_or(248, |v| v as u8),
        ];
        lvl2.push(PeakBlock {
            min: mn,
            max: mx,
            rgb,
        });
    }

    Some((lvl0, lvl1, lvl2))
}
