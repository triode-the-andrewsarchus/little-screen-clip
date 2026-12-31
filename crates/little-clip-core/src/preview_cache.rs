//! Process-local, worker-only reuse for revision-checked, regenerable previews.
//! Keep the pinned read, source-context checks and UI request generation at
//! the caller. The key deliberately holds no descriptor or workspace lease.
use crate::file_source::FileSource;
use parking_lot::Mutex;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const MAX_ENTRIES: usize = 128;
type Slot<T> = Arc<Mutex<Option<Arc<T>>>>;

pub(crate) fn check_cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    Ok(())
}

#[derive(Eq, PartialEq)]
enum Input {
    File(PathBuf, Vec<u8>),
    Drawing([u8; 32]),
}

impl Input {
    fn file(source: &FileSource) -> Self {
        Self::File(source.path().to_owned(), source.revision_key())
    }

    fn drawing(bytes: &[u8]) -> Self {
        use sha2::{Digest, Sha256};
        Self::Drawing(Sha256::digest(bytes).into())
    }
}

struct Entry<K, T> {
    input: Input,
    variant: K,
    slot: Slot<T>,
    bytes: usize,
}

/// Different renderers own separate byte budgets. Only workers requesting the
/// same revision and variant can wait for one another during expensive work.
pub struct Cache<K, T> {
    budget: usize,
    entries: Mutex<VecDeque<Entry<K, T>>>,
}

impl<K: Eq, T> Cache<K, T> {
    /// Creates an empty cache with a byte budget and an independent entry cap.
    pub const fn new(budget: usize) -> Self {
        Self {
            budget,
            entries: Mutex::new(VecDeque::new()),
        }
    }

    fn take(
        entries: &mut VecDeque<Entry<K, T>>,
        input: &Input,
        variant: &K,
    ) -> Option<Entry<K, T>> {
        let index = entries
            .iter()
            .position(|entry| &entry.input == input && &entry.variant == variant)?;
        entries.remove(index)
    }

    fn ready(&self, input: Input, variant: K) -> Option<Arc<T>> {
        let slot = {
            let mut entries = self.entries.lock();
            let entry = Self::take(&mut entries, &input, &variant)?;
            let slot = entry.slot.clone();
            entries.push_back(entry);
            slot
        };
        slot.try_lock()?.clone()
    }

    fn touch(&self, input: Input, variant: K) -> Slot<T> {
        let mut entries = self.entries.lock();
        let entry = Self::take(&mut entries, &input, &variant).unwrap_or_else(|| Entry {
            input,
            variant,
            slot: Arc::default(),
            bytes: 0,
        });
        let slot = entry.slot.clone();
        entries.push_back(entry);
        if entries.len() > MAX_ENTRIES {
            entries.pop_front();
        }
        slot
    }

    fn charge(&self, slot: &Slot<T>, bytes: usize) {
        let mut entries = self.entries.lock();
        let Some(entry) = entries.iter_mut().find(|e| Arc::ptr_eq(slot, &e.slot)) else {
            return; // Evicted while decoding.
        };
        entry.bytes = bytes;
        let mut total: usize = entries.iter().map(|e| e.bytes).sum();
        while total > self.budget
            && let Some(old) = entries.pop_front()
        {
            total -= old.bytes;
        }
    }

    /// Returns a shared result for this revision, generating it on a miss.
    ///
    /// Call from a worker with permission to read the pinned input. Include all
    /// rendering parameters in `variant` and the cost of nested allocations in
    /// the byte count returned by `build`. Do not recursively request the same
    /// key. Changing companions require a separate revision or a cache bypass.
    ///
    /// # Errors
    /// Returns source changes, cancellation or generation errors without caching them.
    pub fn load(
        &self,
        source: &FileSource,
        variant: K,
        cancel: &AtomicBool,
        build: impl FnOnce() -> Result<(T, usize), String>,
    ) -> Result<Arc<T>, String> {
        self.load_checked(source, variant, cancel, |_| true, build)
    }

