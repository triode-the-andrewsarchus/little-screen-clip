//! Separately licensed native reader, isolated from application content and networking.
use crate::{
    file_source::{FileSource, ReadCheck, read_held_snapshot},
    multisample::{Document, Instrument},
    preview_cache::Cache,
    process::CommandRequest,
};
use std::{
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

/// Checks the Logic EXS binary prefix before handing it to the helper.
pub fn is_exs_header(bytes: &[u8]) -> bool {
    matches!(bytes.get(..3), Some([0, 1, 0] | [1, 1, 0]))
}

/// Reads Kontakt or Logic sample-map metadata with the isolated native helper.
///
/// # Errors
/// Returns errors for unavailable helpers and invalid or unsupported input.
pub fn read(path: &Path, token: &AtomicBool) -> Result<Document, String> {
    let helper = std::env::var_os("LITTLE_CLIP_NKI_HELPER")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.join("nki-helper")))
        })
        .ok_or("Cannot locate native sample-map helper")?;
    read_with(&helper, path, token)
}

/// Reads the sample mapping using a specific helper installation directory.
///
/// # Errors
/// Returns errors for unavailable helpers and invalid or unsupported input.
pub fn read_with(helper: &Path, path: &Path, token: &AtomicBool) -> Result<Document, String> {
    // Only the validated mapping reply is reusable. Sample paths remain
    // unresolved until an explicit audition under the viewer's current guard.
    static MAPS: Cache<(PathBuf, Vec<u8>), Vec<u8>> = Cache::new(4 << 20);
    let reader = FileSource::capture(&helper.join("little-clip-nki")).map_err(|_| {
        "Native sample-map reader is not installed. Build it with: python3 scripts/build_multisample_helper.py."
    })?;
    let (mut file, source) = ReadCheck::default().open(path, None, token)?;
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exs"))
    {
        let mut prefix = [0; 3];
        file.read_exact_at(&mut prefix, 0)
            .map_err(|error| error.to_string())?;
        if !is_exs_header(&prefix) {
            return Err("Expected a Logic EXS binary header".into());
        }
    }
    let key = (reader.path().to_owned(), reader.revision_key());
    let mut fresh = None;
    let reply = MAPS.load(&source, key, token, || {
        let (bytes, _) = read_held_snapshot(&mut file, 64 << 20).map_err(|e| e.to_string())?;
        source.check_file(&file)?;
        let reply = extract(helper, bytes, token)?;
        fresh = Some(mapping(&reply)?);
        reader.check()?;
        let cost = reply.capacity();
        Ok((reply, cost))
    })?;
    source.check_file(&file)?;
    fresh.map_or_else(|| mapping(&reply), Ok)
}

fn extract(helper: &Path, bytes: Vec<u8>, token: &AtomicBool) -> Result<Vec<u8>, String> {
    let result = CommandRequest::new("bwrap")
        .preview_worker()
        .resource_limit(rustix::process::Resource::As, 536_870_912)
        .resource_limit(rustix::process::Resource::Cpu, 15)
        .resource_limit(rustix::process::Resource::Fsize, 67_108_864)
        .args([
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            "--clearenv",
            "--setenv",
            "PATH",
            "/usr/bin:/bin",
            "--setenv",
            "HOME",
            "/tmp",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--dir",
            "/etc",
            "--ro-bind-try",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--ro-bind",
        ])
        .arg(helper)
        .args(["/helper", "--chdir", "/tmp", "/helper/little-clip-nki"])
        .stdin_bytes(bytes)
        .timeout(Duration::from_secs(20))
        .max_output_bytes(4 * 1024 * 1024)
        .run_cancellable(token)
        .map_err(|e| format!("Native sample-map reader: {e}"))?;
    if !result.status.success() || result.stdout_truncated {
        return Err("Cannot open this instrument. It may be protected, too large, or require a sample reader that is unavailable.".into());
    }
    Ok(result.stdout)
}

fn mapping(reply: &[u8]) -> Result<Document, String> {
    let instruments: Vec<Instrument> = serde_json::from_slice(reply)
        .map_err(|e| format!("Invalid native sample-map response: {e}"))?;
    let doc = Document {
        instruments,
        notes: vec!["Preview plays external samples only. Instrument scripts, effects and embedded samples are unavailable.".into()],
        pcm: None,
    };
    doc.validate()?;
    Ok(doc)
}
