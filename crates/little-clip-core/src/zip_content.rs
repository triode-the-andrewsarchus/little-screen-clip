//! Bounded ZIP access for document previews; never extracts paths.
use std::io::{Cursor, Read, Seek, SeekFrom};
use zip::ZipArchive;

#[derive(Clone, Copy)]
struct IndexLimits {
    entries: u64,
    bytes: u64,
    zip64: bool,
    prefix: u64,
}

const PACKAGE: IndexLimits = IndexLimits {
    entries: 131_072,
    zip64: true,
    bytes: 16 << 20,
    prefix: 0,
};

const DOCUMENT: IndexLimits = IndexLimits {
    entries: 8192,
    zip64: false,
    bytes: 4 << 20,
    prefix: 0,
};

/// Opens a small, single-disk ZIP after bounding its central directory allocation.
///
/// # Errors
/// Rejects malformed, duplicate-entry, ZIP64, and oversized containers.
pub fn archive(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
    prefixed_archive(bytes, 0)
}

/// Check the ZIP signature after a format-specific header while retaining
/// absolute member and directory offsets from the beginning of the document.
pub(crate) fn prefixed_archive(
    bytes: &[u8],
    offset: usize,
) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
    let body = bytes.get(offset..).ok_or("Truncated content archive")?;
    if bytes.len() > 64 * 1024 * 1024
        || !(body.starts_with(b"PK\x03\x04") || body.starts_with(b"PK\x05\x06"))
    {
        return Err("Invalid or oversized content archive".into());
    }
    let count = directory(
        bytes.len() as u64,
        &bytes[bytes.len().saturating_sub(65_557)..],
        DOCUMENT,
    )?;
    let archive = ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if archive.len() != count {
        return Err("Duplicate content archive entries".into());
    }
    Ok(archive)
}

/// Opens a retained seekable file after bounding its encoded size and ZIP index.
///
/// # Errors
/// Rejects non-regular, oversized, malformed or ZIP64 containers.
pub fn archive_file(
    file: std::fs::File,
    max_bytes: u64,
) -> Result<ZipArchive<std::fs::File>, String> {
    open_file(file, max_bytes, DOCUMENT, 0)
}

/// Opens a large application or design package ZIP. A validated CRX header can precede the ZIP payload.
/// Package manifests may follow many thousands of assets, so bound the
/// complete index separately from the much smaller displayed inventory.
///
/// # Errors
/// Rejects invalid offsets, oversized indexes, duplicate names and multi-disk archives.
pub fn package_archive(
    file: std::fs::File,
    prefix: u64,
) -> Result<ZipArchive<std::fs::File>, String> {
    open_file(file, 1 << 33, IndexLimits { prefix, ..PACKAGE }, prefix)
}

/// Open a package whose ZIP records use absolute file offsets, including
/// the application header. Only the ZIP signature is displaced.
///
/// # Errors
/// Rejects invalid signatures, relative offsets and unbounded ZIP indexes.
pub fn absolute_package_archive(
    file: std::fs::File,
    header_len: u64,
) -> Result<ZipArchive<std::fs::File>, String> {
    open_file(file, 1 << 33, PACKAGE, header_len)
}

fn open_file(
    mut file: std::fs::File,
    max_bytes: u64,
    limits: IndexLimits,
    signature: u64,
) -> Result<ZipArchive<std::fs::File>, String> {
    let length = validate_source(&mut file, max_bytes, signature)?;
    let tail_length = length.min(65_557 + 76);
    file.seek(SeekFrom::End(-(tail_length as i64)))
        .map_err(|e| e.to_string())?;
    let mut tail = vec![0; tail_length as usize];
    file.read_exact(&mut tail).map_err(|e| e.to_string())?;
    let count = directory(length, &tail, limits)?;
    let archive = ZipArchive::new(file).map_err(|e| e.to_string())?;
    if archive.len() != count || archive.offset() != limits.prefix {
        return Err("Duplicate content archive entries".into());
    }
    Ok(archive)
}

