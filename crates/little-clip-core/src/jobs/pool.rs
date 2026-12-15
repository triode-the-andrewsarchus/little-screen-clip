//! Bounded admission per workload, with a shared set of physical workers.
//! A queued job for a saturated workload never occupies a worker.
use super::Job;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Condvar, LazyLock, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Worker classes for jobs that can safely share physical execution capacity.
#[derive(Clone, Copy)]
pub enum Pool {
    /// Short reads and metadata lookups.
    Io,
    /// Interactive analysis and indexing.
    Compute,
    /// Raster and geometry preparation.
    Render,
    /// Long-running subprocesses and external services.
    External,
    /// Background installation and persistence.
    Storage,
}

impl Pool {
    fn workers(self) -> &'static Queue {
        static IO: LazyLock<Arc<Queue>> = LazyLock::new(|| Queue::start("clip-io", 4));
        static COMPUTE: LazyLock<Arc<Queue>> = LazyLock::new(|| Queue::start("clip-compute", 4));
        static RENDER: LazyLock<Arc<Queue>> = LazyLock::new(|| Queue::start("clip-render", 4));
        static EXTERNAL: LazyLock<Arc<Queue>> = LazyLock::new(|| Queue::start("clip-external", 4));
        static STORAGE: LazyLock<Arc<Queue>> = LazyLock::new(|| Queue::start("clip-storage", 2));
        match self {
            Self::Io => &IO,
            Self::Compute => &COMPUTE,
            Self::Render => &RENDER,
            Self::External => &EXTERNAL,
            Self::Storage => &STORAGE,
        }
    }
}

pub(super) struct Lane {
    pool: Pool,
    parallelism: usize,
    capacity: usize,
    running: AtomicUsize,
}
impl Lane {
    pub(super) fn new(pool: Pool, workers: usize, queue: usize) -> Arc<Self> {
        Arc::new(Self {
            pool,
            parallelism: workers.max(1),
            capacity: workers.max(1).saturating_add(queue),
            running: AtomicUsize::new(0),
        })
    }

    pub(super) fn admit(self: &Arc<Self>, job: Job) -> bool {
        let workers = self.pool.workers();
        let mut queue = workers.queue.lock().unwrap_or_else(|e| e.into_inner());
        let queued = queue
            .iter()
            .filter(|(lane, _)| Arc::ptr_eq(self, lane))
            .count();
        if queued + self.running.load(Ordering::Relaxed) >= self.capacity || queue.len() >= 128 {
            return false;
        }
        queue.push_back((Arc::clone(self), job));
        workers.ready.notify_one();
        true
    }
}

#[derive(Default)]
struct Queue {
    queue: Mutex<VecDeque<(Arc<Lane>, Job)>>,
    ready: Condvar,
}

impl Queue {
    fn start(name: &str, count: usize) -> Arc<Self> {
        let workers = Arc::new(Self::default());
        for index in 0..count {
            let queue = Arc::clone(&workers);
            std::thread::Builder::new()
                .name(format!("{name}-{index}"))
                .spawn(move || queue.run())
                .expect("start shared job worker");
        }
        workers
    }

    fn run(&self) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let next = queue
                .iter()
                .position(|(lane, _)| lane.running.load(Ordering::Relaxed) < lane.parallelism);
            let Some((lane, job)) = next.and_then(|index| queue.remove(index)) else {
                queue = self.ready.wait(queue).unwrap_or_else(|e| e.into_inner());
                continue;
            };
            lane.running.fetch_add(1, Ordering::Relaxed);
            drop(queue);
            job();
            queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            lane.running.fetch_sub(1, Ordering::Relaxed);
        }
    }
}
