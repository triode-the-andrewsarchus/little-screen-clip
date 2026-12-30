//! Requests to the separately linked FFmpeg library worker.

use crate::process::CommandRequest;
pub use clip_media_protocol::playback;
pub use clip_media_protocol::{
    AUDIO_FORMATS, AudioFilter, AudioInput, AudioRender, EncodedVideoFrame, VIDEO_FORMATS,
    VideoFrame, VideoPreview, VideoStream, VideoTimeline,
};
use std::path::PathBuf;

/// Builds a metadata request. The caller supplies a pinned content input and
/// retains its existing timeout, cancellation and output-size policy.
pub fn probe_request(formats: &str) -> CommandRequest {
    CommandRequest::new(worker_path())
        .args(["probe", formats])
        .resource_limit(rustix::process::Resource::As, 2 * 1024 * 1024 * 1024)
        .resource_limit(rustix::process::Resource::Cpu, 30)
        .die_with_parent()
        .max_output_bytes(64 * 1024)
}

/// Probes an already guarded media descriptor with the selected demuxers.
///
/// Worker callers retain the authority to read the current file. Only the
/// bounded, successfully parsed worker reply is shared. Demuxer allowlists
/// are part of the key, so a broad probe cannot bypass a stricter one.
///
/// # Errors
/// Returns a probe, cancellation, output-limit or source-validation error.
pub fn probe_streams(
    file: &std::fs::File,
    formats: &'static str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<serde_json::Value, String> {
    use crate::{file_source::FileSource, preview_cache::Cache};
    static REPLIES: Cache<&'static str, Vec<u8>> = Cache::new(4 << 20);
    let source = FileSource::capture_file(file)?;
    if source.check().is_err() {
        // A pinned, unlinked audio input can still be read by its owner.
        // Never remember it or reopen its old name.
        return query_streams(file, formats, cancel).map(|(value, _)| value);
    }
    let mut fresh = None;
    let bytes = REPLIES.load(&source, formats, cancel, || {
        let (value, bytes) = query_streams(file, formats, cancel)?;
        fresh = Some(value);
        let charge = bytes.capacity();
        Ok((bytes, charge))
    })?;
    source.check_file(file)?;
    match fresh {
        Some(value) => Ok(value),
        None => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
    }
}

fn query_streams(
    file: &std::fs::File,
    formats: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(serde_json::Value, Vec<u8>), String> {
    let output = probe_request(formats)
        .preview_worker()
        .arg_owned_content_file(file.try_clone().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?
        .timeout(std::time::Duration::from_secs(3))
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() || output.stdout_truncated {
        return Err("Cannot inspect media. Check the file or open externally.".to_owned());
    }
    let parsed: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    if !parsed["streams"].is_array() {
        return Err("Missing media streams".to_owned());
    }
    Ok((parsed, output.stdout))
}

/// Builds a bounded packed-float audio decoding request for native format bridges.
///
/// The caller supplies a pinned input. Output is little-endian interleaved
/// `f32` PCM at the source rate and channel count, capped at 256 MiB.
pub fn decode_audio_request(formats: &str) -> CommandRequest {
    CommandRequest::new(worker_path())
        .args(["decode-audio", formats])
        .resource_limit(rustix::process::Resource::As, 2 * 1024 * 1024 * 1024)
        .die_with_parent()
        .max_output_bytes(256 * 1024 * 1024)
}

/// Builds a library audio render request without opening input or output paths.
///
/// Append owned content handles in input order and direct stdout to an owned
/// seekable staging file. Accepted-write callers use `build_command` and retain
/// their existing cancellation/reaping lifetime, without a preview timeout.
///
/// # Errors
/// Returns an error if settings cannot be serialized or exceed the wire budget.
pub fn render_audio_request(settings: &AudioRender) -> Result<CommandRequest, String> {
    settings_request("render-audio", settings)
}

/// Builds a render request retaining an explicit staging descriptor.
///
/// This variant leaves stdout available for bounded command supervision.
/// Append owned input descriptors after this request's output argument.
///
/// # Errors
/// Returns settings serialization or staging-handle inheritance errors.
pub fn render_audio_to_request(
    settings: &AudioRender,
    output: &std::fs::File,
) -> Result<CommandRequest, String> {
    let (request, descriptor) = render_audio_request(settings)?
        .inherit_handle(output)
        .map_err(|error| error.to_string())?;
    Ok(request.arg(format!("--output=/proc/self/fd/{descriptor}")))
}

/// Builds a bounded still-frame request using a pinned content input.
///
/// # Errors
/// Returns a serialization or request-budget error.
pub fn video_frame_request(settings: &VideoFrame) -> Result<CommandRequest, String> {
    Ok(settings_request("video-frame", settings)?.max_output_bytes(32 * 1024 * 1024 + 1028))
}

/// Builds a sampled MJPEG preview request retaining one source decoder.
///
/// # Errors
/// Returns settings serialization or request-budget errors.
pub fn video_preview_request(settings: &VideoPreview) -> Result<CommandRequest, String> {
    Ok(settings_request("video-preview", settings)?.max_output_bytes(32 * 1024 * 1024))
}

/// Builds a sequential keyframe-column timeline fallback request.
///
/// # Errors
/// Returns settings serialization or request-budget errors.
pub fn video_timeline_request(settings: &VideoTimeline) -> Result<CommandRequest, String> {
    Ok(settings_request("video-timeline", settings)?.max_output_bytes(4 * 1024 * 1024))
}

/// Checks process completion and parses the actual decoded frame record.
///
/// # Errors
/// Returns child-failure, truncation or malformed-response errors.
pub fn decode_video_frame<'a>(
    output: &'a crate::process::CommandOutput,
    settings: &VideoFrame,
) -> Result<Option<EncodedVideoFrame<'a>>, String> {
    if !output.status.success() || output.stdout_truncated {
        return Err("Video frame decode failed or exceeded its output budget".into());
    }
    clip_media_protocol::parse_video_frame(&output.stdout, settings.width, settings.height)
}

