use super::*;
use little_clip_core::CommandRequest;
use rustix::process::Resource;
use std::time::Duration;

/// Isolate native decoders from project files and network resources.
pub(super) fn request(images: bool) -> CommandRequest {
    CommandRequest::new("bwrap")
        .preview_worker()
        .resource_limit(Resource::Cpu, 8)
        .resource_limit(Resource::As, 3 << 30)
        .resource_limit(Resource::Fsize, if images { 32 << 20 } else { 0 })
        .timeout(Duration::from_secs(12))
        .max_output_bytes(if images { 32 << 20 } else { 5 << 20 })
        .max_stderr_bytes(1024)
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
            "--chdir",
            "/tmp",
        ])
}

pub(super) fn bind_input(request: CommandRequest, file: &File) -> Result<CommandRequest, String> {
    let (request, fd) = request.inherit_handle(file).map_err(|e| e.to_string())?;
    Ok(request
        .arg("--ro-bind-fd")
        .arg(fd.to_string())
        .arg("/input"))
}

pub(super) fn input(file: &File) -> Result<CommandRequest, String> {
    bind_input(request(true), file)
}

pub(super) fn run(
    file: &File,
    script: &str,
    args: &[String],
    images: bool,
    token: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let request = if images {
        input(file)?
    } else {
        let mut request = request(false);
        if let Some(dir) = little_clip_core::process::python_packages() {
            request = request.arg("--ro-bind").arg(dir).arg("/packages");
        }
        bind_input(request, file)?
    };
    python(request, script, args, token)
}

pub(super) fn python(
    request: CommandRequest,
    script: &str,
    args: &[String],
    token: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let request = request
        .args(["/usr/bin/python3", "-I", "-B", "-c", script])
        .args(args.iter().map(String::as_str));
    output(request, token)
}

pub(super) fn output(request: CommandRequest, token: &AtomicBool) -> Result<Vec<u8>, String> {
    let out = request.run_cancellable(token).map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout_truncated {
        return Err(format!(
            "Isolated preview failed. {}",
            out.stderr_lossy().trim()
        ));
    }

    Ok(out.stdout)
}
