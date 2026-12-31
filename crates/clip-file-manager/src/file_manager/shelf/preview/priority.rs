//! Keep a row's continuation with its cancellation owner while other rows
//! request their first picture. No worker waits for another pass or a paint.
use super::{BackgroundJobs, Data, Delivery, PREVIEW_WORKERS, Pending, Previews, VISIBLE_BURST};
use std::{
    ptr,
    sync::{LazyLock, atomic::AtomicBool},
    time::Duration,
};

/// Bound memory-heavy sensor development independently of embedded previews,
/// full viewers and the four workers serving unrelated gallery rows.
pub(super) fn sensor() -> &'static BackgroundJobs {
    static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(1, VISIBLE_BURST));
    &JOBS
}

pub(super) fn colors() -> &'static BackgroundJobs {
    static COLORS: LazyLock<BackgroundJobs> = LazyLock::new(|| {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        BackgroundJobs::new((cores / 2).clamp(1, VISIBLE_BURST / 2), VISIBLE_BURST)
    });
    &COLORS
}

/// One paint's bounded nominations for a shared set of worker slots.
/// First views take precedence over additional cells and quality upgrades.
/// Display order breaks ties. Draining discards unused nominations so the
/// next paint can reflect scrolling, a new revision, or different geometry.
pub(in crate::file_manager) struct FrameQueue<T, const SLOTS: usize> {
    first: Vec<T>,
    details: Vec<T>,
}

impl<T, const SLOTS: usize> Default for FrameQueue<T, SLOTS> {
    fn default() -> Self {
        Self {
            first: Vec::new(),
            details: Vec::new(),
        }
    }
}

impl<T, const SLOTS: usize> FrameQueue<T, SLOTS> {
    pub fn offer(&mut self, first: bool, job: impl FnOnce() -> T) {
        let candidates = if first {
            &mut self.first
        } else {
            &mut self.details
        };
        if candidates.len() < SLOTS {
            candidates.push(job());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.first.is_empty() && self.details.is_empty()
    }

    pub fn drain_free(&mut self, busy: usize) -> impl Iterator<Item = T> {
        self.first
            .drain(..)
            .chain(self.details.drain(..))
            .take(SLOTS.saturating_sub(busy))
    }
}

/// Libraries share the ordinary preview workers. Give each strip its
/// first visible swatch before filling in the rest of any one library.
pub(in crate::file_manager) type StripCells =
    FrameQueue<(uuid::Uuid, super::Source), PREVIEW_WORKERS>;

impl StripCells {
    pub fn submit(
        &mut self,
        cache: &mut Previews,
        visible: &std::collections::BTreeSet<uuid::Uuid>,
    ) {
        for (id, source) in self.drain_free(cache.pending.len()) {
            if visible.contains(&id) {
                cache.request(id, source);
            }
        }
    }
}

type Load = Box<dyn FnOnce(&AtomicBool) -> Data + Send>;

pub(super) struct NextPass {
    executor: &'static BackgroundJobs,
    slots: usize,
    budget: Duration,
    load: Load,
}

impl NextPass {
    pub(super) fn new(
        executor: &'static BackgroundJobs,
        slots: usize,
        budget: Duration,
        load: impl FnOnce(&AtomicBool) -> Data + Send + 'static,
    ) -> Self {
        Self {
            executor,
            slots,
            budget,
            load: Box::new(load),
        }
    }
}

impl Pending {
    fn resume(&mut self) {
        if self.expired() {
            return;
        }
        let Delivery::Waiting(next) = &mut self.receiver else {
            return;
        };
        let Some(NextPass {
            executor,
            budget,
            load,
            ..
        }) = next.take()
        else {
            return;
        };
        let token = self.cancelled.clone();
        let (ticket, receiver) = executor.submit(budget, move || load(&token));
        self.executor = executor;
        self.ticket = Some(ticket);
        self.receiver = Delivery::Final(receiver);
    }
}

impl Previews {
    fn on(&self, executor: &BackgroundJobs) -> impl Iterator<Item = &Pending> {
        self.pending
            .values()
            .filter(move |p| ptr::eq(executor, p.executor))
    }