    /// For readers that discover local dependencies only during rendering.
    /// Recheck the exact observations before publication and on every reuse.
    /// As with [`Self::load`], acquire access to the input before calling.
    ///
    /// # Errors
    /// Returns errors from generation, cancellation and source checks. A
    /// newly generated result with stale dependencies is never cached.
    pub fn load_checked(
        &self,
        source: &FileSource,
        variant: K,
        cancel: &AtomicBool,
        current: impl Fn(&T) -> bool,
        build: impl FnOnce() -> Result<(T, usize), String>,
    ) -> Result<Arc<T>, String> {
        let input = Input::file(source);
        self.resolve(input, variant, cancel, || source.check(), current, build)
    }

    /// Try an already finished, self-contained file preview without waiting
    /// for an in-flight decoder. Use only for entries built by [`Self::load`],
    /// after opening the guarded input. A miss does not allocate a slot.
    pub fn loaded(&self, source: &FileSource, variant: K) -> Option<Arc<T>> {
        let ready = self.ready(Input::file(source), variant)?;
        source.check().ok()?;
        Some(ready)
    }

    /// Like [`Self::loaded`] for a fully materialized [`Self::render`] input.
    pub fn rendered(&self, drawing: &[u8], variant: K) -> Option<Arc<T>> {
        self.ready(Input::drawing(drawing), variant)
    }

    /// Shares the raster of a fully materialized drawing. Generate the drawing
    /// after guarded input reads, embedding every resource. Rendering must be
    /// a pure function of these bytes and the variant (e.g. display scale).
    /// No source files, external references or input handles are retained.
    ///
    /// # Errors
    /// Propagates cancellation or rendering failure without caching it.
    pub fn render(
        &self,
        drawing: &[u8],
        variant: K,
        cancel: &AtomicBool,
        build: impl FnOnce() -> Result<(T, usize), String>,
    ) -> Result<Arc<T>, String> {
        self.render_input(drawing, variant, cancel, |_| build())
    }

    /// Consume a self-contained input on a miss. An isolated converter can
    /// move even a large buffer straight into its command without duplicating it.
    pub(crate) fn render_input<B: AsRef<[u8]>>(
        &self,
        drawing: B,
        variant: K,
        cancel: &AtomicBool,
        build: impl FnOnce(B) -> Result<(T, usize), String>,
    ) -> Result<Arc<T>, String> {
        check_cancelled(cancel)?;
        let input = Input::drawing(drawing.as_ref());
        self.resolve(
            input,
            variant,
            cancel,
            || Ok(()),
            |_| true,
            || build(drawing),
        )
    }

    fn resolve(
        &self,
        input: Input,
        variant: K,
        cancel: &AtomicBool,
        check: impl Fn() -> Result<(), String>,
        current: impl Fn(&T) -> bool,
        build: impl FnOnce() -> Result<(T, usize), String>,
    ) -> Result<Arc<T>, String> {
        check_cancelled(cancel)?;
        let slot = self.touch(input, variant);
        // Wake as soon as the current builder publishes. The timeout only
        // bounds how long a cancelled waiter can stay behind a slow reader.
        let mut value = loop {
            if let Some(guard) = slot.try_lock_for(Duration::from_millis(4)) {
                break guard;
            }
            check_cancelled(cancel)?;
        };
        check_cancelled(cancel)?;
        check()?;
        if let Some(hit) = value.as_ref()
            && current(hit)
        {
            return Ok(hit.clone());
        }
        let (result, bytes) = build()?;
        if !current(&result) {
            return Err("Preview resource changed during rendering".into());
        }
        check()?;
        check_cancelled(cancel)?;
        let result = Arc::new(result);
        if bytes <= self.budget {
            self.charge(&slot, bytes);
            *value = Some(result.clone());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn file_source(bytes: &[u8]) -> (tempfile::NamedTempFile, FileSource) {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), bytes).unwrap();
        let source = FileSource::capture(file.path()).unwrap();
        (file, source)
    }

