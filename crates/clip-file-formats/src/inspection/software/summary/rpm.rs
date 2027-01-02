//! Read the main RPM index. Signature data and the CPIO payload are
//! skipped, and a package signature is never treated as a trust decision.
use super::{File, PackageInfo};
use std::os::unix::fs::FileExt;

fn bytes<const N: usize>(file: &File, offset: u64) -> Result<[u8; N], String> {
    let mut data = [0; N];
    file.read_exact_at(&mut data, offset)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

fn word(data: &[u8], start: usize) -> u32 {
    u32::from_be_bytes(data[start..start + 4].try_into().unwrap())
}

fn sizes(file: &File, offset: u64) -> Result<(usize, usize), String> {
    let h = bytes::<16>(file, offset)?;
    let count = word(&h, 8) as usize;
    let size = word(&h, 12) as usize;
    if !h.starts_with(b"\x8e\xad\xe8\x01") || count > 4096 || size > 16 << 20 {
        return Err("Invalid or oversized RPM header".into());
    }
    Ok((count * 16, size))
}

pub(super) fn read(file: &File) -> Result<PackageInfo, String> {
    if bytes::<4>(file, 0)? != *b"\xed\xab\xee\xdb" {
        return Err("Missing RPM lead".into());
    }
    let (signature, store) = sizes(file, 96)?;
    let header = (112 + signature + store).next_multiple_of(8) as u64;
    let (index_len, store_len) = sizes(file, header)?;
    let length = index_len + store_len;
    if header + 16 + length as u64 > file.metadata().map_err(|e| e.to_string())?.len() {
        return Err("Truncated RPM header".into());
    }
    let mut data = vec![0; length];
    file.read_exact_at(&mut data, header + 16)
        .map_err(|e| e.to_string())?;
    let (entries, store) = data.split_at(index_len);
    let fields = Fields {
        entries: entries.as_chunks::<16>().0,
        store,
    };
    Ok(fields.summary())
}

struct Fields<'a> {
    entries: &'a [[u8; 16]],
    store: &'a [u8],
}

impl Fields<'_> {
    fn entry(&self, tag: u32) -> Option<(u32, u32, &[u8])> {
        let row = self.entries.iter().find(|r| word(*r, 0) == tag)?;
        Some((
            word(row, 4),
            word(row, 12),
            self.store.get(word(row, 8) as usize..)?,
        ))
    }

    fn text(&self, tags: &[u32]) -> String {
        tags.iter()
            .find_map(|&tag| {
                let (6 | 8 | 9, 1.., data) = self.entry(tag)? else {
                    return None;
                };
                let end = data.iter().take(65536).position(|&b| b == 0)?;
                (!data[..end].is_empty())
                    .then(|| String::from_utf8_lossy(&data[..end]).into_owned())
            })
            .unwrap_or_default()
    }

    fn installed(&self) -> Option<u64> {
        if let Some((5, 1, data)) = self.entry(5009) {
            return Some(u64::from_be_bytes(*data.first_chunk()?));
        }
        let (4, 1, data) = self.entry(1009)? else {
            return None;
        };
        Some(u64::from(u32::from_be_bytes(*data.first_chunk()?)))
    }

    fn requirements(&self) -> Option<usize> {
        let (8, n, data) = self.entry(1049)? else {
            return None;
        };
        if n > 65536 {
            return None;
        }
        let mut names = data.split(|&b| b == 0);
        let mut count = 0;
        for _ in 0..n {
            let name = names.next()?;
            if name.is_empty() {
                return None;
            }
            if !name.starts_with(b"rpmlib(") {
                count += 1;
            }
        }
        names.next().map(|_| count)
    }

    fn summary(&self) -> PackageInfo {
        PackageInfo {
            name: self.text(&[1000]),
            version: self.text(&[1001]),
            build: self.text(&[1002]),
            architecture: self.text(&[1022]),
            description: self.text(&[1004, 1005]),
            vendor: self.text(&[1011, 1015]),
            license: self.text(&[1014]),
            dependencies: self.requirements(),
            size: self.installed(),
            ..PackageInfo::default()
        }
    }
}
