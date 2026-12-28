//! Memory headroom and process-wide admission for resident inference sessions. Only inference
//! workers wait here. The UI never waits for a model or its cache lock.

use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::{Duration, Instant};

const MIB: u64 = 1024 * 1024;
const HEADROOM: u64 = 2048 * MIB;
static GOVERNOR: MemoryGovernor = MemoryGovernor::new();

// Permit small paired models (e.g. SAM encoder and decoder). A heavyweight
// session owns all slots until its actual runtime or child process retires.
const SLOTS: usize = 4;
struct MemoryGovernor {
    used: AtomicUsize,
    waiting: AtomicUsize,
    pressure_epoch: AtomicUsize,
    hooks: Mutex<Vec<fn()>>,
}

impl MemoryGovernor {
    const fn new() -> Self {
        Self {
            used: AtomicUsize::new(0),
            waiting: AtomicUsize::new(0),
            pressure_epoch: AtomicUsize::new(0),
            hooks: Mutex::new(Vec::new()),
        }
    }

    fn reserve(&self, slots: usize) -> bool {
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                (used + slots <= SLOTS).then_some(used + slots)
            })
            .is_ok()
    }

    fn trim(&self) {
        self.pressure_epoch.fetch_add(1, Ordering::Release);
        crate::audio::release_pcm();
        crate::model3d::release_models();
        let hooks = self.hooks.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for release in hooks {
            release();
        }
    }
}

/// Register once per static cache. The callback must skip busy entries.
pub fn register_cache(release: fn()) {
    GOVERNOR
        .hooks
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(release);
}

/// Cache owners can cheaply notice pressure on their next update.
pub fn pressure_epoch() -> usize {
    GOVERNOR.pressure_epoch.load(Ordering::Acquire)
}

/// Active workers can yield a cached session at a safe batch boundary.
pub fn model_waiting() -> bool {
    GOVERNOR.waiting.load(Ordering::Acquire) != 0
}

/// Reasons a model cannot safely enter the current process.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum AdmissionError {
    #[error("Model loading cancelled")]
    Cancelled,
    #[error("Another model is still in use. Try again shortly.")]
    Busy,
    #[error("CPU inference needs at least {required_mib} MiB available including desktop headroom")]
    CpuHeadroom { required_mib: u64 },
}

/// Lifetime reservation held through session destruction or child reaping.
#[derive(Debug)]
pub struct ModelLease(usize);

impl ModelLease {
    /// Wait for a bounded time for a conflicting model to retire.
    ///
    /// # Errors
    /// Returns a retryable error on cancellation or sustained contention.
    pub fn acquire(weights: u64, cancelled: impl Fn() -> bool) -> Result<Self, AdmissionError> {
        let slots = if weights >= 512 * MIB {
            SLOTS
        } else if weights >= 128 * MIB {
            2
        } else {
            1
        };
        if cancelled() {
            return Err(AdmissionError::Cancelled);
        }
        if GOVERNOR.reserve(slots) {
            return Ok(Self(slots));
        }
        GOVERNOR.waiting.fetch_add(1, Ordering::AcqRel);
        GOVERNOR.trim();
        let deadline = Instant::now() + Duration::from_secs(20);
        let result = loop {
            if cancelled() {
                break Err(AdmissionError::Cancelled);
            }
            if GOVERNOR.reserve(slots) {
                break Ok(Self(slots));
            }
            if Instant::now() >= deadline {
                break Err(AdmissionError::Busy);
            }
            std::thread::sleep(Duration::from_millis(25));
        };
        GOVERNOR.waiting.fetch_sub(1, Ordering::AcqRel);
        result
    }

    /// Check fresh available RAM before constructing a CPU execution provider.
    ///
    /// # Errors
    /// Refuses unknown or insufficient headroom, including cgroup limits.
    pub fn check_cpu(&self, weights: u64) -> Result<(), AdmissionError> {
        let required = cpu_requirement(weights);
        if available_bytes(false).is_some_and(|free| free >= required) {
            return Ok(());
        }
        GOVERNOR.trim();
        if available_bytes(false).is_some_and(|free| free >= required) {
            return Ok(());
        }
        Err(AdmissionError::CpuHeadroom {
            required_mib: required / MIB,
        })
    }
}

