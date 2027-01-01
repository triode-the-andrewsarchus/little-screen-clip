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

pub(super) enum Worker {
    Table,
    Font,
    Design,
    Lottie,
}

impl Worker {
    /// Try a native reader on the pinned file. Only a clean unsupported
    /// reply permits retrying with the specialist reader. A crash, timeout,
    /// cancellation or rejection must not start another decoder.
    pub(super) fn read(
        self,
        file: &File,
        args: &[String],
        token: &AtomicBool,
    ) -> Result<Option<Vec<u8>>, String> {
        self.invoke(args, token, |binary| bind_input(request(binary), file))
    }

    fn invoke(
        self,
        args: &[String],
        token: &AtomicBool,
        prepare: impl FnOnce(bool) -> Result<CommandRequest, String>,
    ) -> Result<Option<Vec<u8>>, String> {
        let (name, binary) = match self {
            Self::Table => ("clip-table-worker", false),
            Self::Font => ("clip-font-worker", true),
            Self::Design => ("clip-design-worker", true),
            Self::Lottie => ("clip-lottie-worker", true),
        };
        let Some(worker) = std::env::current_exe().ok().and_then(|host| {
            let host = host.as_path();
            // Cargo puts test executables in a deps subdirectory of the profile.
            #[cfg(test)]
            let host = host
                .parent()
                .filter(|p| p.ends_with("deps"))
                .unwrap_or(host);
            little_clip_core::process::bundled_worker(host, name)
        }) else {
            return Ok(None);
        };
        let output = prepare(binary)?
            .arg("--ro-bind")
            .arg(worker)
            .args(["/reader", "--", "/reader"])
            .args(args.iter().map(String::as_str))
            .run_cancellable(token)
            .map_err(|error| error.to_string())?;
        if output.status.code() == Some(3) && output.stdout.is_empty() && !output.stdout_truncated {
            return Ok(None);
        }
        checked_output(output).map(Some)
    }
}

// The rich-text parser only sees a private, read-only copy of one MAPI
// property. The compound file and its other attachments stay in the host.
pub(crate) fn outlook_text(input: &[u8], cancel: &AtomicBool) -> Result<(String, bool), String> {
    let bytes = Worker::Design
        .invoke(&["--outlook-rtf".into()], cancel, |binary| {
            // Bubblewrap materializes the read-only input before the child starts.
            Ok(request(binary)
                .max_output_bytes(2 << 20)
                .stdin_bytes(input.to_vec())
                .args(["--ro-bind-data", "0", "/input"]))
        })?
        .ok_or("The rich text reader is unavailable")?;
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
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
    let request = request
        .args(["/usr/bin/python3", "-I", "-B", "-c", script])
        .args(args.iter().map(String::as_str));
    output(request, token)
}

pub(super) fn output(request: CommandRequest, token: &AtomicBool) -> Result<Vec<u8>, String> {
    let out = request.run_cancellable(token).map_err(|e| e.to_string())?;
    checked_output(out)
}

pub(super) fn checked_output(out: little_clip_core::CommandOutput) -> Result<Vec<u8>, String> {
    if !out.status.success() || out.stdout_truncated {
        return Err(format!(
            "Isolated preview failed. {}",
            out.stderr_lossy().trim()
        ));
    }

    Ok(out.stdout)
}
