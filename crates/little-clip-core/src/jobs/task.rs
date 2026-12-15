//! Cancellable task ownership shared by preview and search workers.
//!
//! A response deadline retires a read result independently from worker exit.
//! Accepted writes must keep their task owner alive until terminal completion;
//! use [AcceptedWrite] to avoid cancelling queued work on drop.
use super::{BackgroundJobs, JobError, JobTicket};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// Delivery for an admitted mutation. Queue rejection is returned through the
/// same channel. There is no cancellation handle or execution deadline.
#[must_use = "retain the write until its completion has been handled"]
pub struct AcceptedWrite<T>(super::JobReceiver<T>);

impl<T: Send + 'static> AcceptedWrite<T> {
    pub fn start(pool: &BackgroundJobs, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (_, receiver) = pool.submit(Duration::MAX, work);
        Self(receiver)
    }

    /// Polls the completion without imposing a read deadline.
    pub fn poll(&self) -> Option<Result<T, JobError>> {
        poll(&self.0, None)
    }

    /// Preserves transport errors for callers with specific disconnect handling.
    pub fn completion(&self) -> &super::JobReceiver<T> {
        &self.0
    }

    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn controlled(receiver: super::JobReceiver<T>) -> Self {
        Self(receiver)
    }
}

/// A keyed read with its own cancellation and generation. Replacing the slot
/// drops the old task, so a late result cannot be published for a newer key.
pub struct AsyncSlot<K, T> {
    pub key: K,
    pub task: Task<T>,
}

impl<K, T: Send + 'static> AsyncSlot<K, T> {
    pub fn new(key: K, task: Task<T>) -> Self {
        Self { key, task }
    }

    pub fn generation(&self) -> u64 {
        self.task.ticket.revision()
    }

    /// Takes the matching key and completion together, once.
    pub fn take_ready(slot: &mut Option<Self>) -> Option<(K, Result<T, JobError>)> {
        let result = slot.as_ref()?.task.poll()?;
        Some((slot.take()?.key, result))
    }
}

