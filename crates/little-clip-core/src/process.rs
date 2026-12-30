#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "The shared runner owns process construction and lifecycle"
)]
//! Bounded execution of local external commands.
//!
//! This module is the shared boundary for tools launched by operations, the daemon, and the
//! workbench. It bounds captured output, kills timed-out children, and reports launch failures
//! consistently. Commands run with the application's user permissions; callers must treat script
//! paths and arguments as a local-code trust boundary.

use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::os::{
    fd::{AsRawFd, FromRawFd},
    unix::process::CommandExt,
};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};
use thiserror::Error;
use wait_timeout::ChildExt;

mod handoff;
mod preview;
pub(crate) use preview::bundled_companion;
pub use preview::bundled_worker;

type ObserveBytes = Box<dyn FnMut(&[u8]) + Send>;
type PipeReader = Option<thread::JoinHandle<(Vec<u8>, bool)>>;

enum Observer {
    StdoutPrefix(ObserveBytes),
    StderrChunk(ObserveBytes),
}

const CANCEL_INTERVAL: Duration = Duration::from_millis(50);

enum Progress<'a> {
    Periodic {
        next: Instant,
        poll: &'a mut dyn FnMut(),
    },
    Stream {
        ready: mpsc::Receiver<()>,
        deliver: &'a mut dyn FnMut(),
    },
}

impl Progress<'_> {
    /// Return how long the child wait can still block. A pipe reader wakes
    /// this worker directly, while file snapshots keep their 50 ms cadence.
    fn before_wait(&mut self, limit: Duration) -> Duration {
        let start = Instant::now();
        let delay = match self {
            Self::Periodic { next, poll } => {
                if start >= *next {
                    poll();
                    *next = Instant::now() + CANCEL_INTERVAL;
                }
                // wait_timeout rounds down to whole milliseconds. If it wakes
                // early, wait only the remainder before polling again.
                next.saturating_duration_since(Instant::now()) + Duration::from_millis(1)
            }
            Self::Stream { ready, deliver } => match ready.recv_timeout(limit) {
                Ok(()) => {
                    deliver();
                    Duration::ZERO
                }
                Err(mpsc::RecvTimeoutError::Timeout) => Duration::ZERO,
                // Stdout closed. Wait normally for the exit status.
                Err(mpsc::RecvTimeoutError::Disconnected) => limit,
            },
        };
        delay.min(limit.saturating_sub(start.elapsed()))
    }
}

/// Optional Python module directory mounted by isolated preview helpers.
pub fn python_packages() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LITTLE_CLIP_TABLE_PACKAGES") {
        return Some(dir.into());
    }
    build_resource("table-packages")
}

/// Locate optional dependencies beside this checkout's Cargo profiles.
pub(crate) fn build_resource(relative: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut profile = exe.parent()?;
    if profile.ends_with("deps") {
        profile = profile.parent()?
    }
    if !profile.ends_with("debug") && !profile.ends_with("release") {
        return None;
    }
    let dir = profile.parent()?.join(relative);
    dir.is_dir().then_some(dir)
}

/// Duplicates an inherited descriptor without adopting the supplied number.
///
/// The duplicate is close-on-exec and at least descriptor 3. Invalid integers
/// return an error without constructing an invalid borrowed descriptor. Callers
/// still validate the input's content policy or the output's transport role.
///
/// # Errors
/// Returns descriptor validation, allocation or process-limit errors from `fcntl`.
pub fn duplicate_inherited_handle(
    descriptor: std::os::fd::RawFd,
) -> std::io::Result<std::fs::File> {
    // SAFETY: F_DUPFD_CLOEXEC accepts an integer, validates it in the kernel,
    // and returns an independent live descriptor. No pointer is dereferenced.
    let duplicate = unsafe { libc::fcntl(descriptor, libc::F_DUPFD_CLOEXEC, 3) };
    if duplicate < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: successful fcntl returned a new descriptor owned only by us. File
    // takes that ownership once, retaining it until Drop; the original is untouched.
    Ok(unsafe { std::fs::File::from_raw_fd(duplicate) })
}

/// Default maximum number of bytes retained from each command output stream.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 256 * 1024;

/// Immutable settings for one local command execution.
#[derive(Debug, Clone)]
pub struct CommandRequest {
    program: OsString,
    args: Vec<OsString>,
    current_dir: Option<PathBuf>,
    envs: Vec<(OsString, OsString)>,
    clear_environment: bool,
    content_inputs: Vec<std::sync::Arc<std::fs::File>>,
    stdin: Option<Arc<Vec<u8>>>,
    timeout: Duration,
    max_output_bytes: usize,
    max_stderr_bytes: Option<usize>,
    capture_stdout: bool,
    capture_stderr: bool,
    own_process_group: bool,
    die_with_parent: bool,
    preview: bool,
    resource_limits: Vec<(rustix::process::Resource, u64)>,
}

