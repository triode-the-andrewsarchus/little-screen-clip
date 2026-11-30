use little_clip_core::jobs::{JobError, task::Task};
use std::{sync::atomic::Ordering, task::Poll, time::Duration};

pub(in crate::file_manager) type RasterTask<K, T> = Option<(K, Task<Result<T, String>>)>;

pub(in crate::file_manager) const REPAINT_INTERVAL: Duration = Duration::from_millis(20);

/// Polls one cancellable raster request. Cancelled or obsolete jobs cannot publish.
pub(in crate::file_manager) fn poll_current<K: PartialEq, T: Send + 'static>(
    ctx: &egui::Context,
    pending: &mut RasterTask<K, T>,
    wanted: &K,
) -> Poll<Option<Result<T, String>>> {
    poll_matching(ctx, pending, |key| key == wanted)
}

pub(super) fn poll_matching<K, T: Send + 'static>(
    ctx: &egui::Context,
    pending: &mut RasterTask<K, T>,
    matches: impl FnOnce(&K) -> bool,
) -> Poll<Option<Result<T, String>>> {
    let Some((key, task)) = pending else {
        return Poll::Ready(None);
    };
    let current = matches(key) && !task.token.load(Ordering::Relaxed);
    if !current {
        task.token.store(true, Ordering::Relaxed);
    }
    let Some(result) = task.poll() else {
        ctx.request_repaint_after(REPAINT_INTERVAL);
        return Poll::Pending;
    };
    *pending = None;
    if !current {
        return Poll::Ready(None);
    }
    if matches!(result, Err(JobError::QueueFull)) {
        ctx.request_repaint_after(Duration::from_millis(50));
        return Poll::Pending;
    }
    Poll::Ready(Some(
        result.map_err(|error| error.to_string()).and_then(|r| r),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::BackgroundJobs;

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
}
