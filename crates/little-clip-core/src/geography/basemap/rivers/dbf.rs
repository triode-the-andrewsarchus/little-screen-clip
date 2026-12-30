//! dBASE headers and record-ordinal delivery for paired shapefiles.

use super::{AtomicBool, MAX_RECORDS, Ordering};
use std::{
    fs::File,
    io::{BufReader, Read},
    ops::Range,
    path::Path,
};

pub(super) struct Dbf {
    reader: BufReader<File>,
    count: usize,
    record_len: usize,
    fields: Vec<(String, Range<usize>)>,
}

pub(in crate::geography) struct Layout {
    pub(in crate::geography) header_len: usize,
    pub(in crate::geography) record_len: usize,
    pub(in crate::geography) count: usize,
}

pub(in crate::geography) fn layout(header: &[u8; 32], file_len: u64) -> Option<Layout> {
    let header_len = u16::from_le_bytes([header[8], header[9]]) as usize;
    let record_len = u16::from_le_bytes([header[10], header[11]]) as usize;
    let count = u32::from_le_bytes(header[4..8].try_into().ok()?) as usize;
    if header_len < 33
        || record_len < 2
        || count > MAX_RECORDS
        || (count as u64) * (record_len as u64) + header_len as u64 > file_len
    {
        return None;
    }
    Some(Layout {
        header_len,
        record_len,
        count,
    })
}

pub(in crate::geography) fn fields(
    descriptors: &[u8],
    record_len: usize,
) -> Option<Vec<(String, Range<usize>)>> {
    let mut offset = 1;
    let mut fields = Vec::new();
    for descriptor in descriptors.as_chunks::<32>().0 {
        if descriptor[0] == 0x0d {
            break;
        }
        let end = descriptor[..11]
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(11);
        let name = std::str::from_utf8(&descriptor[..end]).unwrap_or("");
        let next = offset + usize::from(descriptor[16]);
        if next > record_len {
            return None;
        }
        fields.push((name.to_owned(), offset..next));
        offset = next;
    }
    Some(fields)
}

impl Dbf {
    // Missing/unreadable sidecars use the caller's per-shape defaults. Invalid
    // declared table sizes are rejected before allocating records.
    pub(super) fn open(path: &Path) -> Option<Option<Self>> {
        let Ok(file) = crate::kernel_interface::open_content(path, true) else {
            return Some(None);
        };
        let mut reader = BufReader::new(file);
        let mut header = [0; 32];
        if reader.read_exact(&mut header).is_err() {
            return Some(None);
        }
        let Layout {
            header_len,
            record_len,
            count,
        } = layout(&header, reader.get_ref().metadata().ok()?.len())?;
        let mut descriptors = vec![0; header_len - 32];
        if reader.read_exact(&mut descriptors).is_err() {
            return Some(None);
        }
        let fields = fields(&descriptors, record_len)?;
        Some(Some(Self {
            reader,
            count,
            record_len,
            fields,
        }))
    }

    pub(super) fn first(&self, key: &str, eq: impl Fn(&str, &str) -> bool) -> Option<Range<usize>> {
        self.fields
            .iter()
            .find(|(name, _)| eq(name, key))
            .map(|(_, range)| range.clone())
    }

    pub(super) fn last(&self, key: &str, eq: impl Fn(&str, &str) -> bool) -> Option<Range<usize>> {
        self.fields
            .iter()
            .rfind(|(name, _)| eq(name, key))
            .map(|(_, range)| range.clone())
    }

    pub(super) fn read<T>(
        &mut self,
        cancelled: &AtomicBool,
        parse: impl Fn(&[u8]) -> T,
    ) -> Option<Vec<T>> {
        let mut values = Vec::with_capacity(self.count);
        let mut record = vec![0; self.record_len];
        for _ in 0..self.count {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            if self.reader.read_exact(&mut record).is_err() {
                break;
            }
            values.push(parse(&record));
        }
        Some(values)
    }
}

pub(super) fn field<'a>(row: &'a [u8], span: &Range<usize>) -> &'a str {
    std::str::from_utf8(&row[span.clone()]).unwrap_or("").trim()
}