    pub(in crate::file_manager) fn pending_on(&self, executor: &BackgroundJobs) -> usize {
        self.on(executor)
            .filter(|p| !matches!(p.receiver, Delivery::Waiting(_)))
            .count()
    }

    pub(super) fn admit(&self, executor: &BackgroundJobs, limit: usize, upgrade: bool) -> bool {
        // Park no more than one extra burst of handoffs per pool. The
        // existing limit still covers every submitted or running job.
        let mut submitted = 0;
        let mut total = 0;
        for p in self.on(executor) {
            total += 1;
            submitted += usize::from(!matches!(p.receiver, Delivery::Waiting(_)));
        }
        let extra = if upgrade { 0 } else { VISIBLE_BURST };
        submitted < limit && total < limit + extra
    }

    pub(super) fn resume_visible(&mut self) {
        let mut waiting = Vec::new();
        for (&id, pending) in &self.pending {
            if let Delivery::Waiting(Some(next)) = &pending.receiver {
                waiting.push((
                    self.ready.contains_key(&id),
                    pending
                        .ticket
                        .as_ref()
                        .map_or(u64::MAX, super::JobTicket::revision),
                    id,
                    next.executor,
                    next.slots,
                ));
            }
        }
        waiting.sort_unstable_by_key(|&(shown, order, ..)| (shown, order));
        for (shown, _, id, executor, mut slots) in waiting {
            if shown && self.first_pages > 0 && ptr::eq(executor, super::gallery_preview_jobs()) {
                slots = slots.saturating_sub(self.first_pages);
            }
            if self.pending_on(executor) < slots
                && let Some(pending) = self.pending.get_mut(&id)
            {
                pending.resume();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Icon, Ready};
    use super::*;
    use std::sync::{Arc, atomic::Ordering, mpsc};
    use uuid::Uuid;

    static READERS: LazyLock<BackgroundJobs> =
        LazyLock::new(|| BackgroundJobs::new(1, VISIBLE_BURST * 8));

    fn park(cache: &mut Previews, id: Uuid, shown: bool, next: &'static BackgroundJobs) {
        let (ticket, _) = READERS.submit(Duration::from_secs(5), || ());
        let slots = if ptr::eq(next, &*READERS) {
            PREVIEW_WORKERS
        } else {
            VISIBLE_BURST
        };
        let work = NextPass::new(next, slots, Duration::from_secs(5), |_| {
            Data::new("finished".into(), String::new(), Icon::Text)
        });
        let (_, progress) = mpsc::channel();
        cache.pending.insert(
            id,
            Pending {
                response_deadline: None,
                ticket: Some(ticket),
                receiver: Delivery::Waiting(Some(work)),
                progress: Some(progress),
                cancelled: Arc::default(),
                executor: &READERS,
            },
        );
        if shown {
            cache.ready.insert(
                id,
                Ready::new(Data::new("first".into(), String::new(), Icon::Text)),
            );
        }
    }

    #[test]
    fn frame_queue_is_bounded_and_never_replays_stale_work() {
        let mut jobs = FrameQueue::<_, 3>::default();
        for i in 0..3 {
            jobs.offer(false, || i);
        }
        jobs.offer(false, || {
            panic!("a full queue should not build another job")
        });
        jobs.offer(true, || 9);
        assert_eq!(jobs.drain_free(1).collect::<Vec<_>>(), [9, 0]);
        assert!(jobs.is_empty());
        jobs.offer(true, || 2);
        assert_eq!(jobs.drain_free(4).count(), 0);
        assert!(jobs.is_empty());
    }

    #[test]
    fn strip_cells_keep_one_per_row_ahead_of_extras_and_drop_hidden_work() {
        let ids = (1..=6).map(Uuid::from_u128).collect::<Vec<_>>();
        let mut requests = StripCells::default();
        let mut cache = Previews::default();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.mtl");
        std::fs::write(&path, b"newmtl amber\nKd 0.8 0.4 0.2\n").unwrap();
        let cell = |i: usize| {
            (
                ids[i],
                super::super::Source::Material(
                    crate::file_manager::material_strip::Request::Library(path.clone()),
                ),
            )
        };
        for i in 0..4 {
            requests.offer(i == 0, || cell(i));
        }
        requests.offer(true, || cell(4));
        requests.offer(true, || cell(5));
        requests.submit(&mut cache, &ids.iter().copied().collect());
        assert_eq!(cache.pending.len(), PREVIEW_WORKERS);
        assert!(cache.is_pending(ids[0]) && cache.is_pending(ids[1]));
        assert!(cache.is_pending(ids[4]) && cache.is_pending(ids[5]));
        assert!(!cache.is_pending(ids[2]));
        cache.clear();
        requests.offer(true, || cell(3));
        requests.submit(&mut cache, &Default::default());
        assert!(!cache.has_pending() && requests.is_empty());
    }

    #[test]
    fn blank_rows_then_oldest_visible_details_get_the_spare_workers() {
        let mut cache = Previews::default();
        // Ticket order intentionally differs from the UUID map's traversal.
        let ids = (1..=VISIBLE_BURST)
            .rev()
            .map(|i| Uuid::from_u128(i as u128))
            .collect::<Vec<_>>();
        for &id in &ids {
            park(&mut cache, id, true, &READERS);
        }
        cache.ready.remove(ids.last().unwrap());
        let cancel = cache.pending[&ids[0]].cancelled.clone();
        cache.retain_with_ready(&ids[1..].iter().copied().collect(), |_| true);
        assert!(cancel.load(Ordering::Acquire));
        assert!(cache.get(ids[0]).is_none());
        assert_eq!(cache.pending_on(&READERS), PREVIEW_WORKERS);
        assert!(cache.admit(&READERS, VISIBLE_BURST, false));
        for (i, id) in ids.iter().enumerate().skip(1) {
            let admitted = matches!(cache.pending[id].receiver, Delivery::Final(_));
            assert_eq!(admitted, i < PREVIEW_WORKERS || i == ids.len() - 1);
        }
        cache.invalidate(ids[1]);
        cache.resume_visible();
        assert!(matches!(
            cache.pending[&ids[PREVIEW_WORKERS]].receiver,
            Delivery::Final(_)
        ));
    }

    #[test]
    fn gallery_upgrades_wait_for_first_requests_and_retire_before_submission() {
        let mut cache = Previews::default();
        let ids = (1..=2 * PREVIEW_WORKERS)
            .map(|i| Uuid::from_u128(i as u128))
            .collect::<Vec<_>>();
        let source = || super::super::Source::Gallery {
            path: "unavailable.jpg".into(),
            revision: 0,
            edge: 128,
            orientation: None,
            animate: false,
        };
        let (old, new) = ids.split_at(PREVIEW_WORKERS);
        for &id in old {
            cache.ready.insert(
                id,
                Ready::new(Data::new("old".into(), String::new(), Icon::Text)),
            );
            assert!(cache.refresh(id, source()));
            assert!(cache.pending[&id].ticket.is_none());
        }
        for &id in new {
            assert!(cache.refresh(id, source()));
            assert!(cache.pending[&id].ticket.is_some());
        }
        let mut visible = ids.iter().copied().collect();
        cache.retain(&visible);
        assert!(old.iter().all(|id| cache.pending[id].ticket.is_none()));

        let cancelled = cache.pending[&old[0]].cancelled.clone();
        visible.remove(&old[0]);
        visible.remove(&new[0]);
        cache.retain(&visible);
        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(
            old[1..]
                .iter()
                .filter(|id| cache.pending[id].ticket.is_some())
                .count(),
            1
        );
        assert!(cache.get(old[1]).is_some());
    }

    #[test]
    fn parking_is_bounded_and_highlighting_releases_its_read_slot() {
        let mut cache = Previews::default();
        for i in 0..(2 * VISIBLE_BURST) {
            assert!(cache.admit(&READERS, VISIBLE_BURST, false));
            park(&mut cache, Uuid::from_u128(i as u128), true, colors());
        }
        assert!(!cache.admit(&READERS, VISIBLE_BURST, false));
        cache.resume_visible();
        assert_eq!(cache.pending_on(&READERS), 0);
        assert_eq!(cache.pending_on(colors()), VISIBLE_BURST);
        assert!(cache.admit(&READERS, VISIBLE_BURST, false));
        cache.clear();
        assert!(!cache.has_pending());
    }
}