    #[test]
    fn owned_drawings_share_only_successful_materialized_outputs() {
        let cache = Cache::new(100);
        let cancel = AtomicBool::new(false);
        let bytes = b"shape".to_vec();
        let original = bytes.as_ptr();
        let value = cache
            .render_input(bytes, "step", &cancel, |input| {
                assert_eq!(input.as_ptr(), original);
                Ok((input.len(), 8))
            })
            .unwrap();
        let hit = cache
            .render_input(b"shape", "step", &cancel, |_| unreachable!())
            .unwrap();
        assert!(Arc::ptr_eq(&hit, &value));
        assert!(
            cache
                .render_input(b"new", "step", &cancel, |_| Err("invalid".into()))
                .is_err()
        );
        assert_eq!(
            *cache
                .render_input(b"new", "step", &cancel, |input| Ok((input.len(), 8)))
                .unwrap(),
            3
        );
    }

    #[test]
    fn rendered_pixels_require_identical_drawing_and_scale() {
        let cache = Cache::new(10);
        let cancel = AtomicBool::new(false);
        let get = |drawing: &[u8], scale, value| {
            cache
                .render(drawing, scale, &cancel, || Ok((value, 4)))
                .unwrap()
        };
        let original = get(b"ink", 1, 4);
        assert!(Arc::ptr_eq(&original, &get(b"ink", 1, 5)));
        assert_eq!(*get(b"ink", 2, 6), 6);
        assert_eq!(*get(b"sky", 1, 7), 7);
        assert_eq!(*get(b"ink", 1, 8), 8);
        cancel.store(true, Ordering::Relaxed);
        assert!(cache.render(b"ink", 1, &cancel, || unreachable!()).is_err());
    }

    #[test]
    fn changing_resources_invalidate_hits_and_reject_stale_builds() {
        let (_file, source) = file_source(b"");
        let cache = Cache::new(10);
        let cancel = AtomicBool::new(false);
        let get = |wanted, built| {
            cache.load_checked(&source, (), &cancel, |v| *v == wanted, || Ok((built, 8)))
        };
        assert_eq!(*get(1, 1).unwrap(), 1);
        assert_eq!(*get(1, 2).unwrap(), 1);
        assert!(get(2, 1).is_err());
        assert_eq!(*get(2, 2).unwrap(), 2);
        assert_eq!(*get(2, 3).unwrap(), 2);
    }

    #[test]
    fn variants_expire_by_bytes_and_revision_even_when_size_is_unchanged() {
        let (file, source) = file_source(b"old");
        let cache = Cache::new(10);
        let cancel = AtomicBool::new(false);
        let get = |key, value| {
            *cache
                .load(&source, key, &cancel, || Ok((value, 5)))
                .unwrap()
        };
        assert_eq!(get(0, 10), 10);
        assert_eq!(get(1, 11), 11);
        assert_eq!(cache.loaded(&source, 0).as_deref(), Some(&10));
        assert_eq!(get(0, 20), 10);
        assert_eq!(get(2, 12), 12);
        assert_eq!(get(1, 21), 21);
        let replacement = tempfile::NamedTempFile::new_in(file.path().parent().unwrap()).unwrap();
        std::fs::write(replacement.path(), b"new").unwrap();
        replacement.persist(file.path()).unwrap();
        assert!(cache.loaded(&source, 2).is_none());
        assert!(cache.load(&source, 1, &cancel, || unreachable!()).is_err());
        let current = FileSource::capture(file.path()).unwrap();
        assert_eq!(
            *cache.load(&current, 1, &cancel, || Ok((31, 5))).unwrap(),
            31
        );
    }