fn validate_source(file: &mut std::fs::File, max_bytes: u64, prefix: u64) -> Result<u64, String> {
    if crate::kernel_interface::classify_handle(file)
        .map_err(|e| e.to_string())?
        .protected()
    {
        return Err("Kernel interfaces are inspection-only".into());
    }
    file.seek(SeekFrom::Start(prefix))
        .map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return Err("Invalid or oversized content archive".into());
    }
    let mut signature = [0; 4];
    file.read_exact(&mut signature).map_err(|e| e.to_string())?;
    // A genuinely empty archive starts with its end-of-directory record.
    // Both forms still pass the same bounded directory validation below.
    if signature != *b"PK\x03\x04" && (prefix != 0 || signature != *b"PK\x05\x06") {
        return Err("Invalid content ZIP signature".into());
    }
    Ok(metadata.len())
}

fn directory(length: u64, tail: &[u8], limits: IndexLimits) -> Result<usize, String> {
    let offset = tail
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or("Missing ZIP directory")?;
    let (before, end) = tail.split_at(offset);
    let header = end.get(..22).ok_or("Truncated ZIP directory")?;
    if end.len() != 22 + usize::from(u16::from_le_bytes([header[20], header[21]])) {
        return Err("Invalid ZIP comment length".into());
    }
    let position = (length - end.len() as u64)
        .checked_sub(limits.prefix)
        .ok_or("Invalid ZIP prefix")?;
    let (count, size, start) =
        if before.len() >= 20 && before[before.len() - 20..].starts_with(b"PK\x06\x07") {
            if !limits.zip64 {
                return Err("Unexpected ZIP64 index".into());
            }
            zip64_directory(before, position)?
        } else {
            classic_directory(header, position)?
        };
    if count > limits.entries || size > limits.bytes || (count != 0 && start == 0) {
        return Err("Content ZIP directory exceeds the import budget".into());
    }
    Ok(count as usize)
}

fn classic_directory(header: &[u8], position: u64) -> Result<(u64, u64, u64), String> {
    if header[4..8] != [0; 4] || header[8..10] != header[10..12] {
        return Err("Inconsistent ZIP volume or entry count".into());
    }
    let count = u16::from_le_bytes([header[10], header[11]]);
    let size = u32::from_le_bytes(header[12..16].try_into().unwrap());
    let start = u32::from_le_bytes(header[16..20].try_into().unwrap());
    if u64::from(start) + u64::from(size) != position {
        return Err("Invalid ZIP directory offset".into());
    }
    Ok((u64::from(count), u64::from(size), u64::from(start)))
}

// Windows application packages commonly use ZIP64 even for a handful of
// members. Accept the fixed single-disk layout only, without extensible data.
fn zip64_directory(before: &[u8], position: u64) -> Result<(u64, u64, u64), String> {
    let block = before
        .last_chunk::<76>()
        .ok_or("Truncated ZIP64 directory")?;
    let number = |index: usize| u64::from_le_bytes(block[index..index + 8].try_into().unwrap());
    if &block[..4] != b"PK\x06\x06"
        || number(4) != 44
        || block[16..24] != [0; 8]
        || number(24) != number(32)
        || block[60..64] != [0; 4]
        || block[72..] != [1, 0, 0, 0]
    {
        return Err("Unsupported ZIP64 directory layout".into());
    }
    let end = number(64);
    let size = number(40);
    let start = number(48);
    if position.checked_sub(76) != Some(end) || start.checked_add(size) != Some(end) {
        return Err("Invalid ZIP64 directory offset".into());
    }
    Ok((number(32), size, start))
}

