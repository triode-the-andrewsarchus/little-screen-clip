//! Metadata for list sorting. Never request a payload or use a member path
//! as an input. Only publish totals from a complete inventory.
use ::zip::CompressionMethod as Method;

use super::{
    ARCHIVE_ENTRIES, ARCHIVE_SIZE, Child, Inventory, Members, checkpoint, compressed, scan, zip,
};
use std::{
    collections::BTreeSet, fs::File, os::unix::fs::FileExt, path::Path, sync::atomic::AtomicBool,
};

const ZIP_METHODS: &[(Method, u8, &str)] = &[
    (Method::STORE, 0, "Stored"),
    (Method::DEFLATE, 8, "Deflate"),
    (Method::DEFLATE64, 9, "Deflate64"),
    (Method::BZIP2, 12, "BZip2"),
    (Method::LZMA, 14, "LZMA"),
    (Method::ZSTD_DEPRECATED, 20, "Zstandard"),
    (Method::ZSTD, 93, "Zstandard"),
    (Method::XZ, 95, "XZ"),
    (Method::PPMD, 98, "PPMd"),
];

#[derive(Default)]
pub struct Facts {
    pub totals: Option<Counts>,
    pub encrypted: Option<bool>,
    pub multipart: Option<bool>,
    pub solid: Option<bool>,
    pub comment: Option<String>,
    pub methods: BTreeSet<&'static str>,
    pub ciphers: BTreeSet<&'static str>,
    pub checks: BTreeSet<&'static str>,
}

#[derive(Default)]
pub struct Counts {
    pub files: usize,
    pub directories: usize,
    pub size: u64,
}

fn counts(inventory: Inventory) -> Option<Counts> {
    if !inventory.verified
        || inventory.omitted != 0
        || inventory.children.len() != inventory.observed
    {
        return None;
    }
    let mut total = Counts::default();
    for item in inventory.children {
        match item {
            Child::Member {
                directory: true, ..
            } => total.directories += 1,
            Child::Member { size, .. } => {
                total.files += 1;
                total.size = total.size.checked_add(size)?;
            }
            Child::File(_) => return None,
        }
    }
    Some(total)
}

pub fn read(file: &mut File, path: &Path, ext: &str, cancel: &AtomicBool) -> Result<Facts, String> {
    checkpoint(cancel)?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len > ARCHIVE_SIZE {
        return Err("Archive exceeds inventory limit".into());
    }
    let mut facts = Facts::default();
    let members = Members {
        display_limit: Some(ARCHIVE_ENTRIES),
        decoded_limit: Some(4 << 20),
        ..Default::default()
    };
    let mut header = [0; 16];
    let n = len.min(header.len() as u64) as usize;
    file.read_exact_at(&mut header[..n], 0)
        .map_err(|e| e.to_string())?;
    if ext == "zip" {
        if header.starts_with(b"PK\x07\x08PK\x03\x04") {
            facts.multipart = Some(true);
            return Ok(facts);
        }
        let listing = zip(file, cancel, members, Some(&mut facts))?;
        facts.totals = counts(listing);
        return Ok(facts);
    }
    if let Some(packing) = clip_file_formats::inspection::packing::read(file, ext, cancel) {
        facts.solid = packing.solid;
        facts.multipart = packing.multipart;
        facts.encrypted = packing.encrypted;
        facts.methods = packing.methods;
        facts.ciphers.extend(packing.cipher);
        facts.checks.extend(packing.checksum);
        // Never ask for a password or go looking for other volumes.
        if facts.multipart == Some(true) || facts.encrypted == Some(true) {
            return Ok(facts);
        }
    }
    if compressed::supported(path) {
        facts.stream(&header[..n]);
        if len > 4 << 20 {
            return Ok(facts);
        }
    }
    let listing = scan(file, path, cancel, members)?;
    facts.totals = counts(listing);
    facts.packed(ext, &header[..n]);
    Ok(facts)
}

