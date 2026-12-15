//! Shared synchronous desktop IPC transport; callers keep it off the UI thread.

use little_clip_core::ipc::{IpcRequest, IpcResponse, MAX_IPC_REQUEST_BYTES, RuntimeDirectory};

// Match the largest existing desktop reader (Shelf inventory). Callers can
// impose tighter limits on individual replies, such as hydrated slot data.
pub(crate) const MAX_REPLY_BYTES: u64 = 96 * 1024 * 1024;
use std::io::{BufRead, BufReader, Write};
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
    let encoded = BoundedRequest::encode(request, max_request_bytes)?;
    let runtime = RuntimeDirectory::open()?;
    let mut stream = UnixStream::connect(runtime.socket_path())?;
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    on_send();
    stream.write_all(&encoded.bytes)?;
    read_response(BufReader::new(stream), max_bytes)
}

fn read_response(
    reader: impl BufRead,
    max_bytes: u64,
) -> Result<IpcResponse, Box<dyn std::error::Error>> {
    let limit = max_bytes.min(MAX_REPLY_BYTES);
    let mut line = Vec::new();
    let count = reader.take(limit + 1).read_until(b'\n', &mut line)?;
    if count == 0 {
        return Err("Daemon closed connection without responding".into());
    }
    if count as u64 > limit {
        return Err(format!("Daemon response exceeds the {limit}-byte limit").into());
    }
    if !line.ends_with(b"\n") {
        return Err("Daemon closed connection before completing its response".into());
    }
    Ok(serde_json::from_slice(&line)?)
}

struct BoundedRequest {
    bytes: Vec<u8>,
    limit: usize,
}

impl BoundedRequest {
    fn encode(request: &IpcRequest, limit: usize) -> Result<Self, Box<dyn std::error::Error>> {
        let mut frame = Self {
            bytes: Vec::new(),
            limit: limit.min(MAX_IPC_REQUEST_BYTES),
        };
        serde_json::to_writer(&mut frame, request)?;
        frame.write_all(b"\n")?;
        Ok(frame)
    }
}

impl Write for BoundedRequest {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(std::io::Error::other(format!(
                "Shared hand request exceeds the {}-byte limit. Place this content as a file instead.",
                self.limit
            )));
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
            crate::send_ipc_request(&request).map_err(|error| error.to_string())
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
    fn request_limit_includes_newline_before_handoff() {
        let request = IpcRequest::GetState;
        let body = serde_json::to_vec(&request).unwrap();
        let frame = BoundedRequest::encode(&request, body.len() + 1).unwrap();
        assert_eq!(frame.bytes, [body.as_slice(), b"\n"].concat());
        let sent = std::cell::Cell::new(false);
        let error = request_on_send(&request, None, MAX_REPLY_BYTES, body.len(), || {
            sent.set(true)
        })
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("{}-byte limit", body.len()))
        );
        assert!(!sent.get());
    }

    #[test]
    fn desktop_reader_requires_one_complete_bounded_reply() {
        let line = b"{\"Success\":{\"message\":\"ok\"}}\n";
        let limit = line.len() as u64;
        assert!(matches!(
            read_response(&line[..], limit).unwrap(),
            IpcResponse::Success { .. }
        ));
        assert!(read_response(&line[..], limit - 1).is_err());
        assert!(read_response(&line[..line.len() - 1], limit).is_err());
        assert!(
            read_response(&b""[..], limit)
                .unwrap_err()
                .to_string()
                .contains("without responding")
        );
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
