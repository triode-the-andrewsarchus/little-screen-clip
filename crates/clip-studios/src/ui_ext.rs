//! Shared UI compatibility exports and desktop runtime services.
//!
//! Audio-device and native-dialog discovery stay outside the pure widget crate.
pub use clip_ui::ui_ext::*;

static ZENITY_AVAILABLE: std::sync::LazyLock<bool> =
    std::sync::LazyLock::new(|| little_clip_core::command_available("zenity").is_some());

/// Returns whether the `zenity` native dialog utility is installed and available.
/// The result is cached after the first check to prevent frame drops on the UI thread.
pub fn is_zenity_available() -> bool {
    *ZENITY_AVAILABLE
}

static SHARED_AUDIO_SINK: std::sync::LazyLock<Option<rodio::stream::MixerDeviceSink>> =
    std::sync::LazyLock::new(|| {
        // Interactive instrument previews share this mixer with desktop
        // playback. The default double buffer can exceed 100 ms on ALSA,
        // but 512 frames can put the ALSA PipeWire bridge into a persistent
        // POLLERR loop at 44.1 kHz. Keep one 1024-frame buffer on Linux.
        let frames = if cfg!(target_os = "linux") { 1024 } else { 512 };
        rodio::DeviceSinkBuilder::from_default_device()
            .and_then(|builder| {
                builder
                    .with_buffer_size(rodio::cpal::BufferSize::Fixed(frames))
                    .open_stream()
            })
            .or_else(|_| rodio::DeviceSinkBuilder::open_default_sink())
            .ok()
            .map(|mut s| {
                s.log_on_drop(false);
                s
            })
    });

/// Attaches an initialized source to the shared application audio sink.
///
/// Populate queued sources before connecting: the mixer reads their channel count
/// and sample rate immediately. The caller retains any playback controls.
/// Returns `None` when the shared audio device is unavailable.
pub fn connect_shared_audio_source(source: impl rodio::Source + Send + 'static) -> Option<()> {
    SHARED_AUDIO_SINK.as_ref()?.mixer().add(source);
    Some(())
}

/// Creates a new `rodio::Player` connected to the shared application audio sink.
/// This avoids opening competing audio hardware sinks across preview widgets.
pub fn new_shared_audio_player() -> Option<rodio::Player> {
    SHARED_AUDIO_SINK
        .as_ref()
        .map(|s| rodio::Player::connect_new(s.mixer()))
}

/// Requested device period and playback rate. The fallback device can
/// negotiate a much larger block than the interactive stream requests.
pub fn shared_output_period() -> Option<(u32, u32)> {
    let config = SHARED_AUDIO_SINK.as_ref()?.config();
    let rate = config.sample_rate().get();
    let frames = match config.buffer_size() {
        rodio::cpal::BufferSize::Fixed(n) => *n,
        rodio::cpal::BufferSize::Default => rate / 20,
    };
    Some((frames, rate))
}

/// Sample rate negotiated by the output stream used for desktop playback.
pub fn shared_output_sample_rate() -> Option<u32> {
    Some(SHARED_AUDIO_SINK.as_ref()?.config().sample_rate().get())
}
