//! Shared, bounded Apple property lists for iWork and Photos.
use little_clip_core::xml_content;
use std::io::{Cursor, Read, Seek, SeekFrom};

// A binary property list can share references. Bound the total data visited,
// including revisits, independently of the compressed and expanded ZIP sizes.
struct PropertyReader<'a> {
    bytes: Cursor<&'a [u8]>,
    remaining: usize,
}

impl Read for PropertyReader<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let len = out.len().min(self.remaining);
        let read = self.bytes.read(&mut out[..len])?;
        self.remaining -= read;
        Ok(read)
    }
}
impl Seek for PropertyReader<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.bytes.seek(to)
    }
}

pub(super) fn properties(bytes: &[u8]) -> Option<plist::Value> {
    if bytes.starts_with(b"bplist00") {
        let trailer = bytes.last_chunk::<32>()?;
        let objects = u64::from_be_bytes(trailer[8..16].try_into().ok()?);
        if objects > 256 {
            return None;
        }
        plist::Value::from_reader(PropertyReader {
            bytes: Cursor::new(bytes),
            remaining: 1 << 20,
        })
        .ok()
    } else {
        xml_content::validate(bytes, 8192, 48).ok()?;
        plist::Value::from_reader_xml(bytes).ok()
    }
}
