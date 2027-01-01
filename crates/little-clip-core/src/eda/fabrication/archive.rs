use super::{CANCELLED, MAX_BYTES, check_cancelled};
use crate::zip_content;
use flate2::read::{DeflateDecoder, GzDecoder};
use quick_xml::{Reader, events::Event};
use std::{borrow::Cow, collections::BTreeMap, io::Read, path::Path, sync::atomic::AtomicBool};

#[derive(Clone, Copy)]
pub(super) enum Format {
    Xml,
    GzipXml,
    ZipXml,
    Zip,
    Tar,
    Tgz,
}

impl Format {
    pub(super) fn is_ipc(self) -> bool {
        matches!(self, Self::Xml | Self::GzipXml | Self::ZipXml)
    }
}

pub(super) fn format(path: &Path, prefix: &[u8]) -> Option<Format> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let prefix = &prefix[..prefix.len().min(8192)];
    match ext.as_str() {
        "xml" | "cvg" | "ipc2581" | "ipc-2581" => ipc_root(prefix).then_some(Format::Xml),
        "zip" | "odb" | "odb++" if prefix.starts_with(b"PK\x03\x04") => zip_format(prefix),
        "tar" | "odb" | "odb++" if odb_tar(prefix) => Some(Format::Tar),
        "gz" | "tgz" | "odb" | "odb++" if prefix.starts_with(b"\x1f\x8b") => {
            let mut data = Vec::new();
            // The remainder of the stream may be outside the sniffing budget.
            let _ = GzDecoder::new(prefix).take(32 << 10).read_to_end(&mut data);
            if ipc_root(&data) {
                Some(Format::GzipXml)
            } else {
                odb_tar(&data).then_some(Format::Tgz)
            }
        }
        _ => None,
    }
}

fn ipc_root(bytes: &[u8]) -> bool {
    let mut reader = Reader::from_reader(bytes);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => return e.local_name().as_ref() == b"IPC-2581",
            Ok(Event::Decl(_) | Event::PI(_) | Event::Comment(_)) => {}
            Ok(Event::Text(t)) if t.trim_ascii().is_empty() => {}
            _ => return false,
        }
    }
}

fn odb_member(name: &str) -> bool {
    let mut parts = name.trim_end_matches('/').rsplit('/');
    let Some(file) = parts.next() else {
        return false;
    };
    match file {
        "matrix" => parts.next() == Some("matrix"),
        "stephdr" | "profile" => parts.nth(1) == Some("steps"),
        "features" | "components" => {
            parts.nth(1) == Some("layers") && parts.nth(1) == Some("steps")
        }
        _ => false,
    }
}

fn odb_tar(bytes: &[u8]) -> bool {
    bytes.as_chunks::<512>().0.iter().any(|block| {
        let header = tar::Header::from_byte_slice(block);
        header.cksum().is_ok_and(|expected| {
            let checksum = block[..148]
                .iter()
                .chain(&block[156..])
                .map(|&v| u32::from(v))
                .sum::<u32>()
                + 8 * 32;
            expected == checksum
                && odb_member(&String::from_utf8_lossy(&header.path_bytes()).to_ascii_lowercase())
        })
    })
}

fn xml_member(name: &str) -> bool {
    [".xml", ".cvg", ".ipc2581", ".ipc-2581"]
        .iter()
        .any(|ext| name.ends_with(ext))
}

fn zip_format(bytes: &[u8]) -> Option<Format> {
    // Respect the actual name length. Local headers can use data descriptors,
    // so compressed sizes cannot be used to find the next member reliably.
    for (offset, header) in bytes
        .windows(30)
        .enumerate()
        .filter(|(_, h)| h.starts_with(b"PK\x03\x04"))
        .take(128)
    {
        let word = |pos| usize::from(u16::from_le_bytes([header[pos], header[pos + 1]]));
        let end = offset + 30 + word(26);
        let Some(raw) = bytes.get(offset + 30..end) else {
            continue;
        };
        let name = String::from_utf8_lossy(raw).to_ascii_lowercase();
        if odb_member(&name) {
            return Some(Format::Zip);
        }
        if xml_member(&name) {
            let data = bytes.get(end + word(28)..)?;
            let mut xml = Vec::new();
            let prefix = if word(8) == 8 {
                let _ = DeflateDecoder::new(data).take(4096).read_to_end(&mut xml);
                &xml[..]
            } else {
                data
            };
            return ipc_root(prefix).then_some(Format::ZipXml);
        }
    }
    None
}

