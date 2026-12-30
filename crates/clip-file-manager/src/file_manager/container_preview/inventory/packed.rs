//! Read-only RAR, Cabinet and 7-Zip access in a disposable process.
//! The child emits one JSON header per entry followed immediately by
//! that entry's requested bytes. Only the host can install a browsing snapshot.
use super::{ARCHIVE_ENTRIES, Inventory, Members, checkpoint};
use little_clip_core::{CommandRequest, process::bundled_worker};
use rustix::process::Resource;
use std::{fs::File, io::Read, sync::atomic::AtomicBool, time::Duration};

pub(super) fn load(
    file: &File,
    kind: &str,
    cancel: &AtomicBool,
    mut members: Members,
) -> Result<Inventory, String> {
    let all = members.output.is_some();
    let (selection, budget) = match (all, members.target) {
        (true, _) => ("all".to_string(), 64 * 1024 * 1024),
        (false, Some(ordinal)) => (ordinal.to_string(), members.payload_limit()),
        (false, None) => ("none".to_string(), 0),
    };
    let output = run_reader(file, kind, &selection, budget, cancel)?;
    let mut bytes = output.as_slice();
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
        if !directory && (all || members.target == Some(ordinal)) {
            members.read_payload(&mut (&mut bytes).take(size), size, cancel)?;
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
    use little_clip_core::file_source::FileSource;
    use std::path::Path;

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
