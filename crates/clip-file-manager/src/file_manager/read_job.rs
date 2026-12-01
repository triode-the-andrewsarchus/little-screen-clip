//! Cooperative read delivery for engineering viewers.

use super::preview_job::Task;
use egui::Context;
use little_clip_core::{BackgroundJobs, JobError};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    task::Poll,
    time::Duration,
};

pub(in crate::file_manager) type Job<T> = Task<Result<T, String>>;
pub(in crate::file_manager) type KeyedJob<K, T> = Option<(K, Job<T>)>;
type Completion<T> = Result<Result<T, String>, JobError>;
pub(in crate::file_manager) const QUERY_REPAINT: Duration = Duration::from_millis(24);
pub(in crate::file_manager) const RASTER_REPAINT: Duration = Duration::from_millis(20);
const QUEUE_REPAINT: Duration = Duration::from_millis(50);

pub(in crate::file_manager) fn start<T: Send + 'static>(
    jobs: &BackgroundJobs,
    ctx: &Context,
    timeout: Duration,
    work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
) -> Job<T> {
    let ctx = ctx.clone();
    Task::start(jobs, timeout, move |cancel| {
        let result = work(cancel);
        ctx.request_repaint();
        result
    })
}

pub(in crate::file_manager) fn poll<T: Send + 'static>(
    job: &mut Option<Job<T>>,
) -> Option<Result<T, String>> {
    let result = job.as_ref()?.poll()?;
    *job = None;
    Some(flatten(result))
}

pub(in crate::file_manager) fn poll_waiting<T: Send + 'static>(
    ctx: &Context,
    job: &mut Option<Job<T>>,
    interval: Duration,
) -> Option<Result<T, String>> {
    let result = poll(job);
    if job.is_some() {
        ctx.request_repaint_after(interval);
    }
    result
}

pub(in crate::file_manager) fn keyed_poll<K, T: Send + 'static>(
    job: &mut KeyedJob<K, T>,
) -> Option<(K, Result<T, String>)> {
    take_result(job).map(|(key, result)| (key, flatten(result)))
}

/// Leave a rejected query eligible for admission on the next update.
pub(in crate::file_manager) fn poll_query<K, T: Send + 'static>(
    job: &mut KeyedJob<K, T>,
) -> Option<(K, Result<T, String>)> {
    let (key, result) = take_result(job)?;
    if matches!(result, Err(JobError::QueueFull)) {
        return None;
    }
    Some((key, flatten(result)))
}

pub(in crate::file_manager) fn cancel_unless<K: PartialEq, T>(
    job: &mut KeyedJob<K, T>,
    wanted: Option<&K>,
) {
    job.take_if(|(key, _)| Some(&*key) != wanted);
}

pub(in crate::file_manager) fn poll_current<K: PartialEq, T: Send + 'static>(
    ctx: &Context,
    job: &mut KeyedJob<K, T>,
    wanted: &K,
) -> Poll<Option<Result<T, String>>> {
    poll_matching(ctx, job, |key| key == wanted)
}

/// Retire an obsolete raster before admitting its replacement.
pub(in crate::file_manager) fn poll_matching<K, T: Send + 'static>(
    ctx: &Context,
    job: &mut KeyedJob<K, T>,
    matches: impl FnOnce(&K) -> bool,
) -> Poll<Option<Result<T, String>>> {
    let Some((key, task)) = job else {
        return Poll::Ready(None);
    };
    let current = matches(key) && !task.token.load(Ordering::Relaxed);
    if !current {
        task.token.store(true, Ordering::Relaxed);
    }
    let Some((_, result)) = take_result(job) else {
        ctx.request_repaint_after(RASTER_REPAINT);
        return Poll::Pending;
    };
    if !current {
        return Poll::Ready(None);
    }
    if matches!(result, Err(JobError::QueueFull)) {
        ctx.request_repaint_after(QUEUE_REPAINT);
        return Poll::Pending;
    }
    Poll::Ready(Some(flatten(result)))
}

fn take_result<K, T: Send + 'static>(job: &mut KeyedJob<K, T>) -> Option<(K, Completion<T>)> {
    let result = job.as_ref()?.1.poll()?;
    let (key, _) = job.take()?;
    Some((key, result))
}

fn flatten<T>(result: Completion<T>) -> Result<T, String> {
    result.map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn current_timeout_is_delivered_even_when_polling_cancels_the_job() {
        let ctx = egui::Context::default();
        let pool = BackgroundJobs::new(1, 1);
        let task = Task::start_unbounded(&pool, |_| Ok(())).with_response_deadline(Duration::ZERO);
        let mut pending = Some((0, task));
        let result = poll_current(&ctx, &mut pending, &0);
        assert!(
            matches!(result, Poll::Ready(Some(Err(message))) if message == JobError::TimedOut.to_string())
        );
        assert!(pending.is_none());
    }

    #[test]
    fn replacing_a_query_cancels_only_the_superseded_request() {
        let pool = BackgroundJobs::new(1, 1);
        let task = Task::start_unbounded(&pool, |_| Ok(()));
        let token = task.token.clone();
        let mut pending = Some((5, task));

        cancel_unless(&mut pending, Some(&5));
        assert!(pending.is_some());
        assert!(!token.load(Ordering::Relaxed));

        cancel_unless(&mut pending, Some(&6));
        assert!(pending.is_none());
        assert!(token.load(Ordering::Relaxed));
    }

    #[test]
    fn saturated_query_releases_rejected_request_for_retry() {
        let pool = BackgroundJobs::new(1, 1);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let _running = Task::start_unbounded(&pool, move |_| {
            started_tx.send(()).unwrap();
            let _ = release_rx.recv_timeout(Duration::from_secs(5));
        });
        started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let _queued = Task::start_unbounded(&pool, |_| {});

        let mut query = Some((12, Task::start_unbounded(&pool, |_| Ok(42))));
        assert_eq!(poll_query(&mut query), None);
        assert!(query.is_none());

        let mut ordinary_read = Some((12, Task::start_unbounded(&pool, |_| Ok(42))));
        assert_eq!(
            keyed_poll(&mut ordinary_read),
            Some((12, Err(JobError::QueueFull.to_string())))
        );
        release_tx.send(()).unwrap();
    }
}