impl Drop for ModelLease {
    fn drop(&mut self) {
        GOVERNOR.used.fetch_sub(self.0, Ordering::AcqRel);
    }
}

// Allow for expansion, activations and temporary copies in addition to weights.
fn cpu_requirement(weights: u64) -> u64 {
    HEADROOM.saturating_add(weights.saturating_mul(3).max(512 * MIB))
}

/// Estimate disposable cache headroom on a worker. Respect the cgroup v2
/// reclaim threshold as well as hard limits. Swap is never counted as RAM.
pub fn cache_headroom() -> Option<u64> {
    available_bytes(true)
}

fn available_bytes(include_high: bool) -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = info
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let free = line
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)?;
    let cgroup = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let Some(path) = cgroup.lines().find_map(|line| line.strip_prefix("0::/")) else {
        return Some(free);
    };
    cgroup_headroom(
        std::path::Path::new("/sys/fs/cgroup"),
        path,
        free,
        include_high,
    )
}

fn memory_limit(dir: &std::path::Path, key: &str) -> Option<u64> {
    match std::fs::read_to_string(dir.join(key)) {
        Ok(limit) if limit.trim() == "max" => Some(u64::MAX),
        Ok(limit) => limit.trim().parse().ok(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(u64::MAX),
        Err(_) => None,
    }
}

fn cgroup_headroom(
    root: &std::path::Path,
    path: &str,
    mut free: u64,
    include_high: bool,
) -> Option<u64> {
    let path = std::path::Path::new(path);
    if !path
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    for relative in path.ancestors() {
        let dir = root.join(relative);
        let mut limit = memory_limit(&dir, "memory.max")?;
        if include_high {
            limit = limit.min(memory_limit(&dir, "memory.high")?);
        }
        if limit == u64::MAX {
            continue;
        }
        let used = std::fs::read_to_string(dir.join("memory.current")).ok()?;
        free = free.min(limit.saturating_sub(used.trim().parse().ok()?));
    }
    Some(free)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cpu_headroom_accounts_for_ancestors_and_rejects_unreadable_limits() {
        let root = tempfile::tempdir().unwrap();
        let group = root.path().join("session");
        std::fs::create_dir_all(group.join("app")).unwrap();
        std::fs::write(group.join("app/memory.max"), "max").unwrap();
        std::fs::write(group.join("memory.max"), "300").unwrap();
        std::fs::write(group.join("memory.current"), "190").unwrap();
        std::fs::write(group.join("memory.high"), "250").unwrap();
        assert_eq!(
            cgroup_headroom(root.path(), "session/app", 500, true),
            Some(60)
        );
        assert_eq!(
            cgroup_headroom(root.path(), "session/app", 500, false),
            Some(110)
        );
        assert_eq!(
            cgroup_headroom(root.path(), "session/app", 20, true),
            Some(20)
        );
        assert_eq!(cgroup_headroom(root.path(), "../session", 500, false), None);
        std::fs::create_dir(root.path().join("memory.max")).unwrap();
        assert_eq!(
            cgroup_headroom(root.path(), "session/app", 500, false),
            None
        );
    }

    #[test]
    fn cancellation_precedes_reservation() {
        assert_eq!(
            ModelLease::acquire(0, || true).unwrap_err(),
            AdmissionError::Cancelled
        );
    }

    #[test]
    fn giant_models_exclude_other_sessions_but_small_pairs_fit() {
        let governor = MemoryGovernor::new();
        assert!(governor.reserve(1));
        assert!(governor.reserve(1));
        assert!(!governor.reserve(SLOTS));
        assert_eq!(governor.used.load(Ordering::Acquire), 2);
        assert!(cpu_requirement(2326336512) > 8 * 1024 * MIB);
        assert_eq!(cpu_requirement(u64::MAX), u64::MAX);
    }
}