fn bounded(mut stream: impl Read, limit: usize) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    stream
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err("Expanded fabrication data exceeds the preview limit".into());
    }
    Ok(bytes)
}

pub(super) fn xml(kind: Format, bytes: &[u8], limit: usize) -> Result<Cow<'_, [u8]>, String> {
    match kind {
        Format::GzipXml => bounded(GzDecoder::new(bytes), limit).map(Cow::Owned),
        Format::ZipXml => {
            let mut archive = zip_content::archive(bytes)?;
            let names: Vec<_> = archive
                .file_names()
                .flatten()
                .filter(|n| xml_member(&n.to_ascii_lowercase()))
                .take(2)
                .map(Cow::into_owned)
                .collect();
            let [name] = names.as_slice() else {
                return Err("Expected one fabrication XML file in the archive".into());
            };
            zip_content::entry(&mut archive, name, limit).map(Cow::Owned)
        }
        _ => Ok(Cow::Borrowed(bytes)),
    }
}

pub(super) type Job = BTreeMap<String, Vec<u8>>;

fn key(name: &str, matrix_only: bool) -> Option<String> {
    let name = name.trim_start_matches("./").to_ascii_lowercase();
    if name.len() > 512 || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
        return None;
    }
    if matrix_only && !name.ends_with("matrix/matrix") {
        return None;
    }
    odb_member(&name).then_some(name)
}

fn insert(
    files: &mut Job,
    name: String,
    bytes: Vec<u8>,
    remaining: &mut usize,
) -> Result<(), String> {
    *remaining -= bytes.len();
    if files.insert(name, bytes).is_some() {
        return Err("Duplicate ODB++ member".into());
    }
    Ok(())
}

pub(super) fn job(
    kind: Format,
    bytes: &[u8],
    matrix_only: bool,
    cancel: &AtomicBool,
) -> Result<Job, String> {
    if matches!(kind, Format::Zip) {
        return zip_job(bytes, matrix_only, cancel);
    }
    let mut files = Job::new();
    let mut remaining = if matrix_only { 1 << 20 } else { MAX_BYTES };
    let buffer;
    let bytes = if matches!(kind, Format::Tgz) {
        buffer = bounded(
            GzDecoder::new(bytes),
            if matrix_only { 8 << 20 } else { 64 << 20 },
        )?;
        &buffer[..]
    } else {
        bytes
    };
    let mut archive = tar::Archive::new(bytes);
    let entries = archive.entries().map_err(|e| e.to_string())?.raw(true);
    for (idx, entry) in entries.enumerate() {
        check_cancelled(cancel, CANCELLED)?;
        if idx >= 8192 {
            return Err("Too many ODB++ archive entries".into());
        }
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.header().entry_type().is_file()
            && let Some(k) = key(&String::from_utf8_lossy(&entry.path_bytes()), matrix_only)
        {
            let content = bounded(entry, remaining)?;
            insert(&mut files, k, content, &mut remaining)?;
        }
    }
    Ok(files)
}

fn zip_job(bytes: &[u8], matrix_only: bool, cancel: &AtomicBool) -> Result<Job, String> {
    let mut files = Job::new();
    let mut remaining = if matrix_only { 1 << 20 } else { MAX_BYTES };
    let mut archive = zip_content::archive(bytes)?;
    let names: Vec<_> = archive
        .file_names()
        .flatten()
        .filter_map(|name| key(&name, matrix_only).map(|k| (name.into_owned(), k)))
        .collect();
    for (name, k) in names {
        check_cancelled(cancel, CANCELLED)?;
        let entry = zip_content::entry(&mut archive, &name, remaining)?;
        insert(&mut files, k, entry, &mut remaining)?;
    }
    Ok(files)
}
