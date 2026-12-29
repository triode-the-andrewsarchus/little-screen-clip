//! Core audio data structures, metadata, waveforms, and DSP filter chains.

use std::sync::Arc;

/// Downsampled audio waveform peaks and optional spectral frequency coloring for UI display.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct AudioWaveform {
    /// Native mirrored mel thumbnail, shared by screen and desktop mirrors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dadaspec: Option<crate::ImageThumbnail>,
    /// Number of audio channels (1 = mono, 2 = stereo).
    pub channels: u16,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Total duration in milliseconds.
    pub duration_ms: u64,
    /// Peak amplitude values for channel 1 (values in `[0.0, 1.0]`).
    pub ch1_peaks: Vec<f32>,
    /// Optional peak amplitude values for channel 2.
    pub ch2_peaks: Option<Vec<f32>>,
    /// 3-band spectral frequency colors per bar (`[R, G, B]`).
    pub spectral_colors: Option<Vec<[u8; 3]>>,
    /// Whether this waveform represents a truncated snippet rather than the full file.
    #[serde(default)]
    pub is_snippet: bool,
    /// Millisecond start offset of the snippet within the file.
    #[serde(default)]
    pub snippet_start_ms: u64,
    /// Duration of the snippet in milliseconds.
    #[serde(default)]
    pub snippet_duration_ms: u64,
}

/// Basic audio file metadata extracted via container probing.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioMetadata {
    /// Total duration in milliseconds.
    pub duration_ms: u64,
    /// Sample rate in Hz.
    pub sample_rate: u32,
    /// Number of audio channels.
    pub channels: u16,
    /// Container or codec format name (e.g. `"WAV"`, `"FLAC"`, `"MP3"`).
    pub format: String,
}

pub use clip_kernels::types::*;

/// Comprehensive audio analysis data containing raw PCM samples, peak pyramids,
/// spectrogram image, ColorChord note ribbon, spectral colors, and transient onset points.
/// Progress snapshots share immutable buffers with the final analysis.
#[derive(Debug, Clone, Default)]
pub struct FullAudioAnalysis {
    /// Optional complete prepared PCM WAV, shared with playback without a UI-thread decode.
    pub decoded_source: Option<Arc<[u8]>>,
    pub channels: u16,
    pub sample_rate: u32,
    pub duration_ms: u64,
    pub total_frames: usize,
    pub ch1_samples: Arc<[f32]>,
    pub ch2_samples: Option<Arc<[f32]>>,
    pub overview_peaks1: Arc<[f32]>,
    pub overview_peaks2: Option<Arc<[f32]>>,
    pub peaks_lvl0_ch1: Arc<[PeakBlock]>,
    pub peaks_lvl0_ch2: Option<Arc<[PeakBlock]>>,
    pub peaks_lvl1_ch1: Arc<[PeakBlock]>,
    pub peaks_lvl1_ch2: Option<Arc<[PeakBlock]>>,
    pub peaks_lvl2_ch1: Arc<[PeakBlock]>,
    pub peaks_lvl2_ch2: Option<Arc<[PeakBlock]>>,
    pub spectrogram_width: usize,
    pub spectrogram_height: usize,
    pub spectrogram_rgba: Arc<[u8]>,
    pub note_strip_width: usize,
    pub note_strip_height: usize,
    pub note_strip_rgba: Arc<[u8]>,
    pub note_strip_info: Arc<[ColorChordNoteInfo]>,
    pub spectral_colors: Arc<[[u8; 3]]>,
    pub transients: Arc<[f32]>,
    pub is_transients_ready: bool,
    pub is_spectrogram_ready: bool,
    pub ultrasonic_roi: Arc<[f32]>,
    pub ultrasonic_peak_times: Arc<[f32]>,
    pub is_truncated: bool,
    pub truncation_warning: Option<String>,
}

/// Incremental progress stages emitted during progressive background audio decoding.
#[derive(Debug, Clone)]
pub enum AudioAnalysisProgress {
    /// An optional passive tracker arrangement and instrument excerpt.
    TrackerReady(super::TrackerPreview),
    /// Stage 1: Waveform ready! PCM samples, peak pyramids, overview peaks, duration, metadata.
    WaveformReady(Box<FullAudioAnalysis>),
    /// Stage 2: Transients ready!
    TransientsReady(Arc<[f32]>),
    /// Stage 3: Spectrogram, 3-band colors, and ColorChord note ribbon ready!
    SpectrogramAndNotesReady {
        spectrogram_width: usize,
        spectrogram_height: usize,
        spectrogram_rgba: Arc<[u8]>,
        note_strip_width: usize,
        note_strip_height: usize,
        note_strip_rgba: Arc<[u8]>,
        note_strip_info: Arc<[ColorChordNoteInfo]>,
        spectral_colors: Arc<[[u8; 3]]>,
        ultrasonic_roi: Arc<[f32]>,
        ultrasonic_peak_times: Arc<[f32]>,
    },
    /// All processing stages complete.
    Complete,
    /// An error occurred during audio processing.
    Failed(String),
}