/// Builds an owned streaming playback request. The caller supplies a pinned input,
/// pumps the bounded protocol off the UI thread, and kills/reaps the child on stop.
///
/// # Errors
/// Returns serialization or settings-budget errors.
pub fn playback_request(settings: &playback::Settings) -> Result<CommandRequest, String> {
    settings_request("playback", settings)
}

/// Builds a bounded read request for the player's embedded subtitle ordinal.
///
/// # Errors
/// Returns a settings serialization or request-budget error.
pub fn subtitle_track_request(track: u32) -> Result<CommandRequest, String> {
    Ok(settings_request("subtitle-track", &track)?.max_output_bytes(playback::MAX_SUBTITLE_BYTES))
}

fn settings_request(
    mode: &str,
    settings: &impl serde::Serialize,
) -> Result<CommandRequest, String> {
    let settings = serde_json::to_string(settings).map_err(|error| error.to_string())?;
    if settings.len() > clip_media_protocol::MAX_SETTINGS_BYTES {
        return Err("Media worker settings exceed their budget".into());
    }
    Ok(CommandRequest::new(worker_path())
        .resource_limit(rustix::process::Resource::Core, 0)
        .args([mode, &settings])
        .die_with_parent())
}

fn worker_path() -> PathBuf {
    if let Some(path) = std::env::var_os("LITTLE_CLIP_MEDIA_WORKER") {
        return path.into();
    }
    if let Ok(executable) = std::env::current_exe()
        && let Some(parent) = executable.parent()
    {
        let sibling = parent.join("clip-media-worker");
        if sibling.is_file() {
            return sibling;
        }
        let companion = parent.join("media-helper/clip-media-worker");
        if companion.is_file() {
            return companion;
        }
        // Cargo test executables live one directory below application binaries.
        if parent.file_name().is_some_and(|name| name == "deps")
            && let Some(profile) = parent.parent()
        {
            let sibling = profile.join("clip-media-worker");
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    "clip-media-worker".into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_cached_probe_cannot_widen_a_demuxer_allowlist_or_ignore_cancellation() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/video/synthetic.m2v");
        let file = std::fs::File::open(path).unwrap();
        let active = AtomicBool::new(false);
        let first = probe_streams(&file, "mpegvideo", &active).unwrap();
        assert_eq!(first["streams"][0]["codec_name"], "mpeg2video");
        assert!(probe_streams(&file, "wav", &active).is_err());
        assert!(probe_streams(&file, "mpegvideo", &AtomicBool::new(true)).is_err());
        assert_eq!(probe_streams(&file, "mpegvideo", &active).unwrap(), first);
    }
}