    #[test]
    fn cancelled_failed_oversized_and_changed_results_never_poison_retries() {
        let (file, source) = file_source(b"");
        let cache = Cache::new(10);
        let cancel = AtomicBool::new(false);
        let get = |value, bytes| cache.load(&source, (), &cancel, || Ok((value, bytes)));
        assert!(
            cache
                .load(&source, (), &cancel, || Err("timeout".into()))
                .is_err()
        );
        assert_eq!(*get(1, 11).unwrap(), 1);
        assert!(
            cache
                .load(&source, (), &cancel, || {
                    cancel.store(true, Ordering::Relaxed);
                    Ok((2, 1))
                })
                .is_err()
        );
        cancel.store(false, Ordering::Relaxed);
        assert!(
            cache
                .load(&source, (), &cancel, || {
                    std::fs::write(file.path(), b"changed").unwrap();
                    Ok((3, 1))
                })
                .is_err()
        );
    }

    #[test]
    fn ready_lookup_never_joins_an_active_build_or_allocates_a_missing_slot() {
        let cache = Cache::new(8);
        let stop = AtomicBool::new(false);
        assert!(cache.rendered(b"absent", 1).is_none());
        assert!(cache.entries.lock().is_empty());
        let ready = cache
            .render(b"A", 1, &stop, || {
                assert!(cache.rendered(b"A", 1).is_none());
                Ok((42, 4))
            })
            .unwrap();
        assert!(cache.rendered(b"A", 2).is_none());
        assert!(cache.rendered(b"B", 1).is_none());
        assert!(Arc::ptr_eq(&cache.rendered(b"A", 1).unwrap(), &ready));
    }

    #[test]
    fn cancelled_waiter_can_retire_while_the_builder_is_still_active() {
        let cache = Cache::<(), u8>::new(1);
        let cancel = AtomicBool::new(false);
        let input = Input::Drawing([7; 32]);
        let active = cache.touch(Input::Drawing([7; 32]), ());
        let held = active.lock();
        std::thread::scope(|scope| {
            let (send, receive) = std::sync::mpsc::channel();
            let (cache, cancel) = (&cache, &cancel);
            scope.spawn(move || {
                let result =
                    cache.resolve(input, (), cancel, || Ok(()), |_| true, || unreachable!());
                send.send(result).unwrap();
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while Arc::strong_count(&active) < 3 && std::time::Instant::now() < deadline {
                std::thread::yield_now();
            }
            cancel.store(true, Ordering::Relaxed);
            let response = receive.recv_timeout(Duration::from_secs(2));
            drop(held);
            assert_eq!(response.unwrap().unwrap_err(), "Preview cancelled");
        });
    }

    #[test]
    fn simultaneous_requests_share_work_and_never_serialize_unrelated_variants() {
        let (_file, source) = file_source(b"");
        let cache = Cache::new(100);
        let cancel = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        let (cache, source, cancel, calls) = (&cache, &source, &cancel, &calls);
        std::thread::scope(|scope| {
            let (start, started) = std::sync::mpsc::channel();
            let (finish, done) = std::sync::mpsc::channel();
            let a = scope.spawn(move || {
                cache.load(source, 0, cancel, || {
                    calls.fetch_add(1, Ordering::Relaxed);
                    start.send(()).unwrap();
                    done.recv_timeout(Duration::from_secs(3)).unwrap();
                    Ok((12, 5))
                })
            });
            started.recv().unwrap();
            let b = scope.spawn(move || {
                cache.load(source, 0, cancel, || {
                    calls.fetch_add(1, Ordering::Relaxed);
                    Ok((13, 5))
                })
            });
            assert_eq!(*cache.load(source, 1, cancel, || Ok((20, 5))).unwrap(), 20);
            finish.send(()).unwrap();
            assert!(Arc::ptr_eq(
                &a.join().unwrap().unwrap(),
                &b.join().unwrap().unwrap()
            ));
        });
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}
