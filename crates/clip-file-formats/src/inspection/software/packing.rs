//! Read archive properties without combining volumes or following paths.
//! The member worker remains authoritative for counts and uncompressed size.
use super::{AtomicBool, File, filesystem};
use prost::encoding::decode_varint;
use std::{
    collections::BTreeSet,
    os::unix::fs::FileExt,
    time::{Duration, Instant},
};

#[derive(Default)]
pub struct Packing {
    pub solid: Option<bool>,
    pub multipart: Option<bool>,
    pub encrypted: Option<bool>,
    pub cipher: Option<&'static str>,
    pub methods: BTreeSet<&'static str>,
    pub checksum: Option<&'static str>,
}

pub fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Option<Packing> {
    match ext {
        "7z" => seven_zip(file, cancel),
        "rar" | "cab" => {
            let n = file.metadata().ok()?.len().min(65536) as usize;
            let mut prefix = vec![0; n];
            file.read_exact_at(&mut prefix, 0).ok()?;
            if ext == "cab" {
                cabinet(&prefix)
            } else {
                rar(&prefix)
            }
        }
        _ => None,
    }
}

// RAR 4 and 5 mark a multi-volume set even on its first volume. Only
// examine the main header, whose checksum also covers the flag bytes.
fn rar(data: &[u8]) -> Option<Packing> {
    let rest = data.strip_prefix(b"Rar!\x1a\x07")?;
    if let Some(v4) = rest.strip_prefix(&[0]) {
        let h = v4.get(..7)?;
        let length = u16::from_le_bytes([h[5], h[6]]) as usize;
        if h[2] != 0x73
            || length < 13
            || crc32fast::hash(v4.get(2..length)?) as u16 != u16::from_le_bytes([h[0], h[1]])
        {
            return None;
        }
        let flags = h[3];
        return Some(Packing {
            solid: Some(flags & 8 != 0),
            multipart: Some(flags & 1 != 0),
            encrypted: (flags & 128 != 0).then_some(true),
            ..Default::default()
        });
    }
    rar5(rest.strip_prefix(&[1, 0])?)
}

fn rar5(data: &[u8]) -> Option<Packing> {
    let (checksum, encoded) = data.split_first_chunk::<4>()?;
    let mut cursor = encoded;
    let len = usize::try_from(decode_varint(&mut cursor).ok()?).ok()?;
    let (mut header, tail) = cursor.split_at_checked(len)?;
    if crc32fast::hash(&encoded[..encoded.len() - tail.len()]) != u32::from_le_bytes(*checksum) {
        return None;
    }
    match decode_varint(&mut header).ok()? {
        4 => {
            return Some(Packing {
                encrypted: Some(true),
                ..Default::default()
            });
        }
        1 => (),
        _ => return None,
    }
    let common = decode_varint(&mut header).ok()?;
    for bit in [1, 2] {
        if common & bit != 0 {
            decode_varint(&mut header).ok()?;
        }
    }
    let flags = decode_varint(&mut header).ok()?;
    Some(Packing {
        solid: Some(flags & 4 != 0),
        multipart: Some(flags & 1 != 0),
        ..Default::default()
    })
}

fn cabinet(data: &[u8]) -> Option<Packing> {
    let h = data.get(..36)?;
    if !h.starts_with(b"MSCF") || h[24..26] != [3, 1] {
        return None;
    }
    let flags = u16::from_le_bytes([h[30], h[31]]);
    let mut p = Packing {
        multipart: Some(flags & 3 != 0 || h[34..36] != [0, 0]),
        ..Default::default()
    };
    // Continuations and reserved areas have variable length before the
    // folder table. Don't assume a fixed offset in those cases.
    if flags == 0 {
        let folders = u16::from_le_bytes([h[26], h[27]]) as usize;
        if let Some(rows) = data.get(36..36 + folders * 8) {
            for row in rows.as_chunks::<8>().0 {
                p.methods.insert(match row[6] & 0xf {
                    0 => "Stored",
                    1 => "MSZIP",
                    2 => "Quantum",
                    3 => "LZX",
                    _ => "Other",
                });
            }
        }
    }
    Some(p)
}

// 7z folder metadata itself is usually compressed. Reuse the isolated
// listing reader. Never use its text for member paths, sizes or extraction.
fn seven_zip(file: &File, cancel: &AtomicBool) -> Option<Packing> {
    let listing =
        filesystem::list(file, "7z", cancel, Instant::now() + Duration::from_secs(3)).ok()?;
    if listing.limited || listing.header.get("Type")? != "7z" {
        return None;
    }
    let mut p = Packing {
        solid: flag(&listing.header, "Solid"),
        ..Default::default()
    };
    for entry in &listing.entries {
        if let Some(encrypted) = flag(entry, "Encrypted") {
            p.encrypted = Some(p.encrypted.unwrap_or(false) || encrypted);
        }
        if let Some(crc) = entry.get("CRC")
            && crc.len() == 8
            && crc.bytes().all(|b| b.is_ascii_hexdigit())
        {
            p.checksum = Some("CRC32");
        }
    }
    methods(listing.header.get("Method")?, &mut p);
    Some(p)
}

fn methods(description: &str, p: &mut Packing) {
    for raw in description.split_whitespace() {
        let name = raw.split(':').next().unwrap_or_default();
        match name {
            "7zAES" => {
                p.cipher = Some("AES-256");
                p.encrypted = Some(true);
            }
            "Copy" => {
                p.methods.insert("Stored");
            }
            _ => {
                if let Some(&method) = [
                    "LZMA",
                    "LZMA2",
                    "PPMD",
                    "Deflate",
                    "Deflate64",
                    "BZip2",
                    "ZSTD",
                    "BCJ",
                    "BCJ2",
                    "Delta",
                ]
                .iter()
                .find(|m| m.eq_ignore_ascii_case(name))
                {
                    p.methods.insert(method);
                }
            }
        }
    }
}

fn flag(record: &filesystem::Fields, key: &str) -> Option<bool> {
    match record.get(key)?.as_str() {
        "+" => Some(true),
        "-" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rar_volume_flags_are_checked_before_trusting_the_main_header() {
        let mut v4 = vec![0x73, 9, 0, 13, 0, 0, 0, 0, 0, 0, 0];
        let mut bytes = b"Rar!\x1a\x07\x00".to_vec();
        bytes.extend((crc32fast::hash(&v4) as u16).to_le_bytes());
        bytes.append(&mut v4);
        let v5 = [4, 1, 1, 0, 5];
        let mut next = b"Rar!\x1a\x07\x01\x00".to_vec();
        next.extend(crc32fast::hash(&v5).to_le_bytes());
        next.extend(v5);
        for mut data in [bytes, next] {
            let flags = rar(&data).unwrap();
            assert_eq!(flags.multipart, Some(true));
            assert_eq!(flags.solid, Some(true));
            assert!(rar(&data[..data.len() - 1]).is_none());
            *data.last_mut().unwrap() ^= 1;
            assert!(rar(&data).is_none());
        }
    }

    #[test]
    fn cabinet_continuations_are_not_read_as_folders() {
        let mut data = [0; 44];
        data[..4].copy_from_slice(b"MSCF");
        data[24..27].copy_from_slice(&[3, 1, 1]);
        data[42] = 1;
        let info = cabinet(&data).unwrap();
        assert_eq!(info.multipart, Some(false));
        assert!(info.methods.contains("MSZIP"));
        data[30] = 2;
        let next = cabinet(&data).unwrap();
        assert_eq!(next.multipart, Some(true));
        assert!(next.methods.is_empty());
    }
}
