//! The optional video-timeline-stream reply is a series of JPEGs. A little
//! endian u32 byte count precedes each snapshot. A zero count introduces the
//! final JPEG through EOF. Only a successful, untruncated exit commits it.

/// Budget for a completed strip (also used by the single-image command).
pub const MAX_IMAGE: usize = 4 << 20;
/// Budget for all intermediate records including length prefixes.
pub const MAX_PROGRESS: usize = 4 << 20;
/// Bound the work needed to find the latest complete snapshot.
pub const MAX_SNAPSHOTS: usize = 32;
/// Maximum stdout size with intermediate and final images.
pub const MAX_STREAM: usize = MAX_PROGRESS + 4 + MAX_IMAGE;

/// A prefix of a still-running worker's output, or the whole successful reply.
#[derive(Default)]
pub struct Reply<'a> {
    /// Number of complete records, independent of how stdout was split.
    pub sequence: usize,
    /// Last complete progress record. Never cache this as the final strip.
    pub snapshot: Option<&'a [u8]>,
    /// Bytes after the final marker. Use only after checking worker exit.
    pub result: Option<&'a [u8]>,
}

/// Ignore a partial last record so arbitrary pipe boundaries are harmless.
///
/// # Errors
/// Rejects excessive record counts, byte budgets and invalid snapshots.
pub fn parse(mut bytes: &[u8]) -> Result<Reply<'_>, &'static str> {
    let mut reply = Reply::default();
    let mut budget = MAX_PROGRESS;
    for index in 0..=MAX_SNAPSHOTS {
        let Some((header, body)) = bytes.split_first_chunk::<4>() else {
            break;
        };
        let size = u32::from_le_bytes(*header) as usize;
        if size == 0 {
            if body.len() > MAX_IMAGE {
                return Err("Oversize timeline result");
            }
            reply.result = Some(body);
            break;
        }
        if index == MAX_SNAPSHOTS || size > budget.saturating_sub(4) {
            return Err("Timeline progress exceeded its budget");
        }
        budget -= 4 + size;
        let Some((image, tail)) = body.split_at_checked(size) else {
            break;
        };
        if !image.starts_with(&[0xff, 0xd8]) || !image.ends_with(&[0xff, 0xd9]) {
            return Err("Invalid timeline progress image");
        }
        reply.snapshot = Some(image);
        reply.sequence = index + 1;
        bytes = tail;
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_records_expose_only_complete_snapshots_and_separate_the_result() {
        let first = [255, 216, 1, 255, 217];
        let second = [255, 216, 2, 255, 217];
        let mut bytes = vec![];
        for image in [first, second] {
            bytes.extend_from_slice(&5u32.to_le_bytes());
            bytes.extend_from_slice(&image);
        }
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&first);
        for end in 0..=bytes.len() {
            let reply = parse(&bytes[..end]).unwrap();
            assert_eq!(reply.sequence, (end / 9).min(2));
            assert_eq!(
                reply.snapshot,
                match end {
                    0..9 => None,
                    9..18 => Some(first.as_slice()),
                    _ => Some(second.as_slice()),
                }
            );
            assert_eq!(reply.result, bytes.get(22..end));
        }
    }

    #[test]
    fn invalid_frames_and_excessive_progress_are_rejected() {
        assert!(parse(&[1, 0, 0, 0, 1]).is_err());
        assert!(parse(&u32::MAX.to_le_bytes()).is_err());
        let record = [4, 0, 0, 0, 255, 216, 255, 217];
        assert!(parse(&record.repeat(MAX_SNAPSHOTS)).is_ok());
        assert!(parse(&record.repeat(MAX_SNAPSHOTS + 1)).is_err());
    }
}
