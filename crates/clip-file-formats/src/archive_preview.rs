//! Read-only archive protocol shared by Files and the little-screen renderer.
use little_clip_core::{CommandRequest, process::bundled_worker};
use rustix::process::Resource;
use std::{
    borrow::Cow,
    fs::File,
    io::Read,
    path::{Component, Path},
    sync::atomic::AtomicBool,
    time::Duration,
};

/// Reads a listing or selected ordinal from an admitted ordinary archive handle.
/// The archive reader emits one JSON header per member, followed by requested bytes.
/// `selection` is `none`, `all`, or the decimal zero-based member ordinal.
///
/// # Errors
/// Rejects a missing worker, unsupported/corrupt archives, cancellation, and exceeded process limits.
pub fn run_reader(
    file: &File,
    kind: &str,
    selection: &str,
    budget: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    if budget > 64 << 20 {
        return Err("Archive payload budget exceeds 64 MiB".into());
    }
    // Standalone cargo runs and older installations may lack the helper.
    // Select one reader before parsing. Never retry a rejected archive.
    let request = match std::env::current_exe()
        .ok()
        .and_then(|host| bundled_worker(&host, "clip-archive-worker"))
    {
        Some(worker) => CommandRequest::new(worker),
        None if matches!(kind, "7z" | "rar" | "cab") => CommandRequest::new("python3")
            .args(["-I", "-S", "-c"])
            .arg(format!(
                "{}\n{}",
                crate::inspection::LIBARCHIVE_READER,
                include_str!("archive_preview/packed.py")
            )),
        None => return Err("The bundled archive reader is required for this format".into()),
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

/// Takes one bounded metadata header from a reply produced by [`run_reader`].
///
/// # Errors
/// Returns an error if the length or format of the header is invalid.
pub fn header(input: &mut &[u8]) -> Result<(String, bool, u64), String> {
    let end = input
        .iter()
        .take(32 * 1024)
        .position(|b| *b == b'\n')
        .ok_or("Missing archive entry header")?;
    let row = serde_json::from_slice(&input[..end]).map_err(|e| e.to_string())?;
    *input = &input[end + 1..];
    Ok(row)
}

/// ZIP equivalent of a worker header, borrowing the name when possible.
/// The fields are the original name, directory flag and uncompressed size.
pub type ZipHeader<'a> = (Cow<'a, str>, bool, u64);

/// Read central-directory metadata without decompressing a member.
/// Both inventory views skip links and special files. Callers performing
/// extraction must reject an archive if any member was skipped.
///
/// # Errors
/// Returns an error if the member name cannot be decoded.
pub fn zip_header<'a, R: Read + ?Sized>(
    member: &'a zip::read::ZipFile<'_, R>,
) -> Result<Option<ZipHeader<'a>>, String> {
    let kind = member.unix_mode().unwrap_or(0) & 0o170000;
    if member.is_symlink() || !matches!(kind, 0 | 0o100000 | 0o040000) {
        return Ok(None);
    }
    let name = member.name().map_err(|error| error.to_string())?;
    Ok(Some((
        name,
        member.is_dir() || kind == 0o040000,
        member.size(),
    )))
}

/// Validates an archive member name and normalizes its ordinary path components.
/// Returns no name for a root marker.
///
/// # Errors
/// Rejects oversized names, control characters, absolute paths and traversal.
pub fn member_path(name: &str) -> Result<Option<String>, String> {
    // Retain full member provenance; do not join it onto the archive's parent.
    if name.len() > 4096 || name.contains(['\\', '\0']) || name.chars().any(char::is_control) {
        return Err("Unsafe archive member name".into());
    }
    let path = Path::new(name);
    if path.is_absolute()
        || path
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err("Unsafe archive member path".into());
    }
    let canonical = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    Ok((!canonical.is_empty()).then_some(canonical))
}

/// Identifies a visible raster member in a comic's reading order.
pub fn comic_page_name(name: &str) -> bool {
    !name
        .split('/')
        .any(|part| part.starts_with('.') || part == "__MACOSX")
        && Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "avif"
                )
            })
}
