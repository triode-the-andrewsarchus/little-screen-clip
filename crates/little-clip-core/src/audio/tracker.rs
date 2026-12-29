//! Header-level admission and summary for tracker audio rendered by the media worker.
use std::{fs::File, os::unix::fs::FileExt, path::Path};

mod preview;
pub use preview::{
    TrackerCell, TrackerPattern, TrackerPreview, TrackerVoice, read_tracker_preview,
};

pub(super) const HEADER_BYTES: usize = 1084;

pub(super) fn extension(extension: &str) -> bool {
    matches!(extension, "mod" | "xm" | "s3m" | "it")
}

/// Checks the filename hint for a supported tracker module.
pub fn is_tracker_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|ext| extension(&ext.to_ascii_lowercase()))
        && !path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("go.mod"))
}

pub(super) fn format(header: &[u8]) -> Option<&'static str> {
    if header.starts_with(b"Extended Module: ") && header.get(37) == Some(&0x1a) {
        Some("xm")
    } else if header.starts_with(b"IMPM") {
        Some("it")
    } else if header.get(44..48) == Some(b"SCRM") && header.get(28..30) == Some(b"\x1a\x10") {
        Some("s3m")
    } else if matches!(
        header.get(1080..1084),
        Some(
            b"M.K."
                | b"M!K!"
                | b"M&K!"
                | b"FLT4"
                | b"FLT8"
                | b"OCTA"
                | b"OKTA"
                | b"CD81"
                | [b'1'..=b'9', b'C', b'H', b'N']
                | [b'1'..=b'3', b'0'..=b'9', b'C', b'H']
        )
    ) && header
        .get(950)
        .is_some_and(|length| (1..=128).contains(length))
    {
        Some("mod")
    } else {
        None
    }
}

/// Counts declared patterns, instruments and samples in a tracker header.
#[derive(Debug, PartialEq, Eq)]
pub struct TrackerMetadata {
    pub patterns: u16,
    pub instruments: u16,
    pub samples: Option<u16>,
}

/// Returns the fixed-header summary of an ordinary tracker file.
pub fn read_tracker_metadata(path: &Path) -> Option<TrackerMetadata> {
    if !is_tracker_path(path) {
        return None;
    }
    let file: File = crate::kernel_interface::open_content(path, true).ok()?;
    let mut bytes = [0u8; HEADER_BYTES];
    let count = file.read_at(&mut bytes, 0).ok()?;
    let bytes = &bytes[..count];
    let word = |offset| {
        Some(u16::from_le_bytes(
            bytes.get(offset..offset + 2)?.try_into().ok()?,
        ))
    };
    let (patterns, instruments, samples) = match format(bytes)? {
        "mod" => {
            let orders = bytes[950] as usize;
            let patterns = u16::from(*bytes[952..952 + orders].iter().max()?) + 1;
            let instruments = bytes[20..950]
                .as_chunks::<30>()
                .0
                .iter()
                .filter(|sample| sample[22..24] != [0, 0])
                .count() as u16;
            (patterns, instruments, None)
        }
        "xm" => (word(70)?, word(72)?, None),
        "s3m" => (word(36)?, word(34)?, None),
        "it" => (word(38)?, word(34)?, word(36)),
        _ => return None,
    };
    Some(TrackerMetadata {
        patterns,
        instruments,
        samples,
    })
}