/// Apply after dispatch and exec in disposable decoders only. A normal
/// executable transition would reset the dumpable flag if set before exec.
pub fn restrict_decoder() -> Result<(), String> {
    use rustix::process::{DumpableBehavior, Resource, Rlimit};
    rustix::process::setrlimit(
        Resource::Core,
        Rlimit {
            current: Some(0),
            maximum: Some(0),
        },
    )
    .map_err(|e| e.to_string())?;
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable)
        .map_err(|e| e.to_string())?;
    rustix::thread::set_no_new_privs(true).map_err(|e| e.to_string())
}

impl CommandRequest {
    /// Creates a request with a 30-second timeout and bounded stdout/stderr capture.
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            current_dir: None,
            envs: Vec::new(),
            clear_environment: false,
            content_inputs: Vec::new(),
            stdin: None,
            timeout: Duration::from_secs(30),
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            max_stderr_bytes: None,
            capture_stdout: true,
            capture_stderr: true,
            own_process_group: false,
            die_with_parent: false,
            preview: false,
            resource_limits: Vec::new(),
        }
    }

    /// Starts a disposable helper with an empty environment and an owned
    /// process group. The helper must not survive its parent.
    pub fn helper(program: impl Into<OsString>) -> Self {
        Self::new(program)
            .clear_environment()
            .own_process_group()
            .die_with_parent()
    }

    /// Desktop handoffs inherit the session environment and outlive this app.
    /// Use with the handoff reaper via [Self::launch_handoff].
    pub fn detached(program: impl Into<OsString>) -> Self {
        Self::new(program).own_process_group()
    }

    /// Sets the working directory for the spawned child process.
    pub fn current_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.current_dir = Some(dir.into());
        self
    }

    /// Sets an environment variable override for the spawned child process.
    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.envs.push((key.into(), value.into()));
        self
    }

    /// Starts with an empty environment before applying any request overrides.
    pub fn clear_environment(mut self) -> Self {
        self.clear_environment = true;
        self
    }

    /// Owns a read-only helper's process group, including its decoder children.
    ///
    /// Bounded runs terminate remaining group members before draining pipes.
    /// Persistent callers using `build_command` must manage the group themselves.
    pub fn own_process_group(mut self) -> Self {
        self.own_process_group = true;
        self
    }

    /// Kills the child if its creating parent thread exits on Linux.
    ///
    /// This also covers abrupt application exit. The spawning thread must
    /// outlive the child; ordinary cancellation and reaping remain the caller's
    /// responsibility. Other platforms retain the ordinary child lifecycle.
    pub fn die_with_parent(mut self) -> Self {
        self.die_with_parent = true;
        self
    }

    /// Opt in to the bundled launcher for cancellable, read-only previews.
    /// The launcher applies the child limits and replaces itself with the
    /// reader. A failed exec is a nonzero reader exit. Persistent commands,
    /// handoffs, writes and unsupported input layouts keep direct spawning.
    pub fn preview_worker(mut self) -> Self {
        self.preview = true;
        self
    }

    /// Adds a soft and hard resource limit applied before child execution.
    ///
    /// CPU limits use seconds; address-space and file-size limits use bytes.
    /// Limits apply in the order supplied and never alter the parent process.
    /// Setup failures are reported by spawning the command (or [`Self::run`]).
    pub fn resource_limit(mut self, resource: rustix::process::Resource, value: u64) -> Self {
        self.resource_limits.push((resource, value));
        self
    }

    /// Appends one opaque operating-system argument.
    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Pins an ordinary content input and appends its inherited descriptor path.
    ///
    /// Device nodes and kernel-interface files are rejected before opening their
    /// contents. The child keeps the original inode even if the source path changes.
    /// Inputs remain open for the lifetime of this request and are inherited only
    /// by the spawned child, without changing the parent's close-on-exec flags.
    ///
    /// # Errors
    /// Returns an I/O error if the path is unavailable, is not ordinary file
    /// content, or its descriptor cannot be duplicated.
    pub fn arg_content_file(self, path: impl AsRef<Path>) -> std::io::Result<Self> {
        self.arg_content_file_with_suffix(path, "")
    }
    /// Appends an already owned ordinary input as an inherited descriptor.
    ///
    /// This also supports unlinked temporary snapshots without reopening their
    /// staging names. The request retains its own descriptor through spawning.
    ///
    /// # Errors
    /// Rejects protected/nonregular handles and descriptor duplication failures.
    pub fn arg_owned_content_file(self, source: std::fs::File) -> std::io::Result<Self> {
        if crate::kernel_interface::classify_handle(&source)?.protected()
            || !source.metadata()?.is_file()
        {
            return Err(std::io::Error::other("Input is not ordinary file content"));
        }
        self.arg_content_handle(source, OsStr::new(""))
    }
    /// Adds a pinned input with a tool-specific selector, such as ImageMagick's `[0]`.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::arg_content_file`].
    pub fn arg_content_file_with_suffix(
        self,
        path: impl AsRef<Path>,
        suffix: &str,
    ) -> std::io::Result<Self> {
        let source = crate::kernel_interface::open_content(path.as_ref(), true)?;
        self.arg_content_handle(source, OsStr::new(suffix))
    }

    /// Appends an output child path under an inherited ordinary directory handle.
    ///
    /// Use this for tool-owned files in private staging directories. The request
    /// retains the parent through command execution, including after pathname
    /// replacement. Existing protected targets are rejected without opening their
    /// contents. This does not lock directory entries or install a final output;
    /// callers retain staging ownership and enforce their publication policy.
    ///
    /// # Examples
    /// ```no_run
    /// use little_clip_core::process::CommandRequest;
    /// let staging = tempfile::tempdir()?;
    /// CommandRequest::new("qpdf")
    ///     .arg_content_file("input.pdf")?
    ///     .arg_content_output(staging.path().join("edited.pdf"))?
    ///     .run()?;
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// Returns an I/O error for an invalid filename, protected or unavailable
    /// parent/target, or descriptor duplication failure.
    pub fn arg_content_output(self, path: impl AsRef<Path>) -> std::io::Result<Self> {
        let path = path.as_ref();
        let name = path.file_name().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "Missing output filename")
        })?;
        let parent = path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let directory = crate::kernel_interface::pin_content_directory(parent)?;
        let target = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(name);
        match crate::kernel_interface::require_content(&target) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let mut suffix = OsString::from("/");
        suffix.push(name);
        self.arg_content_handle(directory.into_file(), &suffix)
    }

    /// Retains an explicitly supplied handle and inherits a duplicate in the child.
    ///
    /// Returns the descriptor number in that child. The caller supplies the
    /// handle's admission policy; this does not open or classify any pathname.
    /// Parent close-on-exec flags remain unchanged.
    ///
    /// # Errors
    /// Returns an I/O error if descriptor duplication fails.
    pub fn inherit_handle(
        mut self,
        source: &std::fs::File,
    ) -> std::io::Result<(Self, std::os::fd::RawFd)> {
        let source = std::fs::File::from(rustix::io::fcntl_dupfd_cloexec(source, 3)?);
        let fd = source.as_raw_fd();
        self.content_inputs.push(std::sync::Arc::new(source));
        Ok((self, fd))
    }

    fn arg_content_handle(self, source: std::fs::File, suffix: &OsStr) -> std::io::Result<Self> {
        let (mut request, fd) = self.inherit_handle(&source)?;
        let mut argument = OsString::from(format!("/proc/self/fd/{fd}"));
        argument.push(suffix);
        request.args.push(argument);
        Ok(request)
    }

    /// Appends multiple opaque operating-system arguments.
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Supplies bytes to the command's standard input and closes it after writing.
    pub fn stdin_bytes(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.stdin = Some(Arc::new(bytes.into()));
        self
    }

    /// Sets the maximum time the child may run before it is killed.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the maximum retained bytes for each of stdout and stderr.
    pub fn max_output_bytes(mut self, max_output_bytes: usize) -> Self {
        self.max_output_bytes = max_output_bytes;
        self
    }

    /// Overrides the retained stderr limit for commands that produce large stdout payloads.
    pub fn max_stderr_bytes(mut self, limit: usize) -> Self {
        self.max_stderr_bytes = Some(limit);
        self
    }

    /// Disables stdout capture, directing stdout to null.
    pub fn discard_stdout(mut self) -> Self {
        self.capture_stdout = false;
        self
    }

    /// Disables stderr capture, directing stderr to null.
    pub fn discard_stderr(mut self) -> Self {
        self.capture_stderr = false;
        self
    }

    /// Disables both stdout and stderr capture.
    pub fn discard_output(mut self) -> Self {
        self.capture_stdout = false;
        self.capture_stderr = false;
        self
    }

    /// Starts an external application with null standard streams and transfers
    /// the child to a shared reaper. The application owns its own lifetime.
    ///
    /// # Errors
    /// Returns an error if the reaper or the command cannot be started.
    pub fn launch_handoff(&self) -> std::io::Result<()> {
        handoff::launch(self.build_command())
    }

    /// Runs this request, collecting bounded output while the child executes.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::Spawn`] if the process executable cannot be started,
    /// [`CommandError::Writer`] if standard input writing fails,
    /// [`CommandError::Wait`] if waiting for the child process fails,
    /// or [`CommandError::TimedOut`] if the command exceeds the configured timeout duration.
    pub fn run(&self) -> Result<CommandOutput, CommandError> {
        self.run_inner(None, None, None)
    }

    /// Runs a read-only command until completion, cancellation, or timeout.
    ///
    /// Checks cancellation every 50 ms, kills and reaps the child, and drains
    /// output readers before returning. Accepted writes should use [`Self::run`]
    /// so cancellation cannot hide effects that already happened.
    ///
    /// # Errors
    ///
    /// Returns [`CommandError::Cancelled`] when the token is set, or the same
    /// launch, I/O, and timeout errors as [`Self::run`].
    pub fn run_cancellable(&self, cancelled: &AtomicBool) -> Result<CommandOutput, CommandError> {
        if cancelled.load(Ordering::Relaxed) {
            return Err(CommandError::Cancelled);
        }
        self.run_inner(Some(cancelled), None, None)
    }

    /// Runs a cancellable read-only command, polling progress on the calling worker.
    ///
    /// The callback runs at most once per 50 ms wait interval. Keep it bounded;
    /// it can inspect immutable helper snapshots without another polling thread.
    ///
    /// # Errors
    /// Returns the same errors as [`Self::run_cancellable`].
    pub fn run_cancellable_with_progress(
        &self,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(),
    ) -> Result<CommandOutput, CommandError> {
        if cancelled.load(Ordering::Relaxed) {
            return Err(CommandError::Cancelled);
        }
        self.run_inner(
            Some(cancelled),
            Some(Progress::Periodic {
                next: Instant::now(),
                poll: &mut progress,
            }),
            None,
        )
    }

    /// Runs a cancellable command and observes stderr chunks as they are drained.
    ///
    /// The observer runs on the stderr reader thread. It must return promptly and bound
    /// any observations it retains. Normal output capture limits still apply.
    ///
    /// # Errors
    /// Returns the same errors as [Self::run_cancellable].
    pub fn run_cancellable_observing_stderr(
        &self,
        cancelled: &AtomicBool,
        observe: impl FnMut(&[u8]) + Send + 'static,
    ) -> Result<CommandOutput, CommandError> {
        self.run_inner(
            Some(cancelled),
            None,
            Some(Observer::StderrChunk(Box::new(observe))),
        )
    }

    /// Inspect the bounded stdout prefix on the pipe reader and deliver the
    /// latest complete record on the worker. Never block the reader on a
    /// consumer or treat a pipe read boundary as a record boundary.
    pub(crate) fn run_streaming_preview(
        &self,
        cancelled: &AtomicBool,
        mut observe: impl FnMut(&[u8]) -> bool + Send + 'static,
        mut deliver: impl FnMut(),
    ) -> Result<CommandOutput, CommandError> {
        let (signal, ready) = mpsc::sync_channel(1);
        let notify = move |bytes: &[u8]| {
            if observe(bytes) {
                let _ = signal.try_send(());
            }
        };
        self.run_inner(
            Some(cancelled),
            Some(Progress::Stream {
                ready,
                deliver: &mut deliver,
            }),
            Some(Observer::StdoutPrefix(Box::new(notify))),
        )
    }

    fn prepare_child(&self, command: &mut Command) {
        let inputs = self.content_inputs.clone();
        let limits = self.resource_limits.clone();
        if !inputs.is_empty() || !limits.is_empty() {
            // SAFETY: only fcntl and setrlimit syscalls run after fork. Both
            // vectors are allocated beforehand; the callback allocates nothing
            // and acquires no locks. Parent descriptors stay CLOEXEC and parent
            // resource limits remain unchanged; setup applies only in the child.
            unsafe {
                command.pre_exec(move || {
                    for &(resource, value) in &limits {
                        rustix::process::setrlimit(
                            resource,
                            rustix::process::Rlimit {
                                current: Some(value),
                                maximum: Some(value),
                            },
                        )?;
                    }
                    for input in &inputs {
                        let fd = input.as_raw_fd();
                        let flags = libc::fcntl(fd, libc::F_GETFD);
                        if flags < 0
                            || libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) < 0
                        {
                            return Err(std::io::Error::last_os_error());
                        }
                    }
                    Ok(())
                });
            }
        }
    }

    /// Builds a command whose pinned inputs remain owned through spawning.
    ///
    /// The caller owns child lifetime, pipe handling, cancellation and timeouts.
    /// Use [`Self::run`] for ordinary bounded commands. This is for persistent
    /// decoders and players with their own existing lifecycle management.
    pub fn build_command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args);
        self.configure(&mut command);
        self.prepare_child(&mut command);
        if self.die_with_parent {
            guard_parent(&mut command);
        }
        command
    }

    fn configure(&self, command: &mut Command) {
        if let Some(dir) = &self.current_dir {
            command.current_dir(dir);
        }
        if self.clear_environment {
            command.env_clear();
        }
        for (key, value) in &self.envs {
            command.env(key, value);
        }
        if self.own_process_group {
            command.process_group(0);
        }
    }

    fn capture_outputs(
        &self,
        child: &mut std::process::Child,
        observer: Option<Observer>,
    ) -> (PipeReader, PipeReader) {
        let limit = self.max_output_bytes;
        let stderr_limit = self.max_stderr_bytes.unwrap_or(limit);
        let (out, err) = match observer {
            Some(Observer::StdoutPrefix(_)) => (observer, None),
            _ => (None, observer),
        };
        let stdout = child
            .stdout
            .take()
            .map(|pipe| thread::spawn(move || read_capped(pipe, limit, out)));
        let stderr = child
            .stderr
            .take()
            .map(|pipe| thread::spawn(move || read_capped(pipe, stderr_limit, err)));
        (stdout, stderr)
    }

    fn run_inner(
        &self,
        cancelled: Option<&AtomicBool>,
        progress: Option<Progress<'_>>,
        observer: Option<Observer>,
    ) -> Result<CommandOutput, CommandError> {
        if cancelled.is_some_and(|token| token.load(Ordering::Relaxed)) {
            return Err(CommandError::Cancelled);
        }
        let mut command = self.supervised_command(cancelled.is_some());
        command
            .stdout(if self.capture_stdout {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stderr(if self.capture_stderr {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        let mut child = command.spawn().map_err(|source| CommandError::Spawn {
            program: self.program.clone(),
            source,
        })?;

        let (stdout_reader, stderr_reader) = self.capture_outputs(&mut child, observer);
        let stdin_writer = self.stdin.clone().map(|bytes| {
            let mut stdin = child.stdin.take().expect("stdin was piped");
            thread::spawn(move || stdin.write_all(&bytes))
        });

        let status = match self.wait(&mut child, cancelled, progress) {
            Ok(status) => status,
            Err(error) => {
                if !matches!(&error, CommandError::Wait(error)
                    if error.raw_os_error() == Some(rustix::io::Errno::CHILD.raw_os_error()))
                {
                    if self.own_process_group {
                        kill_owned_group(&child);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                }
                drain_threads(stdout_reader, stderr_reader, stdin_writer);
                return Err(error);
            }
        };

        let (stdout, stdout_truncated) = stdout_reader
            .map(|reader| reader.join().map_err(|_| CommandError::Reader))
            .transpose()?
            .unwrap_or_default();
        let (stderr, stderr_truncated) = stderr_reader
            .map(|reader| reader.join().map_err(|_| CommandError::Reader))
            .transpose()?
            .unwrap_or_default();

        if let Some(writer) = stdin_writer {
            writer
                .join()
                .map_err(|_| CommandError::Writer(std::io::Error::other("stdin writer panicked")))?
                .map_err(CommandError::Writer)?;
        }

        Ok(CommandOutput {
            status,
            stdout,
            stderr,
            stdout_truncated,
            stderr_truncated,
        })
    }

    fn wait(
        &self,
        child: &mut std::process::Child,
        cancelled: Option<&AtomicBool>,
        mut progress: Option<Progress<'_>>,
    ) -> Result<ExitStatus, CommandError> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        use rustix::process::{Pid, PidfdFlags, WaitId, WaitIdOptions, pidfd_open, waitid};

        let pid = Pid::from_child(child);
        let pidfd = self
            .own_process_group
            .then(|| pidfd_open(pid, PidfdFlags::empty()).ok())
            .flatten();
        let start = Instant::now();
        loop {
            if cancelled.is_some_and(|token| token.load(Ordering::Relaxed)) {
                return Err(CommandError::Cancelled);
            }
            let remaining = self.timeout.saturating_sub(start.elapsed());
            if remaining.is_zero() {
                return Err(CommandError::TimedOut {
                    program: self.program.clone(),
                    timeout: self.timeout,
                });
            }
            let interval = if cancelled.is_some() {
                remaining.min(CANCEL_INTERVAL)
            } else {
                remaining
            };
            let interval = progress
                .as_mut()
                .map_or(interval, |p| p.before_wait(interval));
            if self.own_process_group {
                // Keep the leader waitable until descendants have been signalled. Reaping
                // first would allow the process-group identifier to be recycled.
                match waitid(
                    WaitId::Pid(pid),
                    WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT,
                ) {
                    Ok(Some(_)) => {
                        kill_owned_group(child);
                        return child.wait().map_err(CommandError::Wait);
                    }
                    Ok(None) => {
                        if let Some(pidfd) = &pidfd {
                            let mut fds = [PollFd::new(pidfd, PollFlags::IN)];
                            // An unrepresentable timeout can be revisited after a bounded wait.
                            let timeout =
                                Timespec::try_from(interval.min(Duration::from_secs(1800)))
                                    .expect("30 minutes fits in a timespec");
                            match poll(&mut fds, Some(&timeout)) {
                                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                                Err(error) => return Err(CommandError::Wait(error.into())),
                            }
                        } else {
                            thread::sleep(interval.min(Duration::from_millis(10)));
                        }
                    }
                    Err(rustix::io::Errno::INTR) => continue,
                    Err(error) => return Err(CommandError::Wait(error.into())),
                }
            } else if let Some(status) = child.wait_timeout(interval).map_err(CommandError::Wait)? {
                return Ok(status);
            }
        }
    }
}

/// Bounded command output and exit status.
#[derive(Debug, Clone)]
pub struct CommandOutput {
    /// Process exit status.
    pub status: ExitStatus,
    /// Retained stdout bytes, potentially capped at the request limit.
    pub stdout: Vec<u8>,
    /// Retained stderr bytes, potentially capped at the request limit.
    pub stderr: Vec<u8>,
    /// Whether stdout contained more bytes than retained.
    pub stdout_truncated: bool,
    /// Whether stderr contained more bytes than retained.
    pub stderr_truncated: bool,
}

impl CommandOutput {
    /// Returns stdout decoded lossily for diagnostics or text-oriented commands.
    pub fn stdout_lossy(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    /// Returns stderr decoded lossily, including a truncation marker when applicable.
    pub fn stderr_lossy(&self) -> String {
        let mut text = String::from_utf8_lossy(&self.stderr).into_owned();
        if self.stderr_truncated {
            text.push_str("\n[stderr truncated]");
        }
        text
    }
}

/// Failure to launch, wait for, or collect one local command.
#[derive(Debug, Error)]
pub enum CommandError {
    /// The caller cancelled a read-only command; its child has been reaped.
    #[error("command cancelled")]
    Cancelled,
    /// The executable could not be launched.
    #[error("failed to spawn {program:?}: {source}")]
    Spawn {
        /// Requested executable path or name.
        program: OsString,
        /// Operating-system launch error.
        source: std::io::Error,
    },
    /// Waiting for the child failed.
    #[error("failed while waiting for command: {0}")]
    Wait(#[source] std::io::Error),
    /// Writing supplied stdin failed.
    #[error("failed while writing command stdin: {0}")]
    Writer(#[source] std::io::Error),
    /// A reader thread unexpectedly panicked.
    #[error("command output reader panicked")]
    Reader,
    /// The child was killed after exceeding its requested limit.
    #[error("{program:?} exceeded the {} second timeout", timeout.as_secs())]
    TimedOut {
        /// Requested executable path or name.
        program: OsString,
        /// Time limit that was exceeded.
        timeout: Duration,
    },
}

/// Arms Linux parent-death ownership before spawning a command.
///
/// The child receives `SIGKILL` when its creating parent thread exits. The
/// spawning thread must outlive the child. This does not replace cancellation,
/// process-group ownership or reaping. Setup errors are reported by
/// [`Command::spawn`]; other platforms leave the command unchanged.
pub fn guard_parent(command: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        let parent = std::process::id() as libc::pid_t;
        // SAFETY: the child callback makes only async-signal-safe Linux syscalls.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::getppid() != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ECHILD));
                }
                Ok(())
            });
        }
    }
}

/// Resolves `program` through `PATH`, or accepts an executable path directly.
pub fn command_available(program: impl AsRef<OsStr>) -> Option<PathBuf> {
    let program = program.as_ref();
    let path = Path::new(program);
    if path.components().count() > 1 {
        return path.is_file().then(|| path.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|directory| {
        let candidate = directory.join(program);
        candidate.is_file().then_some(candidate)
    })
}

/// Resolves a bundled helper script or directory under `scripts/` independently of the current working directory.
///
/// Checks ancestors of the running executable (`current_exe()`), the workspace root relative to
/// `CARGO_MANIFEST_DIR`, and finally the relative `scripts/<relative_path>` fallback.
pub fn resolve_bundled_script(relative_path: impl AsRef<Path>) -> PathBuf {
    let relative = Path::new("scripts").join(relative_path.as_ref());
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1) {
            let candidate = ancestor.join(&relative);
            if candidate.exists() {
                return candidate;
            }
        }
    }
    let manifest_candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(&relative);
    if manifest_candidate.exists() {
        return manifest_candidate;
    }
    relative
}

