//! Requests to the separately linked FFmpeg library worker.

use crate::process::{CommandError, CommandOutput, CommandRequest, bundled_companion};
pub use clip_media_protocol::playback;
pub use clip_media_protocol::{
    AUDIO_FORMATS, AudioFilter, AudioInput, AudioRender, EncodedVideoFrame, VIDEO_FORMATS,
    VideoFrame, VideoPreview, VideoStream, VideoTimeline, bpg_plane_size, playback_dimensions,
};
use clip_media_protocol::{
    MAX_PCM_BYTES, MAX_POSTER_BYTES, MAX_PROBE_BYTES, POSTER_EDGE, timeline,
};
use std::{
    fs::File,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

/// Builds a metadata request. The caller supplies a pinned content input and
/// retains its existing timeout, cancellation and output-size policy.
pub fn probe_request(formats: &str) -> CommandRequest {
    inspection_request("probe", formats).max_output_bytes(MAX_PROBE_BYTES)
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
    file: &File,
    formats: &'static str,
    cancel: &AtomicBool,
) -> Result<serde_json::Value, String> {
    cached_probe(file, formats, cancel, || header_only(file, formats, cancel))
        .map(|reply| reply.header)
}

/// Shared media header and optional encoded poster for the first ordinary
/// video stream. Callers still enforce their thumbnail decoder limits.
pub struct Reply<T = serde_json::Value> {
    /// Bounded stream and container metadata.
    pub header: T,
    /// Absent for a cached header-only probe or a video without a usable frame.
    pub poster_png: Option<Arc<[u8]>>,
}

fn header_only(file: &File, formats: &str, cancel: &AtomicBool) -> Result<Reply<Vec<u8>>, String> {
    let header = run_probe(file, probe_request(formats), Duration::from_secs(3), cancel)?;
    Ok(Reply {
        header,
        poster_png: None,
    })
}

/// Requests the small first frame with a cold video probe. Both timeline
/// and thumbnail workers can ask for this record without decoding twice.
///
/// # Errors
/// Returns a metadata, source validation, limit or cancellation error.
pub fn video_strip_probe(file: &File, cancel: &AtomicBool) -> Result<Reply, String> {
    cached_probe(file, VIDEO_FORMATS, cancel, || {
        let request = inspection_request("video-poster", VIDEO_FORMATS)
            .max_output_bytes(4 + MAX_PROBE_BYTES + MAX_POSTER_BYTES);
        let Ok(bytes) = run_probe(file, request, Duration::from_secs(3), cancel) else {
            // An older worker may only support a standalone probe. Keep the
            // original revision checks around both attempts.
            return header_only(file, VIDEO_FORMATS, cancel);
        };
        let (header, frame) = clip_media_protocol::preview_parts(&bytes)?;
        if frame.len() > MAX_POSTER_BYTES {
            return Err("Video poster exceeds its budget".into());
        }
        let poster_png = clip_media_protocol::parse_video_frame(frame, POSTER_EDGE, POSTER_EDGE)?
            .map(|frame| Arc::from(frame.png));
        Ok(Reply {
            header: header.to_vec(),
            poster_png,
        })
    })
}

// The worker can return a probe and a decoded waveform input in one pass.
// Only the small JSON header is shared with ordinary metadata readers. The
// caller on a cache miss owns the payload until it has summarized the audio.
pub(crate) struct PackedAudio {
    pub bytes: Vec<u8>,
    pub prefix: usize,
}

pub(crate) fn preview_audio(
    file: &File,
    formats: &'static str,
    cancel: &AtomicBool,
) -> Result<(serde_json::Value, Option<PackedAudio>), String> {
    let mut fresh = None;
    let value = cached_probe(file, formats, cancel, || {
        let request = inspection_request("preview-audio", formats)
            .max_output_bytes(4 + MAX_PROBE_BYTES + MAX_PCM_BYTES);
        let bytes = run_probe(file, request, Duration::from_secs(30), cancel)?;
        let (header, pcm) = clip_media_protocol::audio_preview_parts(&bytes)?;
        let prefix = bytes.len() - pcm.len();
        let header = header.to_vec();
        fresh = Some(PackedAudio { bytes, prefix });
        Ok(Reply {
            header,
            poster_png: None,
        })
    })?;
    Ok((value.header, fresh))
}

fn cached_probe(
    file: &File,
    formats: &'static str,
    cancel: &AtomicBool,
    query: impl FnOnce() -> Result<Reply<Vec<u8>>, String>,
) -> Result<Reply, String> {
    use crate::{file_source::FileSource, preview_cache::Cache};
    static REPLIES: Cache<&'static str, Reply<Vec<u8>>> = Cache::new(4 << 20);
    let source = FileSource::capture_file(file)?;
    if source.check().is_err() {
        // A pinned, unlinked media input can still be read by its owner.
        // Never remember it or reopen its old name.
        let reply = query()?;
        return Ok(Reply {
            header: parse_probe(&reply.header)?,
            poster_png: reply.poster_png,
        });
    }
    let mut fresh = None;
    let reply = REPLIES.load(&source, formats, cancel, || {
        let reply = query()?;
        fresh = Some(parse_probe(&reply.header)?);
        let charge = reply.header.capacity() + reply.poster_png.as_deref().map_or(0, <[u8]>::len);
        Ok((reply, charge))
    })?;
    source.check_file(file)?;
    let header = match fresh {
        Some(value) => value,
        None => parse_probe(&reply.header)?,
    };
    Ok(Reply {
        header,
        poster_png: reply.poster_png.clone(),
    })
}

/// Find the private preview executable for direct requests or a read-only
/// bind into a stricter decoder sandbox. Honor the user's worker overrides.
pub fn preferred_preview() -> Option<PathBuf> {
    if std::env::var_os("LITTLE_CLIP_MEDIA_WORKER").is_some()
        || std::env::var_os("LITTLE_CLIP_MEDIA_PREVIEW").is_some_and(|v| v == "0")
    {
        None
    } else {
        std::env::current_exe()
            .ok()
            .and_then(|host| bundled_companion(&host, "media-helper", "clip-media-preview"))
    }
}

fn run_preview(request: CommandRequest, cancel: &AtomicBool) -> Result<CommandOutput, String> {
    request
        .run_preferred_preview(preferred_preview(), cancel)
        .map_err(|e| e.to_string())
}

fn run_probe(
    file: &File,
    request: CommandRequest,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let request = request
        .arg_owned_content_file(file.try_clone().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?
        .timeout(timeout);
    let output = run_preview(request, cancel)?;
    if !output.status.success() || output.stdout_truncated {
        return Err("Cannot inspect media. Check the file or open externally.".to_owned());
    }
    Ok(output.stdout)
}

fn parse_probe(bytes: &[u8]) -> Result<serde_json::Value, String> {
    let parsed: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if !parsed["streams"].is_array() {
        return Err("Missing media streams".to_owned());
    }
    Ok(parsed)
}

/// Builds a bounded packed-float audio decoding request for native format bridges.
///
/// The caller supplies a pinned input. Output is little-endian interleaved
/// `f32` PCM at the source rate and channel count, capped at 256 MiB.
pub fn decode_audio_request(formats: &str) -> CommandRequest {
    media_request("decode-audio", formats).max_output_bytes(MAX_PCM_BYTES)
}

fn inspection_request(mode: &str, formats: &str) -> CommandRequest {
    media_request(mode, formats).resource_limit(rustix::process::Resource::Cpu, 30)
}

fn media_request(mode: &str, formats: &str) -> CommandRequest {
    CommandRequest::new(worker_path())
        .args([mode, formats])
        .resource_limit(rustix::process::Resource::As, 2 * 1024 * 1024 * 1024)
        .die_with_parent()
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
    Ok(settings_request("video-frame", settings)?.max_output_bytes(MAX_FRAME_REPLY))
}

const MAX_FRAME_REPLY: usize = 32 * 1024 * 1024 + 1028;

/// Decode a single preview from an already guarded input. The returned record
/// borrows no file handles. Validate it with [`decode_video_frame`] before use.
///
/// # Errors
/// Returns a request, source, cancellation or process error.
pub fn preview_frame(
    input: File,
    settings: &VideoFrame,
    timeout: Duration,
    byte_limit: usize,
    cancel: &AtomicBool,
) -> Result<CommandOutput, String> {
    let request = video_frame_request(settings)?
        .arg_owned_content_file(input)
        .map_err(|e| e.to_string())?
        .timeout(timeout)
        .max_output_bytes(byte_limit.min(MAX_FRAME_REPLY));
    run_preview(request, cancel)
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
    Ok(settings_request("video-timeline", settings)?.max_output_bytes(timeline::MAX_IMAGE))
}

/// Decode a whole timeline and show the latest complete intermediate JPEG
/// on the calling worker. Only the returned JPEG may populate a cache.
///
/// # Errors
/// Rejects failed, truncated, malformed or cancelled responses.
pub fn streaming_timeline(
    input: File,
    settings: &VideoTimeline,
    timeout: Duration,
    cancel: &AtomicBool,
    mut show: impl FnMut(&[u8]),
) -> Result<Vec<u8>, String> {
    let request = settings_request("video-timeline-stream", settings)?
        .arg_owned_content_file(input)
        .map_err(|e| e.to_string())?
        .max_output_bytes(timeline::MAX_STREAM)
        .max_stderr_bytes(64 << 10)
        .timeout(timeout);
    let output = request
        .run_preferred_with(preferred_preview(), |attempt| {
            timeline_attempt(attempt, cancel, &mut show)
        })
        .map_err(|e| e.to_string())?;
    completed_stream(output)
}

fn completed_stream(output: CommandOutput) -> Result<Vec<u8>, String> {
    let bytes = timeline_bytes(output)?;
    timeline::parse(&bytes)?
        .result
        .filter(|bytes| bytes.starts_with(&[0xff, 0xd8]) && bytes.ends_with(&[0xff, 0xd9]))
        .map(<[u8]>::to_vec)
        .ok_or_else(|| "Missing completed timeline".into())
}

fn timeline_attempt(
    attempt: &CommandRequest,
    cancel: &AtomicBool,
    mut show: impl FnMut(&[u8]),
) -> Result<CommandOutput, CommandError> {
    // Each decoder attempt has its own sequence and coalescing slot. Keep
    // JPEG decoding and source verification off the stdout reader thread.
    let pending = Arc::new(parking_lot::Mutex::new(None));
    let latest = pending.clone();
    let mut seen = 0;
    attempt.run_streaming_preview(
        cancel,
        move |bytes| {
            if let Ok(reply) = timeline::parse(bytes)
                && reply.sequence > seen
                && let Some(image) = reply.snapshot
            {
                let snapshot = image.to_vec();
                *latest.lock() = Some(snapshot);
                seen = reply.sequence;
                return true;
            }
            false
        },
        || {
            let snapshot = pending.lock().take();
            if let Some(image) = snapshot {
                show(&image);
            }
        },
    )
}

/// Decode timeline columns from a retained file within one read-only deadline.
///
/// # Errors
/// Returns a worker error for invalid settings, cancellation or missing pixels.
pub fn video_timeline(
    input: File,
    settings: &VideoTimeline,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let request = video_timeline_request(settings)?
        .arg_owned_content_file(input)
        .map_err(|e| e.to_string())?
        .timeout(timeout);
    timeline_bytes(run_preview(request, cancel)?)
}

fn timeline_bytes(result: CommandOutput) -> Result<Vec<u8>, String> {
    if !result.status.success() || result.stdout_truncated || result.stdout.is_empty() {
        return Err(format!(
            "Video timeline decode failed: {}",
            result.stderr_lossy().trim()
        ));
    }
    Ok(result.stdout)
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
    fn a_snapshot_cannot_complete_a_timeline_without_an_intact_successful_final_record() {
        use std::os::unix::process::ExitStatusExt;
        let reply = |tail: &[u8], status, truncated| {
            completed_stream(CommandOutput {
                status: std::process::ExitStatus::from_raw(status),
                stdout: [[5, 0, 0, 0, 255, 216, 7, 255, 217].as_slice(), tail].concat(),
                stderr: vec![],
                stdout_truncated: truncated,
                stderr_truncated: false,
            })
        };
        let end = [0, 0, 0, 0, 255, 216, 9, 255, 217];
        for n in 0..end.len() {
            assert!(reply(&end[..n], 0, false).is_err());
        }
        assert!(reply(&end, 1 << 8, false).is_err());
        assert!(reply(&end, 0, true).is_err());
        assert_eq!(reply(&end, 0, false).unwrap(), end[4..]);
    }

    #[test]
    fn progress_is_visible_before_exit_and_can_cancel_a_running_decoder() {
        let command = CommandRequest::new("sh")
            .args([
                "-c",
                r"printf '\005\000\000\000\377\330\007\377\331'; exec sleep 10",
            ])
            .own_process_group()
            .timeout(Duration::from_secs(3));
        let cancel = AtomicBool::new(false);
        let mut seen = vec![];
        let result = timeline_attempt(&command, &cancel, |image| {
            seen.push(image.to_vec());
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        assert!(matches!(result, Err(CommandError::Cancelled)));
        assert_eq!(seen, [[255, 216, 7, 255, 217]]);
    }

    #[test]
    fn video_posters_share_only_the_verified_stream_probe_and_revision() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/video");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        std::fs::copy(root.join("with-cover.mp4"), &path).unwrap();
        let file = File::open(&path).unwrap();
        let token = AtomicBool::new(false);
        let first = video_strip_probe(&file, &token).unwrap();
        let png = first.poster_png.unwrap();
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 90);
        assert_eq!(
            probe_streams(&file, VIDEO_FORMATS, &token).unwrap(),
            first.header
        );
        let again = video_strip_probe(&file, &token).unwrap();
        assert!(Arc::ptr_eq(&png, &again.poster_png.unwrap()));
        assert!(video_strip_probe(&file, &true.into()).is_err());
        assert!(probe_streams(&file, "wav", &token).is_err());
        std::fs::copy(root.join("synthetic.m2v"), &path).unwrap();
        let other = video_strip_probe(&file, &token).unwrap();
        assert_eq!(other.header["streams"][0]["codec_name"], "mpeg2video");
        assert_ne!(other.poster_png.unwrap(), png);
    }

    #[test]
    fn metadata_only_video_probes_do_not_eagerly_decode_posters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/video/with-cover.mp4"),
            &path,
        )
        .unwrap();
        let file = File::open(&path).unwrap();
        let token = AtomicBool::new(false);
        let header = probe_streams(&file, VIDEO_FORMATS, &token).unwrap();
        let result = video_strip_probe(&file, &token).unwrap();
        assert_eq!(header, result.header);
        assert!(result.poster_png.is_none());
    }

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
