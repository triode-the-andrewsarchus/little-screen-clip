//! Shared synchronous desktop IPC transport; callers keep it off the UI thread.

use little_clip_core::ipc::{IpcRequest, IpcResponse, RuntimeDirectory};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

pub use little_clip_core::ipc::socket_path;

pub fn request(
    request: &IpcRequest,
    timeout: Option<Duration>,
    max_bytes: u64,
    max_request_bytes: usize,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    request_on_send(request, timeout, max_bytes, max_request_bytes, || {})
}

/// Calls `on_send` after preparation succeeds, immediately before writing to the socket.
/// Once this hook runs, a missing reply cannot rule out daemon ownership.
pub(crate) fn request_on_send(
    request: &IpcRequest,
    timeout: Option<Duration>,
    max_bytes: u64,
    max_request_bytes: usize,
    on_send: impl FnOnce(),
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let mut encoded = BoundedRequest {
        bytes: Vec::new(),
        limit: max_request_bytes,
    };
    serde_json::to_writer(&mut encoded, request)?;
    let runtime = RuntimeDirectory::open()?;
    let mut stream = UnixStream::connect(runtime.socket_path())?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    on_send();
    stream.write_all(&encoded.bytes)?;
    stream.write_all(b"\n")?;
    let mut reader = BufReader::new(stream).take(max_bytes.saturating_add(1));
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if line.len() as u64 > max_bytes {
        return Err("Clipboard response exceeds the input limit".into());
    }
    Ok(serde_json::from_str(&line)?)
}

struct BoundedRequest {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for BoundedRequest {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other(
                "Shared hand request exceeds the daemon's 1 MiB limit; place this content as a file instead",
            ));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// Retained handoffs may wait indefinitely for a daemon reply. Keep their fixed
// worker/queue budget independent of cancellable previews. QueueFull is returned
// before invoking the operation; admitted writes keep their completion receiver.
/// Returns the bounded executor reserved for retained mutations and handoffs.
///
/// Its two workers and sixteen queue slots are independent of read-only previews.
pub fn mutation_jobs() -> &'static little_clip_core::BackgroundJobs {
    static JOBS: std::sync::LazyLock<little_clip_core::BackgroundJobs> =
        std::sync::LazyLock::new(|| little_clip_core::BackgroundJobs::new(2, 16));
    &JOBS
}

/// An accepted daemon request whose result survives view changes and has no
/// post-write deadline. The owning UI must retain it until completion.
pub struct PendingRequest {
    receiver:
        std::sync::mpsc::Receiver<Result<Result<IpcResponse, String>, little_clip_core::JobError>>,
}

impl PendingRequest {
    /// Submits a daemon request without a post-write reply deadline.
    pub fn submit(request: IpcRequest) -> Self {
        Self::submit_with(request, mutation_jobs(), |request| {
            self::request(&request, None, u64::MAX, usize::MAX).map_err(|error| error.to_string())
        })
    }

    /// Submits through the supplied executor and transport, retaining the result.
    pub fn submit_with(
        request: IpcRequest,
        jobs: &little_clip_core::BackgroundJobs,
        send: impl FnOnce(IpcRequest) -> Result<IpcResponse, String> + Send + 'static,
    ) -> Self {
        Self::start(jobs, move || send(request))
    }

    /// Queues an owned operation; queue rejection is reported before it runs.
    pub fn start(
        jobs: &little_clip_core::BackgroundJobs,
        operation: impl FnOnce() -> Result<IpcResponse, String> + Send + 'static,
    ) -> Self {
        let (_, receiver) = jobs.submit(Duration::MAX, operation);
        Self { receiver }
    }

    /// Polls completion and defers host-window closure while the request is pending.
    pub fn poll(&self, ctx: &egui::Context) -> Option<Result<IpcResponse, String>> {
        let result = self.try_result();
        if result.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        result
    }