/// Owns cancellation and delivery for one job on an existing bounded executor.
pub struct Task<T> {
    ticket: JobTicket,
    /// Time of submission, including any wait in the bounded queue.
    pub started_at: Instant,
    /// Cooperative cancellation shared with the worker; not proof it has exited.
    pub token: Arc<AtomicBool>,
    receiver: mpsc::Receiver<Result<T, JobError>>,
    response_deadline: Option<Instant>,
}
impl<T: Send + 'static> Task<T> {
    /// Starts a job with the executor's existing execution-time limit.
    pub fn start(
        pool: &BackgroundJobs,
        timeout: Duration,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
    ) -> Self {
        let token = Arc::new(AtomicBool::new(false));
        let worker = token.clone();
        let started_at = Instant::now();
        let (ticket, receiver) = pool.submit(timeout, move || work(&worker));
        Self {
            ticket,
            started_at,
            token,
            receiver,
            response_deadline: None,
        }
    }
    /// Starts work without a time limit; dropping the task still requests cancellation.
    pub fn start_unbounded(
        pool: &BackgroundJobs,
        work: impl FnOnce(&AtomicBool) -> T + Send + 'static,
    ) -> Self {
        Self::start(pool, Duration::MAX, work)
    }
    /// Polls without waiting, rejecting results after a response deadline.
    pub fn poll(&self) -> Option<Result<T, JobError>> {
        let result = poll(&self.receiver, self.response_deadline);
        if matches!(result, Some(Err(JobError::TimedOut))) {
            self.token.store(true, Ordering::Relaxed);
            self.ticket.cancel();
        }
        result
    }
    /// Bounds read-result delivery, requesting cancellation when polling expires.
    ///
    /// An unrepresentably distant deadline remains unbounded. This does not wait
    /// for worker exit or make it safe to release child admission/accepted writes.
    pub fn with_response_deadline(mut self, timeout: Duration) -> Self {
        // An unrepresentably distant deadline cannot expire within this process lifetime.
        self.response_deadline = Instant::now().checked_add(timeout);
        self
    }
}
/// Polls existing job delivery without blocking and applies a read deadline.
pub fn poll<T>(
    receiver: &mpsc::Receiver<Result<T, JobError>>,
    deadline: Option<Instant>,
) -> Option<Result<T, JobError>> {
    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        return Some(Err(JobError::TimedOut));
    }
    match receiver.try_recv() {
        Ok(result) => Some(result),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(_) => Some(Err(JobError::Cancelled)),
    }
}
impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.token.store(true, Ordering::Relaxed);
        self.ticket.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_key_replacement_retires_the_prior_generation() {
        let pool = BackgroundJobs::new(1, 4);
        let (started, waiting) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let first = AsyncSlot::new(
            "key",
            Task::start_unbounded(&pool, move |_| {
                started.send(()).unwrap();
                blocked.recv().unwrap();
                1
            }),
        );
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        let token = first.task.token.clone();
        let second = AsyncSlot::new("key", Task::start_unbounded(&pool, |_| 2));
        assert_ne!(first.generation(), second.generation());
        let mut slot = Some(first);
        assert!(AsyncSlot::take_ready(&mut slot).is_none());
        slot = Some(second);
        assert!(token.load(Ordering::Relaxed));
        release.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some((key, result)) = AsyncSlot::take_ready(&mut slot) {
                assert_eq!((key, result), ("key", Ok(2)));
                break;
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        assert!(slot.is_none());
    }

    #[test]
    fn dropping_write_delivery_cannot_revoke_an_admitted_operation() {
        let pool = BackgroundJobs::new(1, 2);
        let (started, waiting) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let (written, committed) = mpsc::channel();
        let first = AcceptedWrite::start(&pool, move || {
            started.send(()).unwrap();
            blocked.recv().unwrap();
        });
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        drop(AcceptedWrite::start(&pool, move || {
            written.send(42).unwrap()
        }));
        release.send(()).unwrap();
        assert_eq!(committed.recv_timeout(Duration::from_secs(3)).unwrap(), 42);
        assert_eq!(first.poll(), Some(Ok(())));
    }

    #[test]
    fn response_deadline_cancels_waiting_without_waiting_for_blocked_work() {
        let pool = BackgroundJobs::new(1, 2);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (finished_tx, finished_rx) = mpsc::channel();
        let task = Task::start(&pool, Duration::from_secs(30), move |_| {
            started_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            finished_tx.send(()).unwrap();
            42
        })
        .with_response_deadline(Duration::ZERO);
        started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        let started = Instant::now();
        assert!(matches!(task.poll(), Some(Err(JobError::TimedOut))));
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(task.token.load(Ordering::Relaxed));
        assert!(matches!(
            finished_rx.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        release_tx.send(()).unwrap();
        finished_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(
            matches!(task.poll(), Some(Err(JobError::TimedOut))),
            "late completion must remain rejected"
        );
    }

    #[test]
    fn polling_without_response_deadline_preserves_existing_completion_behavior() {
        let (sender, receiver) = mpsc::channel();
        assert!(poll(&receiver, None).is_none());
        sender.send(Ok(42)).unwrap();
        assert!(matches!(poll(&receiver, None), Some(Ok(42))));
        sender.send(Ok(99)).unwrap();
        assert!(matches!(
            poll(&receiver, Some(Instant::now())),
            Some(Err(JobError::TimedOut))
        ));
    }

    #[test]
    fn overflowing_response_deadline_preserves_completion() {
        let pool = BackgroundJobs::new(1, 2);
        let task = Task::start(&pool, Duration::MAX, |_| 42).with_response_deadline(Duration::MAX);
        assert!(task.response_deadline.is_none());
        assert_eq!(
            task.receiver
                .recv_timeout(Duration::from_secs(3))
                .unwrap()
                .unwrap(),
            42
        );
    }

    #[test]
    fn unbounded_task_has_no_response_deadline_and_completes() {
        let pool = BackgroundJobs::new(1, 2);
        let task = Task::start_unbounded(&pool, |_| 42);
        assert!(task.response_deadline.is_none());
        let started = Instant::now();
        loop {
            if let Some(result) = task.poll() {
                assert_eq!(result.unwrap(), 42);
                break;
            }
            assert!(started.elapsed() < Duration::from_secs(3));
            std::thread::yield_now();
        }
    }
}
