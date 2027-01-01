//! Read-only RAR, Cabinet, 7-Zip, CPIO and LHA access in a disposable process.
//! The child emits one JSON header per entry followed immediately by
//! that entry's requested bytes. Only the host can install a browsing snapshot.
use super::{ARCHIVE_ENTRIES, Inventory, Members, checkpoint};
use little_clip_core::{
    CommandRequest, file_source::FileSource, preview_cache::Cache, process::bundled_worker,
};
use rustix::process::Resource;
use std::{
    fs::File,
    io::Read,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

// Only group short, completely enumerated archives. No expansion or page
// decoding is needed to show a listing. A visible child triggers the batch.
const BATCH_BYTES: usize = 2 << 20;
const BATCH_MEMBERS: usize = 8;

pub(super) fn load(
    file: &File,
    kind: &str,
    cancel: &AtomicBool,
    members: Members,
) -> Result<Inventory, String> {
    if members.output.is_some() {
        // A browsing snapshot must always read and validate the pinned input.
        let output = run_reader(file, kind, "all", 64 << 20, cancel)?;
        return decode(&output, members, true, cancel);
    }
    if let Ok(source) = FileSource::capture_file(file)
        && (members.target.is_none() || source.observed_size() <= BATCH_BYTES as u64)
        && source.check().is_ok()
        && let Some(output) = preview_packet(file, &source, kind, members.target, cancel)?
    {
        source.check_file(file)?;
        let grouped = members.target.is_some();
        return decode(&output, members, grouped, cancel);
    }
    // Pinned anonymous inputs and large or individually requested members.
    let (selection, budget) = match members.target {
        Some(ordinal) => (ordinal.to_string(), members.payload_limit()),
        None => ("none".into(), 0),
    };
    let output = run_reader(file, kind, &selection, budget, cancel)?;
    decode(&output, members, false, cancel)
}

struct Listing {
    headers: Arc<Vec<u8>>,
    group: bool,
}

fn preview_packet(
    file: &File,
    source: &FileSource,
    kind: &str,
    target: Option<usize>,
    cancel: &AtomicBool,
) -> Result<Option<Arc<Vec<u8>>>, String> {
    static LISTS: Cache<String, Listing> = Cache::new(4 << 20);
    static GROUPS: Cache<String, Vec<u8>> = Cache::new(16 << 20);
    let listing = LISTS.load(source, kind.to_owned(), cancel, || {
        let headers = Arc::new(run_reader(file, kind, "none", 0, cancel)?);
        let group = can_group(&headers)?;
        let bytes = headers.capacity();
        Ok((Listing { headers, group }, bytes))
    })?;
    if target.is_none() {
        return Ok(Some(listing.headers.clone()));
    }
    if !listing.group {
        return Ok(None);
    }
    let result = GROUPS.load(source, kind.to_owned(), cancel, || {
        let output = run_reader(file, kind, "all", BATCH_BYTES, cancel)?;
        let bytes = output.capacity();
        Ok((output, bytes))
    });
    match result {
        Ok(output) => Ok(Some(output)),
        Err(_) => {
            // An unrelated page can fail its CRC. Still let the same reader
            // validate the requested ordinal on its own.
            checkpoint(cancel)?;
            source.check_file(file)?;
            Ok(None)
        }
    }
}

fn can_group(mut bytes: &[u8]) -> Result<bool, String> {
    let mut remaining = BATCH_BYTES as u64;
    let mut members = Members::default();
    while !bytes.is_empty() {
        if members.observed >= BATCH_MEMBERS {
            return Ok(false);
        }
        let (name, directory, size) = header(&mut bytes)?;
        if size > remaining
            || name
                .split('/')
                .any(|part| part.starts_with('.') && part != ".")
        {
            return Ok(false);
        }
        remaining -= size;
        members.add(&name, directory, size)?;
    }
    Ok(members.observed > 1)
}

fn decode(
    mut bytes: &[u8],
    mut members: Members,
    grouped: bool,
    cancel: &AtomicBool,
) -> Result<Inventory, String> {
    while !bytes.is_empty() {
        checkpoint(cancel)?;
        let (name, directory, size) = header(&mut bytes)?;
        let ordinal = members.observed;
        if ordinal >= ARCHIVE_ENTRIES {
            return Err("Too many archive entries".into());
        }
        members.add(&name, directory, size)?;
        if members.observed == ordinal {
            return Err("Missing archive member name".into());
        }
        if !directory && (members.output.is_some() || members.target == Some(ordinal)) {
            members.read_payload(&mut (&mut bytes).take(size), size, cancel)?;
        } else if !directory && grouped {
            let offset = usize::try_from(size).map_err(|_| "Invalid member size")?;
            bytes = bytes.get(offset..).ok_or("Truncated archive member")?;
        }
    }
    Ok(members.finish(true))
}

fn run_reader(
    file: &File,
    kind: &str,
    selection: &str,
    budget: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    // Standalone cargo runs and older installations may lack the helper.
    // Select one reader before parsing. Never retry a rejected archive.
    let request = match std::env::current_exe()
        .ok()
        .and_then(|host| bundled_worker(&host, "clip-archive-worker"))
    {
        Some(worker) => CommandRequest::new(worker),
        None if matches!(kind, "cpio" | "lha" | "lzh") => {
            return Err("The bundled archive reader is required for CPIO and LHA archives".into());
        }
        None => CommandRequest::new("python3")
            .args(["-I", "-S", "-c"])
            .arg(format!(
                "{}\n{}",
                clip_file_formats::inspection::LIBARCHIVE_READER,
                include_str!("packed.py")
            )),
    };
    let result = request
        .preview_worker()
        .clear_environment()
        .env("LC_ALL", "C.UTF-8")
        .args([kind, selection, &budget.to_string()])
        .arg_owned_content_file(file.try_clone().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?
        .resource_limit(Resource::As, 384 * 1024 * 1024)
        .resource_limit(Resource::Cpu, 5)
        .resource_limit(Resource::Fsize, 0)
        .timeout(Duration::from_secs(6))
        .max_output_bytes(budget + 4 * 1024 * 1024)
        .max_stderr_bytes(1024)
        .run_cancellable(cancel)
        .map_err(|e| format!("Could not start the archive reader: {e}"))?;
    if !result.status.success() || result.stdout_truncated {
        return Err(format!(
            "Archive reader failed: {}",
            result.stderr_lossy().trim()
        ));
    }
    Ok(result.stdout)
}

fn header(input: &mut &[u8]) -> Result<(String, bool, u64), String> {
    let end = input
        .iter()
        .take(32 * 1024)
        .position(|b| *b == b'\n')
        .ok_or("Missing archive entry header")?;
    let row = serde_json::from_slice(&input[..end]).map_err(|e| e.to_string())?;
    *input = &input[end + 1..];
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::super::{extract::Snapshot, read_archive};
    use super::*;
    use std::path::Path;

    #[test]
    fn only_small_complete_groups_with_ordinary_visible_names_can_be_prefetched() {
        let listing = b"[\"a\",false,1]\n[\"b\",false,2097151]\n";
        assert!(can_group(listing).unwrap());
        assert!(!can_group(b"[\"a\",false,2]\n[\"b\",false,2097151]\n").unwrap());
        assert!(!can_group(b"[\"a\",false,1]\n[\"b/.hidden\",false,1]\n").unwrap());
        assert!(can_group(b"[\"a\",false,1]\n[\"./a\",false,1]\n").is_err());
        let rows = (0..=BATCH_MEMBERS)
            .map(|i| format!("[\"{i}\",false,1]\n"))
            .collect::<String>();
        assert!(!can_group(rows.as_bytes()).unwrap());
        assert!(can_group(b"[\"a\",false,1]\n[\"broken").is_err());
    }

    #[test]
    fn grouped_reads_skip_binary_bytes_exactly_and_still_validate_later_headers() {
        let input = b"[\"z\",false,3]\n\n\0x[\"folder\",true,0]\n[\"a\",false,2]\nhi";
        let select = |bytes: &[u8]| {
            decode(
                bytes,
                Members {
                    target: Some(2),
                    ..Default::default()
                },
                true,
                &AtomicBool::new(false),
            )
        };
        assert_eq!(select(input).unwrap().payload.unwrap(), b"hi");
        assert!(select(&input[..input.len() - 1]).is_err());
        assert!(select(&[&input[..], b"[\"a\",false,2]\nhi"].concat()).is_err());
        assert!(select(b"[\"a\",false,7]\nshort").is_err());
    }

    fn cpio(entries: &[(&str, u32, &[u8])]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (index, (name, mode, contents)) in entries
            .iter()
            .copied()
            .chain([("TRAILER!!!", 0, b"".as_slice())])
            .enumerate()
        {
            let header = format!(
                "070701{index:08x}{mode:08x}00000000000000000000000100000000{:08x}00000000000000000000000000000000{:08x}00000000",
                contents.len(),
                name.len() + 1,
            );
            bytes.extend(header.bytes());
            bytes.extend(name.bytes());
            bytes.resize((bytes.len() + 1).next_multiple_of(4), 0);
            bytes.extend_from_slice(contents);
            bytes.resize(bytes.len().next_multiple_of(4), 0);
        }
        bytes
    }

    #[test]
    #[ignore = "requires the bundled clip-archive-worker alongside the test executable"]
    fn cpio_and_lha_browse_members_and_materialize_guarded_snapshots() {
        // Level-0 directory and stored-file headers with the CRC of `sample`.
        let lha = [
            b"\x1b\xd0-lhd-\0\0\0\0\0\0\0\0\0\0\0\0\x10\0\x05notes\0\0".as_slice(),
            b"$>-lh0-\x06\0\0\0\x06\0\0\0\0\0\0\0\x20\0\x0enotes\\note.txt\x46\x97sample\0",
        ]
        .concat();
        let cpio = cpio(&[
            (".", 0o040755, b""),
            ("./folder/note.txt", 0o100644, b"sample"),
            ("./extra.txt", 0o100644, b"second"),
        ]);
        let token = AtomicBool::new(false);
        let dir = tempfile::tempdir().unwrap();
        for (ext, input, member, ordinal) in [
            ("CPIO", cpio.as_slice(), "folder/note.txt", 0),
            ("lha", lha.as_slice(), "notes/note.txt", 1),
            ("LZH", lha.as_slice(), "notes/note.txt", 1),
        ] {
            let path = dir.path().join(format!("sample.{ext}"));
            std::fs::write(&path, input).unwrap();
            assert!(super::super::archive(&path));
            let source = FileSource::capture(&path).unwrap();
            let listing = read_archive(&source, None, &token).unwrap();
            assert!(listing.verified);
            assert_eq!(listing.observed, 2);
            let selected = read_archive(&source, Some(ordinal), &token).unwrap();
            assert_eq!(selected.payload.unwrap(), b"sample");
            let snapshot = Snapshot::load(&path, &token, 1024 * 1024).unwrap();
            assert_eq!(
                std::fs::read(snapshot.root.join(member)).unwrap(),
                b"sample"
            );
            assert!(!dir.path().join(member).exists());
        }
    }

    #[test]
    #[ignore = "requires the bundled clip-archive-worker alongside the test executable"]
    fn cpio_rejects_unsafe_paths_links_and_devices() {
        let token = AtomicBool::new(false);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invalid.cpio");
        for (entry, expected) in [
            (
                ("../escape", 0o100644, b"data".as_slice()),
                "Unsafe archive member path",
            ),
            (
                ("link", 0o120777, b"target".as_slice()),
                "Encrypted or linked members are unsupported",
            ),
            (
                ("device", 0o020666, b"".as_slice()),
                "Unsupported member type",
            ),
        ] {
            std::fs::write(&path, cpio(&[entry])).unwrap();
            let error = Snapshot::load(&path, &token, 1024 * 1024)
                .err()
                .expect("unsafe member was extracted");
            assert!(error.contains(expected), "{error}");
        }
        assert!(!dir.path().join("escape").exists());
    }

    #[test]
    fn rar_and_sevenzip_use_the_same_verified_ordinal_in_preview_and_snapshot() {
        let token = AtomicBool::new(false);
        let dir = tempfile::tempdir().unwrap();
        for (archive, fixture) in [("pages.rar", "comic.cbr"), ("pages.7z", "comic.cb7")] {
            let path = dir.path().join(archive);
            let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(fixture);
            std::fs::copy(fixture, &path).unwrap();
            let source = FileSource::capture(&path).unwrap();
            let listing = read_archive(&source, None, &token).unwrap();
            assert_eq!(listing.observed, 3);
            assert!(listing.verified);
            let input = File::open(&path).unwrap();
            let kind = path.extension().unwrap().to_str().unwrap();
            let page = |index| {
                preview_packet(&input, &source, kind, Some(index), &token)
                    .unwrap()
                    .unwrap()
            };
            assert!(Arc::ptr_eq(&page(1), &page(2)));
            let selected = read_archive(&source, Some(1), &token).unwrap();
            let bytes = selected.payload.unwrap();
            assert!(bytes.starts_with(b"\x89PNG"));
            let snapshot = Snapshot::load(&path, &token, 1024 * 1024).unwrap();
            assert_eq!(
                std::fs::read(snapshot.root.join("page2.png")).unwrap(),
                bytes
            );
            assert!(!dir.path().join("page2.png").exists());
            assert!(Snapshot::load(&path, &token, 1).is_err());
            assert!(read_archive(&source, Some(1), &AtomicBool::new(true)).is_err());
            std::fs::write(&path, b"other contents").unwrap();
            assert!(read_archive(&source, Some(1), &token).is_err());
        }
    }
}