/// Resolves a Python helper command (`(program, args)`), using `configured_cmd` when non-empty
/// and otherwise resolving `scripts/<script_name>` via [`resolve_bundled_script`].
pub fn resolve_python_script_command(
    configured_cmd: Option<&str>,
    script_name: &str,
) -> (String, Vec<String>) {
    if let Some(cmd) = configured_cmd {
        let parts: Vec<String> = cmd.split_whitespace().map(str::to_string).collect();
        if !parts.is_empty() {
            return (parts[0].clone(), parts[1..].to_vec());
        }
    }
    let script = resolve_bundled_script(script_name);
    let script_str = script.to_string_lossy().into_owned();
    if script.exists() {
        (script_str, Vec::new())
    } else {
        ("python3".to_string(), vec![script_str])
    }
}

fn kill_owned_group(child: &std::process::Child) {
    use rustix::process::{Pid, Signal, kill_process_group};

    let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
}

fn read_capped(
    mut reader: impl Read,
    limit: usize,
    mut observer: Option<Observer>,
) -> (Vec<u8>, bool) {
    let mut retained = Vec::with_capacity(limit.min(8 * 1024));
    let mut buffer = [0_u8; 8 * 1024];
    let mut truncated = false;
    loop {
        let read = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let remaining = limit.saturating_sub(retained.len());
        let copied = read.min(remaining);
        retained.extend_from_slice(&buffer[..copied]);
        match &mut observer {
            Some(Observer::StderrChunk(observe)) => observe(&buffer[..read]),
            Some(Observer::StdoutPrefix(observe)) if copied != 0 => observe(&retained),
            _ => {}
        }
        truncated |= copied < read;
    }
    (retained, truncated)
}

