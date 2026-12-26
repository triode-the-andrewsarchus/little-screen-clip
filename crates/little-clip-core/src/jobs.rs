//! Bounded background work with revision-aware cancellation and timeouts.

mod pool;
pub mod task;
pub use pool::Pool;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

const DEFAULT_WORKERS: usize = 4;
const DEFAULT_QUEUE: usize = 16;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Receives a background task's value or its scheduling/cancellation error.
///
/// Domain failures remain part of `T`, for example `JobReceiver<Result<Image, String>>`.
/// The receiver does not own cancellation; retain the accompanying [`JobTicket`].
pub type JobReceiver<T> = mpsc::Receiver<Result<T, JobError>>;

/// Reports why a background job did not produce a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JobError {
    /// The caller cancelled this revision before it completed.
    #[error("job was cancelled")]
    Cancelled,
    /// The operation exceeded its caller-provided time limit.
    #[error("job timed out")]
    TimedOut,
    /// The shared queue is saturated.
    #[error("background job queue is full")]
    QueueFull,
    /// The operation unwound before it could report completion.
    #[error("background job panicked")]
    Panicked,
}

/// A cancellable revision identifier for work that may become stale.
#[derive(Debug, Clone)]
pub struct JobTicket {
    revision: u64,
    cancelled: Arc<AtomicBool>,
}

impl JobTicket {
    /// Returns this ticket's monotonic revision number.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// Requests cancellation before a queued or running job publishes its result.
    ///
    /// Cancellation does not interrupt an operation that is already running, and
    /// it cannot revoke a result that has already been sent to the receiver.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

/// Bounded executor shared by daemon and workbench background operations.
pub struct BackgroundJobs {
    dispatch: Dispatch,
    next_revision: AtomicU64,
}

enum Dispatch {
    Dedicated(mpsc::SyncSender<Job>),
    Shared(Arc<pool::Lane>),
}

impl BackgroundJobs {
    /// Independent admission and parallelism limits on a named shared pool.
    pub fn shared(pool: Pool, workers: usize, queue: usize) -> Self {
        Self {
            dispatch: Dispatch::Shared(pool::Lane::new(pool, workers, queue)),
            next_revision: AtomicU64::new(1),
        }
    }

    /// Returns the application-wide bounded executor.
    pub fn global() -> &'static Self {
        static JOBS: LazyLock<BackgroundJobs> =
            LazyLock::new(|| BackgroundJobs::new(DEFAULT_WORKERS, DEFAULT_QUEUE));
        &JOBS
    }

    /// Creates a bounded executor with a fixed worker count and queue length.
    #[track_caller]
    pub fn new(workers: usize, queue: usize) -> Self {
        Self::with_name(workers, queue, None)
    }

    /// Creates a bounded executor whose worker names identify its role.
    ///
    /// Worker names append a zero-based index to `name`, such as `inventory-0`.
    /// Queue admission and task lifetimes follow [`Self::new`].
    ///
    /// # Panics
    /// Panics if a worker cannot be created or `name` contains a NUL byte.
    ///
    /// # Examples
    /// ```
    /// use little_clip_core::jobs::BackgroundJobs;
    /// use std::time::Duration;
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let jobs = BackgroundJobs::new_named(1, 1, "inventory");
    /// let (_, result) = jobs.submit(Duration::from_secs(1), || {
    ///     std::thread::current().name().map(str::to_owned)
    /// });
    /// assert_eq!(result.recv()??.as_deref(), Some("inventory-0"));
    /// # Ok(())
    /// # }
    /// ```
    pub fn new_named(workers: usize, queue: usize, name: &str) -> Self {
        Self::with_name(workers, queue, Some(name))
    }