/// Reads one member with both declared and actual expansion limits.
///
/// # Errors
/// Rejects missing, encrypted, oversized or unreadable members.
pub fn entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, String> {
    let mut file = archive.by_name(name).map_err(|e| format!("{name}: {e}"))?;
    if !file.is_file() || file.size() > limit as u64 {
        return Err(format!("{name} exceeds the import budget"));
    }
    let mut bytes = Vec::new();
    file.by_ref()
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > limit {
        return Err(format!("Expanded {name} exceeds the import budget"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_package_offsets_keep_the_leading_header_in_the_index() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"head").unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("record", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"payload").unwrap();
        let file = zip.finish().unwrap();
        assert!(package_archive(file.try_clone().unwrap(), 4).is_err());
        assert!(absolute_package_archive(file.try_clone().unwrap(), 5).is_err());
        let mut archive = absolute_package_archive(file, 4).unwrap();
        assert_eq!(entry(&mut archive, "record", 10).unwrap(), b"payload");
    }

    #[test]
    fn application_zip64_stays_single_volume_and_bounded() {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .start_file("manifest.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"{}").unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        // MSIX and AppX set sentinel values in the classic end record even
        // for tiny packages. Build the ZIP64 trailer from the actual index.
        let at = bytes.len() - 22;
        let mut end = bytes.split_off(at);
        let size = u32::from_le_bytes(end[12..16].try_into().unwrap()) as u64;
        let start = u32::from_le_bytes(end[16..20].try_into().unwrap()) as u64;
        bytes.extend_from_slice(b"PK\x06\x06");
        bytes.extend_from_slice(&44_u64.to_le_bytes());
        bytes.extend_from_slice(&[45, 0, 45, 0]);
        for n in [0, 1, 1, size, start] {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
        bytes.extend_from_slice(b"PK\x06\x07\0\0\0\0");
        bytes.extend_from_slice(&(at as u64).to_le_bytes());
        bytes.extend_from_slice(&1_u32.to_le_bytes());
        end[4..20].fill(0xff);
        bytes.extend(end);
        let open = |bytes: &[u8]| {
            let mut file = tempfile::tempfile().unwrap();
            file.write_all(bytes).unwrap();
            package_archive(file, 0)
        };
        let mut archive64 = open(&bytes).unwrap();
        assert_eq!(entry(&mut archive64, "manifest.json", 2).unwrap(), b"{}");
        assert!(archive(&bytes).is_err());
        for offset in [4, 16, 24, 40, 48, 64, 72] {
            let mut bad = bytes.clone();
            bad[at + offset] ^= 1;
            assert!(open(&bad).is_err(), "ZIP64 offset {offset}");
        }
        bytes[at + 24..at + 40].fill(0xff);
        assert!(open(&bytes).is_err());
    }
    #[test]
    fn empty_archives_are_valid_but_truncated_directory_records_are_not() {
        use std::io::Write;
        let bytes = zip::ZipWriter::new(Cursor::new(Vec::new()))
            .finish()
            .unwrap()
            .into_inner();
        assert!(archive(&bytes).unwrap().is_empty());
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(&bytes).unwrap();
        assert!(archive_file(file, 1024).unwrap().is_empty());
        for length in 0..bytes.len() {
            assert!(archive(&bytes[..length]).is_err());
        }
        let mut invalid = bytes.clone();
        invalid[10] = 1;
        assert!(archive(&invalid).is_err());
    }
    #[test]
    fn file_and_memory_readers_share_directory_and_member_limits() {
        use std::io::Write;
        let bytes = include_bytes!("../tests/fixtures/ebooks/journey.epub");
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        let mut zip = archive_file(file.try_clone().unwrap(), bytes.len() as u64).unwrap();
        assert_eq!(
            entry(&mut zip, "mimetype", 64).unwrap(),
            b"application/epub+zip"
        );
        assert_eq!(
            entry(&mut zip, "mimetype", usize::MAX).unwrap(),
            b"application/epub+zip"
        );
        assert!(entry(&mut zip, "Books/main.opf", 10).is_err());
        assert!(archive_file(file, bytes.len() as u64 - 1).is_err());
    }
}
