//! Seek over audio data when only RIFF metadata is requested. Limit the total
//! number of headers per list and reject children beyond the parent boundary.
use std::{
    fs::File,
    ops::Range,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

/// Visit top-level chunk ranges, excluding padding and header bytes. Only the
/// classic little-endian RIFF size convention is accepted.
///
/// # Errors
/// Returns an error on I/O failure, malformed lengths, cancellation or a
/// rejected chunk. The caller retains the guarded file for the whole scan.
pub fn visit(
    file: &File,
    form: &[u8; 4],
    cancel: &AtomicBool,
    visitor: impl FnMut(&[u8; 4], Range<u64>) -> Result<(), String>,
) -> Result<(), String> {
    let mut header = [0; 12];
    file.read_exact_at(&mut header, 0)
        .map_err(|e| e.to_string())?;
    let end = 8 + u64::from(u32::from_le_bytes(*header[4..8].first_chunk().unwrap()));
    if &header[..4] != b"RIFF"
        || &header[8..] != form
        || end < 12
        || end > file.metadata().map_err(|e| e.to_string())?.len()
    {
        return Err("Invalid RIFF form or length".into());
    }
    children(file, 12..end, cancel, visitor)
}

pub(crate) fn children(
    file: &File,
    list: Range<u64>,
    cancel: &AtomicBool,
    mut visitor: impl FnMut(&[u8; 4], Range<u64>) -> Result<(), String>,
) -> Result<(), String> {
    let mut pos = list.start;
    for _ in 0..4096 {
        if pos == list.end {
            return Ok(());
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("RIFF scan cancelled".into());
        }
        if pos + 8 > list.end {
            return Err("Truncated chunk header".into());
        }
        let mut header = [0; 8];
        file.read_exact_at(&mut header, pos)
            .map_err(|e| e.to_string())?;
        let (tag, size) = header.split_first_chunk::<4>().unwrap();
        let size = u64::from(u32::from_le_bytes(*size.first_chunk().unwrap()));
        let start = pos + 8;
        pos = start + size + size % 2;
        if pos > list.end {
            return Err("Truncated RIFF chunk".into());
        }
        visitor(tag, start..start + size)?;
    }
    if pos == list.end {
        Ok(())
    } else {
        Err("Too many RIFF chunks".into())
    }
}