impl Facts {
    fn packed(&mut self, ext: &str, header: &[u8]) {
        // The member worker rejects encrypted entries. Only a successful
        // scan can establish a negative here.
        if matches!(ext, "rar" | "7z" | "tar" | "cpio" | "cab" | "lha" | "lzh") {
            self.encrypted.get_or_insert(false);
        }
        match ext {
            "tar" => {
                self.methods.insert("Stored");
                self.checks.insert("TAR header sum");
            }
            "cpio" => {
                self.methods.insert("Stored");
                if header.starts_with(b"070702") {
                    self.checks.insert("Byte sum");
                }
            }
            "lha" | "lzh" => {
                let method = match header.get(2..7) {
                    Some(b"-lh0-" | b"-lz4-") => "Stored",
                    Some(b"-lh1-") => "LH1",
                    Some(b"-lh5-") => "LH5",
                    Some(b"-lh6-") => "LH6",
                    Some(b"-lh7-") => "LH7",
                    _ => return,
                };
                self.methods.insert(method);
            }
            _ => {}
        }
    }
    fn stream(&mut self, b: &[u8]) {
        // First frame only. Concatenated streams need not share a check.
        let (method, check) = match b {
            [0x1f, 0x8b, 8, ..] => ("Deflate", "CRC32"),
            [b'B', b'Z', b'h', b'1'..=b'9', ..] => ("BZip2", "CRC32"),
            [0xfd, b'7', b'z', b'X', b'Z', 0, 0, id, ..] => (
                "XZ",
                match id {
                    0 => "None",
                    1 => "CRC32",
                    4 => "CRC64",
                    10 => "SHA-256",
                    _ => "",
                },
            ),
            [0x28, 0xb5, 0x2f, 0xfd, flags, ..] => (
                "Zstandard",
                if flags & 4 != 0 {
                    "XXH64 (32-bit)"
                } else {
                    "None"
                },
            ),
            _ => return,
        };
        self.methods.insert(method);
        if !check.is_empty() {
            self.checks.insert(check);
        }
        self.encrypted = Some(false);
    }

    pub(super) fn zip_comment(&mut self, raw: &[u8]) {
        self.comment = Some(String::from_utf8_lossy(raw).into_owned());
        self.multipart = Some(false);
        self.encrypted = Some(false);
        self.solid = Some(false);
    }

    pub(super) fn zip_member(&mut self, member: &::zip::read::ZipFile<'_, File>) {
        if member.is_dir() {
            return;
        }
        if member.encrypted() {
            self.encrypted = Some(true);
            if member.compression() == Method::AES {
                self.aes(member.extra_data().as_deref().unwrap_or_default());
                return;
            }
            self.ciphers.insert(if member.flags().as_u16() & 0x40 != 0 {
                "Strong ZIP"
            } else {
                "ZipCrypto"
            });
        }
        self.checks.insert("CRC32");
        let codec = member.compression();
        self.methods.insert(
            ZIP_METHODS
                .iter()
                .find(|(m, _, _)| *m == codec)
                .map_or("Other", |v| v.2),
        );
    }

    // The WinZip AES metadata describes the inner method and strength.
    // The contents and password are never needed.
    fn aes(&mut self, mut extra: &[u8]) {
        while let [lo, hi, a, b, rest @ ..] = extra {
            let Some((value, next)) = rest.split_at_checked(u16::from_le_bytes([*a, *b]) as usize)
            else {
                break;
            };
            extra = next;
            if u16::from_le_bytes([*lo, *hi]) != 0x9901 {
                continue;
            }
            if let [version @ (1 | 2), 0, b'A', b'E', strength, method, 0] = value {
                self.ciphers.insert(match strength {
                    1 => "AES-128",
                    2 => "AES-192",
                    3 => "AES-256",
                    _ => "AES",
                });
                self.checks.insert("HMAC-SHA1");
                if *version == 1 {
                    self.checks.insert("CRC32");
                }
                self.methods.insert(
                    ZIP_METHODS
                        .iter()
                        .find(|(_, id, _)| id == method)
                        .map_or("Other", |v| v.2),
                );
                return;
            }
        }
        self.ciphers.insert("AES");
    }
}