    /// Takes an available completion without blocking or changing window state.
    pub fn try_result(&self) -> Option<Result<IpcResponse, String>> {
        match self.receiver.try_recv() {
            Ok(result) => Some(
                result
                    .map_err(|error| error.to_string())
                    .and_then(|result| result),
            ),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(
                "Daemon worker disconnected; operation outcome is unknown".to_owned(),
            )),
        }
    }
}

pub fn action_result(response: IpcResponse) -> Result<(), String> {
    match response {
        IpcResponse::OpResult { .. } | IpcResponse::Success { .. } => Ok(()),
        IpcResponse::Error { error } => Err(error),
        _ => Err("unexpected response from daemon".to_owned()),
    }
}

// A hand acknowledgment is independent from successful desktop publication.
// All image-copy callers share the same success/failure policy.
pub(crate) fn copy_image_to_targets(
    bytes: &[u8],
    mime: &str,
    hand: little_clip_core::HandSide,
    cancelled: impl Fn() -> bool,
    mut push: impl FnMut(&IpcRequest) -> Result<(), String>,
    mut copy: impl FnMut(&[u8], &str) -> Result<(), String>,
) -> Result<bool, String> {
    if cancelled() {
        return Err("Image clipboard copy cancelled".into());
    }
    let ipc_result = push(&IpcRequest::PushImage {
        bytes: bytes.to_vec(),
        mime: mime.to_owned(),
        hand,
    });
    if cancelled() {
        return Err("Image clipboard copy cancelled".into());
    }
    copy(bytes, mime).map_err(|clipboard| match &ipc_result {
        Ok(()) => format!("Hand push succeeded, but OS clipboard failed: {clipboard}"),
        Err(ipc) => {
            format!("Could not copy image to clipboard: daemon: {ipc}; OS clipboard: {clipboard}")
        }
    })?;
    Ok(ipc_result.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::{BackgroundJobs, JobError};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    };

    #[test]
    fn request_preparation_failure_does_not_mark_the_payload_as_sent() {
        let sent = std::cell::Cell::new(false);
        let result = request_on_send(&IpcRequest::GetState, None, u64::MAX, 0, || sent.set(true));
        assert!(result.is_err());
        assert!(!sent.get());
    }

    #[test]
    fn stalled_mutations_leave_previews_available_and_reject_before_execution() {
        let (started, starts) = mpsc::channel();
        let mut releases = Vec::new();
        let mut pending = Vec::new();
        for _ in 0..2 {
            let (release, wait) = mpsc::channel();
            releases.push(release);
            let started = started.clone();
            pending.push(PendingRequest::start(mutation_jobs(), move || {
                started.send(()).unwrap();
                wait.recv_timeout(Duration::from_secs(10)).unwrap();
                Ok(IpcResponse::Success {
                    message: "completed".into(),
                })
            }));
        }
        for _ in 0..2 {
            starts.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        let executions = Arc::new(AtomicUsize::new(0));
        for _ in 0..16 {
            let executions = executions.clone();
            pending.push(PendingRequest::start(mutation_jobs(), move || {
                executions.fetch_add(1, Ordering::SeqCst);
                Ok(IpcResponse::Success {
                    message: "queued completion".into(),
                })
            }));
        }
        let rejected_counter = executions.clone();
        let rejected = PendingRequest::start(mutation_jobs(), move || {
            rejected_counter.fetch_add(1, Ordering::SeqCst);
            Err("must never run".into())
        });
        assert!(matches!(
            rejected.receiver.recv_timeout(Duration::from_secs(5)),
            Ok(Err(JobError::QueueFull))
        ));
        let (_, preview) = BackgroundJobs::global().submit(Duration::from_secs(5), || 42);
        assert_eq!(
            preview.recv_timeout(Duration::from_secs(5)).unwrap(),
            Ok(42)
        );
        assert_eq!(executions.load(Ordering::SeqCst), 0);
        for release in releases {
            release.send(()).unwrap();
        }
        for request in pending {
            assert!(matches!(
                request.receiver.recv_timeout(Duration::from_secs(5)),
                Ok(Ok(Ok(IpcResponse::Success { .. })))
            ));
        }
        assert_eq!(executions.load(Ordering::SeqCst), 16);
    }
}
