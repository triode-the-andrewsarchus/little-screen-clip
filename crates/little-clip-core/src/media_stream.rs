//! Shared source-relative stream timing from bounded FFprobe metadata.
use serde_json::Value;

/// Parses a finite FFprobe numeric string within the existing time bounds.
pub fn number(value: &Value) -> Option<f64> {
    value
        .as_str()?
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && value.abs() < 9.0e9)
}
#[derive(Clone, Copy)]
/// Stream index and positive duration relative to the container origin.
pub struct Track {
    pub index: usize,
    pub start: f64,
    pub duration: f64,
}
impl Track {
    /// Resolves source-relative timing from the existing stream/container fields.
    pub fn from_stream(value: &Value, stream: &Value) -> Option<Self> {
        let origin = number(&value["format"]["start_time"]).unwrap_or(0.0);
        let relative = number(&stream["start_time"]).unwrap_or(origin) - origin;
        let start = relative.max(0.0);
        let duration = number(&stream["duration"])
            .map(|length| length + relative - start)
            .or_else(|| {
                let end = duration_tag(stream["tags"]["DURATION"].as_str()?)?;
                Some(end - origin - start)
            })
            .or_else(|| number(&value["format"]["duration"]).map(|length| length - start))?;
        (duration > 0.0).then_some(Self {
            index: stream["index"].as_u64()? as usize,
            start,
            duration,
        })
    }
}
// Matroska DURATION tags express the stream's end on the container timeline.
fn duration_tag(value: &str) -> Option<f64> {
    let parts = value
        .split(':')
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    if parts.len() != 3
        || parts.iter().any(|part| !part.is_finite() || *part < 0.0)
        || parts[1] >= 60.0
        || parts[2] >= 60.0
    {
        return None;
    }
    let seconds = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
    (seconds < 9.0e9).then_some(seconds)
}

/// Selects the same non-cover video stream for preview and search extraction.
///
/// The returned index is its ordinal among video streams, preserving the
/// existing decoder-selection contract. It is not a global stream index.
///
/// # Errors
/// Returns an error when no ordinary video stream is available.
pub fn selected_video_stream(
    value: &serde_json::Value,
) -> Result<(usize, &serde_json::Value), String> {
    value["streams"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|stream| stream["codec_type"].as_str().unwrap_or("video") == "video")
        .enumerate()
        .find(|(_, stream)| stream["disposition"]["attached_pic"].as_u64().unwrap_or(0) == 0)
        .ok_or_else(|| "No ordinary video stream is available".into())
}

/// A validated Insta360 footer follows the recorded JPEG or movie bytes.
/// The length includes the entire metadata block and its 72-byte footer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CameraTrailer {
    pub bytes: u64,
    pub version: u32,
}
impl CameraTrailer {
    pub fn parse(data: &[u8], file_size: u64) -> Option<Self> {
        let tail = data.last_chunk::<72>()?;
        if &tail[40..] != b"8db42d694ccc418790edff439fe026bf" {
            return None;
        }
        let bytes = u64::from(u32::from_le_bytes(tail[32..36].try_into().ok()?));
        let version = u32::from_le_bytes(tail[36..40].try_into().ok()?);
        (72..=file_size)
            .contains(&bytes)
            .then_some(Self { bytes, version })
    }
    #[cfg(unix)]
    pub fn read(file: &std::fs::File, file_size: u64) -> Option<Self> {
        use std::os::unix::fs::FileExt;
        let mut tail = [0; 72];
        file.read_exact_at(&mut tail, file_size.checked_sub(72)?)
            .ok()?;
        Self::parse(&tail, file_size)
    }
}

#[cfg(test)]
#[test]
fn camera_metadata_cannot_extend_before_the_start_of_the_file() {
    let mut tail = [0; 72];
    tail[32] = 120;
    tail[36] = 3;
    tail[40..].copy_from_slice(b"8db42d694ccc418790edff439fe026bf");
    assert!(CameraTrailer::parse(&tail, 100).is_none());
    assert_eq!(
        CameraTrailer::parse(&tail, 500),
        Some(CameraTrailer {
            bytes: 120,
            version: 3
        })
    );
    tail[41] = 0;
    assert!(CameraTrailer::parse(&tail, 500).is_none());
}
