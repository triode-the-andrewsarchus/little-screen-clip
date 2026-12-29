use super::*;
use little_clip_core::CommandRequest;
use rustix::process::Resource;
use std::{path::PathBuf, time::Duration};

fn packages() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LITTLE_CLIP_TABLE_PACKAGES") {
        return Some(dir.into());
    }
    let exe = std::env::current_exe().ok()?;
    let mut profile = exe.parent()?;
    if profile.ends_with("deps") {
        profile = profile.parent()?
    }
    if !profile.ends_with("debug") && !profile.ends_with("release") {
        return None;
    }
    let dir = profile.parent()?.join("table-packages");
    dir.is_dir().then_some(dir)
}

/// Isolate native decoders from project files and network resources.
pub(super) fn run(
    file: &File,
    script: &str,
    args: &[String],
    images: bool,
    token: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let mut request = CommandRequest::new("bwrap")
        .resource_limit(Resource::Cpu, 8)
        .resource_limit(Resource::As, 3 << 30)
        .resource_limit(Resource::Fsize, if images { 32 << 20 } else { 0 })
        .args([
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            "--clearenv",
            "--setenv",
            "OPENBLAS_NUM_THREADS",
            "1",
            "--setenv",
            "OMP_NUM_THREADS",
            "1",
            "--setenv",
            "LC_ALL",
            "C.UTF-8",
            "--setenv",
            "HOME",
            "/tmp",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--ro-bind-try",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
        ]);
    if !images && let Some(dir) = packages() {
        request = request.arg("--ro-bind").arg(dir).arg("/packages");
    }
    let (request, fd) = request.inherit_handle(file).map_err(|e| e.to_string())?;
    let out = request
        .arg("--ro-bind-fd")
        .arg(fd.to_string())
        .args([
            "/input",
            "--chdir",
            "/tmp",
            "/usr/bin/python3",
            "-I",
            "-B",
            "-c",
            script,
        ])
        .args(args.iter().map(String::as_str))
        .timeout(Duration::from_secs(12))
        .max_output_bytes(if images { 32 << 20 } else { 5 << 20 })
        .max_stderr_bytes(1024)
        .run_cancellable(token)
        .map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout_truncated {
        return Err(format!(
            "Isolated preview failed. {}",
            out.stderr_lossy().trim()
        ));
    }

    Ok(out.stdout)
}