    #[track_caller]
    fn with_name(workers: usize, queue: usize, name: Option<&str>) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<Job>(queue);
        let receiver = Arc::new(Mutex::new(receiver));
        let caller = std::path::Path::new(std::panic::Location::caller().file())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("job");
        for index in 0..workers.max(1) {
            let receiver = Arc::clone(&receiver);
            std::thread::Builder::new()
                .name(name.map_or_else(
                    || format!("clip-{caller}-{index}"),
                    |name| format!("{name}-{index}"),
                ))
                .spawn(move || {
                    loop {
                        let job = match receiver
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .recv()
                        {
                            Ok(job) => job,
                            Err(_) => return,
                        };
                        job();
                    }
                })
                .expect("start dedicated job worker");
        }
        Self {
            dispatch: Dispatch::Dedicated(sender),
            next_revision: AtomicU64::new(1),
        }
    }

    /// Queues work and returns a cancellation ticket plus a single completion receiver.
    ///
    /// Admission is nonblocking: a full queue produces [`JobError::QueueFull`].
    /// Cancellation is checked before starting the operation and after it returns;
    /// operations that need prompt interruption must also check their own token.
    /// The timeout is checked after the operation returns and does not interrupt it.
    pub fn submit<T, F>(
        &self,
        timeout: Duration,
        operation: F,
    ) -> (JobTicket, mpsc::Receiver<Result<T, JobError>>)
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let ticket = JobTicket {
            revision: self.next_revision.fetch_add(1, Ordering::Relaxed),
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let (result_sender, result_receiver) = mpsc::sync_channel(1);
        let worker_sender = result_sender.clone();
        let cancelled = Arc::clone(&ticket.cancelled);
        let job = Box::new(move || {
            if cancelled.load(Ordering::Acquire) {
                let _ = worker_sender.send(Err(JobError::Cancelled));
                return;
            }
            let started = Instant::now();
            // This job owns its work. A panic leaves its result unknown and
            // does not consume the worker that services the rest of the queue.
            let result = catch_unwind(AssertUnwindSafe(operation))
                .map_err(|_| JobError::Panicked)
                .and_then(|value| {
                    if cancelled.load(Ordering::Acquire) {
                        Err(JobError::Cancelled)
                    } else if started.elapsed() > timeout {
                        Err(JobError::TimedOut)
                    } else {
                        Ok(value)
                    }
                });
            let _ = worker_sender.send(result);
        });
        let admitted = match &self.dispatch {
            Dispatch::Dedicated(sender) => sender.try_send(job).is_ok(),
            Dispatch::Shared(lane) => lane.admit(job),
        };
        if !admitted {
            let _ = result_sender.send(Err(JobError::QueueFull));
        }
        (ticket, result_receiver)
    }
}

#[cfg(test)]
mod tests {
    use super::{BackgroundJobs, JobError};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    #[test]
    fn panicking_job_reports_failure_and_the_worker_runs_another_job() {
        let jobs = BackgroundJobs::new(1, 1);
        let (_, failed) = jobs.submit(Duration::MAX, || -> () { panic!("test job unwind") });
        assert_eq!(
            failed.recv_timeout(Duration::from_secs(2)).unwrap(),
            Err(JobError::Panicked)
        );
        let (_, after_failure) = jobs.submit(Duration::MAX, || 42);
        assert_eq!(
            after_failure.recv_timeout(Duration::from_secs(2)).unwrap(),
            Ok(42)
        );
    }

    #[test]
    fn bounded_queue_rejects_excess_work_and_skips_cancelled_queued_work() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (running_ticket, running_result) = jobs.submit(Duration::MAX, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            1
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();

        let queued_runs = Arc::new(AtomicUsize::new(0));
        let queued_counter = Arc::clone(&queued_runs);
        let (queued_ticket, queued_result) = jobs.submit(Duration::MAX, move || {
            queued_counter.fetch_add(1, Ordering::SeqCst);
            2
        });
        queued_ticket.cancel();

        let (_, rejected_result) = jobs.submit(Duration::MAX, || 3);
        assert_eq!(
            rejected_result
                .recv_timeout(Duration::from_secs(5))
                .unwrap(),
            Err(JobError::QueueFull)
        );

        release_tx.send(()).unwrap();
        assert_eq!(
            running_result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Ok(1)
        );
        assert_eq!(
            queued_result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(JobError::Cancelled)
        );
        assert_eq!(queued_runs.load(Ordering::SeqCst), 0);
        drop(running_ticket);
    }

    #[test]
    fn shared_lanes_keep_serial_order_and_independent_admission() {
        let lane = BackgroundJobs::shared(super::Pool::Io, 1, 1);
        let other = BackgroundJobs::shared(super::Pool::Io, 1, 1);
        let (release, wait) = mpsc::channel();
        let (_, first) = lane.submit(Duration::MAX, move || {
            wait.recv_timeout(Duration::from_secs(5)).unwrap()
        });
        let (_, second) = lane.submit(Duration::MAX, || 2);
        let (_, full) = lane.submit(Duration::MAX, || 3);
        assert_eq!(full.try_recv().unwrap(), Err(JobError::QueueFull));
        let (_, independent) = other.submit(Duration::MAX, || {
            std::thread::current().name().unwrap().to_owned()
        });
        assert!(
            independent
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap()
                .starts_with("clip-io-")
        );
        assert_eq!(second.try_recv(), Err(mpsc::TryRecvError::Empty));
        release.send(()).unwrap();
        assert_eq!(first.recv_timeout(Duration::from_secs(3)).unwrap(), Ok(()));
        assert_eq!(second.recv_timeout(Duration::from_secs(3)).unwrap(), Ok(2));
    }

    #[test]
    fn cancellation_while_running_suppresses_result_publication() {
        let jobs = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (ticket, result) = jobs.submit(Duration::MAX, move || {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            "finished after cancellation"
        });

        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        ticket.cancel();
        release_tx.send(()).unwrap();

        assert_eq!(
            result.recv_timeout(Duration::from_secs(5)).unwrap(),
            Err(JobError::Cancelled)
        );
    }
}