fn drain_threads(
    stdout: PipeReader,
    stderr: PipeReader,
    stdin: Option<thread::JoinHandle<std::io::Result<()>>>,
) {
    if let Some(stdout) = stdout {
        let _ = stdout.join();
    }
    if let Some(stderr) = stderr {
        let _ = stderr.join();
    }
    if let Some(stdin) = stdin {
        let _ = stdin.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_and_desktop_handoff_lifetimes_are_distinct() {
        let helper = CommandRequest::helper("/proc/self/exe");
        assert!(helper.own_process_group && helper.clear_environment && helper.die_with_parent);
        let app = CommandRequest::detached("xdg-open");
        assert!(app.own_process_group && !app.clear_environment && !app.die_with_parent);
    }

    #[test]
    fn native_resource_limits_apply_to_children_without_changing_the_parent() {
        use rustix::process::{Resource, getrlimit};
        let before = [Resource::As, Resource::Cpu, Resource::Fsize].map(getrlimit);
        // Keep a large virtual allocation live across spawning. Limits must be
        // installed without allocating in the forked GUI's inherited address space.
        let reservation = Vec::<u8>::with_capacity(256 * 1024 * 1024);
        std::hint::black_box(&reservation);
        let output = CommandRequest::new("python3")
            .args(["-c", "import json,resource; print(json.dumps([resource.getrlimit(k) for k in (resource.RLIMIT_AS,resource.RLIMIT_CPU,resource.RLIMIT_FSIZE)]))"])
            .resource_limit(Resource::As, 128 * 1024 * 1024)
            .resource_limit(Resource::Cpu, 10)
            .resource_limit(Resource::Fsize, 1024 * 1024)
            .run().unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        let observed: Vec<[u64; 2]> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            observed,
            vec![[128 * 1024 * 1024; 2], [10; 2], [1024 * 1024; 2]]
        );
        for (resource, original) in [Resource::As, Resource::Cpu, Resource::Fsize]
            .into_iter()
            .zip(before)
        {
            assert_eq!(getrlimit(resource), original);
        }
        drop(reservation);
    }

    #[test]
    fn inherited_integer_duplication_rejects_invalid_fds_and_retains_shared_position() {
        use std::io::{Read, Seek, Write};
        assert!(duplicate_inherited_handle(-1).is_err());
        let mut source = tempfile::tempfile().unwrap();
        source.write_all(b"abcdef").unwrap();
        source.rewind().unwrap();
        let mut duplicate = duplicate_inherited_handle(source.as_raw_fd()).unwrap();
        assert!(duplicate.as_raw_fd() >= 3);
        assert!(
            rustix::io::fcntl_getfd(&duplicate)
                .unwrap()
                .contains(rustix::io::FdFlags::CLOEXEC)
        );
        let mut prefix = [0; 2];
        duplicate.read_exact(&mut prefix).unwrap();
        assert_eq!(&prefix, b"ab");
        assert_eq!(source.stream_position().unwrap(), 2);
        drop(source);
        let mut suffix = String::new();
        duplicate.read_to_string(&mut suffix).unwrap();
        assert_eq!(suffix, "cdef");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn parent_owned_command_arms_sigkill_before_exec() {
        let output = CommandRequest::new("python3")
            .args(["-c", "import ctypes; s=ctypes.c_int(); assert ctypes.CDLL(None).prctl(2,ctypes.byref(s),0,0,0)==0; print(s.value)"])
            .die_with_parent()
            .run().unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        assert_eq!(output.stdout, b"9\n");
    }

    #[test]
    fn captures_bounded_output_without_blocking_the_child() {
        let output = CommandRequest::new("sh")
            .arg("-c")
            .arg("printf 1234567890; printf abcdefghij >&2")
            .max_output_bytes(4)
            .run()
            .unwrap();

        assert!(output.status.success());
        assert_eq!(output.stdout, b"1234");
        assert_eq!(output.stderr, b"abcd");
        assert!(output.stdout_truncated);
        assert!(output.stderr_truncated);
    }

    #[test]
    fn observes_only_growing_stdout_prefixes_and_drains_past_the_limit() {
        let bytes = (0..=255u8).cycle().take(64 * 1024).collect::<Vec<_>>();
        let expected = bytes.clone();
        let sizes = Arc::new(parking_lot::Mutex::new(vec![]));
        let observed = sizes.clone();
        let observer = Observer::StdoutPrefix(Box::new(move |prefix| {
            assert!(expected.starts_with(prefix));
            observed.lock().push(prefix.len());
        }));
        let mut input = bytes.as_slice();
        let (output, truncated) = read_capped(&mut input, 10_000, Some(observer));
        assert!(input.is_empty() && truncated);
        assert_eq!(output, bytes[..10_000]);
        let sizes = sizes.lock();
        assert!(sizes.len() >= 2 && sizes.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(sizes.last(), Some(&10_000));
    }

    #[test]
    fn drains_output_while_feeding_input_and_observes_stderr_beyond_the_capture_limit() {
        let observed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let worker_count = observed.clone();
        let input = vec![b'x'; 256 * 1024];
        let output = CommandRequest::new("sh")
            .args(["-c", "head -c 262144 /dev/zero >&2; wc -c"])
            .own_process_group()
            .stdin_bytes(input)
            .max_stderr_bytes(32)
            .timeout(Duration::from_secs(3))
            .run_cancellable_observing_stderr(&AtomicBool::new(false), move |chunk| {
                worker_count.fetch_add(chunk.len(), Ordering::Relaxed);
            })
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout_lossy().trim(), "262144");
        assert_eq!(output.stderr.len(), 32);
        assert!(output.stderr_truncated);
        assert_eq!(observed.load(Ordering::Relaxed), 262144);
    }

    #[test]
    fn a_cancelled_request_leaves_the_program_unstarted() {
        let scratch = tempfile::tempdir().unwrap();
        let marker = scratch.path().join("started");
        let result = CommandRequest::new("touch")
            .arg(marker.as_os_str())
            .own_process_group()
            .run_cancellable(&AtomicBool::new(true));
        assert!(matches!(result, Err(CommandError::Cancelled)));
        assert!(!marker.exists());
    }

    #[test]
    fn kills_command_that_exceeds_timeout() {
        let error = CommandRequest::new("sh")
            .arg("-c")
            .arg("sleep 1")
            .timeout(Duration::from_millis(10))
            .run()
            .unwrap_err();
        assert!(matches!(error, CommandError::TimedOut { .. }));
    }
    #[test]
    fn owned_helper_group_does_not_leave_descendants_holding_pipes() {
        let started = Instant::now();
        let error = CommandRequest::new("sh")
            .args(["-c", "sleep 30 & wait"])
            .own_process_group()
            .timeout(Duration::from_millis(40))
            .run()
            .unwrap_err();
        assert!(matches!(error, CommandError::TimedOut { .. }));
        assert!(started.elapsed() < Duration::from_secs(2));
        let started = Instant::now();
        let output = CommandRequest::new("sh")
            .args(["-c", "sleep 30 & printf done"])
            .own_process_group()
            .run()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"done");
        assert!(started.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn a_completed_stream_record_wakes_the_worker_and_eof_restores_the_child_wait() {
        let (signal, ready) = mpsc::sync_channel(1);
        let count = std::cell::Cell::new(0);
        let mut deliver = || count.set(count.get() + 1);
        let mut progress = Progress::Stream {
            ready,
            deliver: &mut deliver,
        };
        signal.try_send(()).unwrap();
        assert_eq!(progress.before_wait(CANCEL_INTERVAL), Duration::ZERO);
        assert_eq!(count.get(), 1);
        drop(signal);
        assert!(progress.before_wait(Duration::from_secs(2)) > Duration::ZERO);
        assert_eq!(count.get(), 1);
    }

    #[test]
    fn progress_polling_preserves_cancellation_and_reaps_the_child() {
        let cancelled = AtomicBool::new(false);
        let mut polls = 0;
        let result = CommandRequest::new("sh")
            .args(["-c", "exec sleep 1"])
            .run_cancellable_with_progress(&cancelled, || {
                polls += 1;
                if polls == 2 {
                    cancelled.store(true, Ordering::Relaxed);
                }
            });
        assert!(matches!(result, Err(CommandError::Cancelled)));
        assert_eq!(polls, 2);
    }
}

#[cfg(test)]
mod pinned_input_tests {
    use super::*;
    #[test]
    fn owned_unlinked_content_inputs_retain_their_bytes_and_reject_directories() {
        use std::io::{Seek, SeekFrom, Write};
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"owned snapshot").unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        let request = CommandRequest::new("cat")
            .arg_owned_content_file(file)
            .unwrap();
        let output = request.run().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"owned snapshot");
        let directory = tempfile::tempdir().unwrap();
        assert!(
            CommandRequest::new("cat")
                .arg_owned_content_file(std::fs::File::open(directory.path()).unwrap())
                .is_err()
        );
    }
    #[test]
    fn prepared_output_command_keeps_its_directory_and_rejects_protected_targets() {
        let root = tempfile::tempdir().unwrap();
        let original = root.path().join("staging");
        std::fs::create_dir(&original).unwrap();
        let path = original.join("output.pdf");
        let request = CommandRequest::new("sh")
            .args(["-c", "printf 'completed output' > \"$1\"", "sh"])
            .arg_content_output(&path)
            .unwrap();
        let mut command = request.build_command();
        drop(request);
        let moved = root.path().join("moved");
        std::fs::rename(&original, &moved).unwrap();
        std::os::unix::fs::symlink("/proc", &original).unwrap();
        assert!(command.status().unwrap().success());
        assert_eq!(
            std::fs::read(moved.join("output.pdf")).unwrap(),
            b"completed output"
        );
        assert!(CommandRequest::new("sh").arg_content_output(&path).is_err());
        let protected = moved.join("protected");
        std::os::unix::fs::symlink("/dev/null", &protected).unwrap();
        assert!(
            CommandRequest::new("sh")
                .arg_content_output(&protected)
                .is_err()
        );
    }

    #[test]
    fn prepared_command_owns_inputs_after_request_drop_and_path_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ordinary");
        std::fs::write(&path, b"stable command input").unwrap();
        let request = CommandRequest::new("cat").arg_content_file(&path).unwrap();
        let fd = request.content_inputs[0].as_raw_fd();
        let mut command = request.build_command();
        drop(request);
        std::fs::rename(&path, directory.path().join("original")).unwrap();
        std::os::unix::fs::symlink("/dev/null", &path).unwrap();
        // SAFETY: the command's pre-exec closure owns this still-live descriptor.
        assert_ne!(
            unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC,
            0
        );
        let output = command.output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"stable command input");
    }
    #[test]
    fn child_reads_pinned_inode_after_path_is_replaced_by_kernel_alias() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("ordinary");
        std::fs::write(&path, b"pinned ordinary content").unwrap();
        let command = CommandRequest::new("cat").arg_content_file(&path).unwrap();
        std::fs::rename(&path, directory.path().join("original")).unwrap();
        std::os::unix::fs::symlink("/proc/uptime", &path).unwrap();
        let output = command.run().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"pinned ordinary content");
        assert!(CommandRequest::new("cat").arg_content_file(&path).is_err());
    }
}
