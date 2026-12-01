//! Budgeted eviction for committed, regenerable cache entries.
use std::time::{Duration, Instant};
use std::{ffi::OsStr, fs, io, os::unix::fs::MetadataExt, path::Path, sync::Mutex};

const SWEEP_AFTER_BYTES: u64 = 32 * 1024 * 1024;
const SWEEP_INTERVAL: Duration = Duration::from_secs(2);

pub(crate) struct CacheBudget {
    bytes: u64,
    usage: Mutex<Usage>,
}
struct Usage {
    written: u64,
    retry: bool,
    last_attempt: Option<Instant>,
    sweeping: bool,
}
impl CacheBudget {
    pub(crate) const fn new(bytes: u64) -> Self {
        Self {
            bytes,
            usage: Mutex::new(Usage {
                written: 0,
                retry: false,
                last_attempt: None,
                sweeping: false,
            }),
        }
    }
    pub(crate) fn maintain(&self, directory: &Path, written: u64, eligible: fn(&OsStr) -> bool) {
        self.maintain_at(Instant::now(), written, || {
            sweep(directory, self.bytes, eligible)
        });
    }

    fn maintain_at(&self, now: Instant, written: u64, sweep: impl FnOnce() -> io::Result<bool>) {
        {
            let mut usage = self.usage.lock().unwrap_or_else(|error| error.into_inner());
            usage.written = usage.written.saturating_add(written);
            if usage.sweeping
                || usage.last_attempt.is_some_and(|last| {
                    now.saturating_duration_since(last) < SWEEP_INTERVAL
                        || (!usage.retry && usage.written < SWEEP_AFTER_BYTES)
                })
            {
                return;
            }
            usage.sweeping = true;
            usage.last_attempt = Some(now);
            // Writes during the scan belong to the following budget check.
            usage.written = 0;
        }
        let retry = sweep().unwrap_or(true);
        let mut usage = self.usage.lock().unwrap_or_else(|error| error.into_inner());
        usage.retry = retry;
        usage.sweeping = false;
    }
}

pub(crate) fn sweep(
    directory: &Path,
    budget: u64,
    eligible: fn(&OsStr) -> bool,
) -> io::Result<bool> {
    use std::os::fd::AsRawFd;
    let directory = crate::kernel_interface::pin_content_directory(directory)?;
    let anchor = std::path::PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
    let mut candidates = Vec::new();
    let mut total = 0u64;
    for entry in fs::read_dir(&anchor)?.flatten() {
        let name = entry.file_name();
        if !eligible(&name) {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_file() {
            total = total.saturating_add(metadata.len());
            candidates.push((metadata.modified().ok(), name, metadata.len()));
        }
    }
    if total > budget {
        candidates.sort_unstable();
        for (_, name, bytes) in candidates {
            if total <= budget {
                break;
            }
            if remove_idle(&anchor.join(name)).is_ok() {
                total = total.saturating_sub(bytes);
            }
        }
    }
    Ok(total > budget)
}

fn remove_idle(path: &Path) -> io::Result<()> {
    let file = crate::file_source::open_regular_file(path, false)?;
    file.try_lock().map_err(io::Error::other)?;
    let held = file.metadata()?;
    let named = fs::symlink_metadata(path)?;
    if !named.is_file() || (held.dev(), held.ino()) != (named.dev(), named.ino()) {
        return Err(io::Error::other("Cache entry changed before eviction"));
    }
    fs::remove_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deferred_eviction_retries_after_readers_release_without_more_writes() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("cached");
        fs::write(&path, b"cached bytes").unwrap();
        let reader = fs::File::open(&path).unwrap();
        reader.try_lock_shared().unwrap();
        let budget = CacheBudget::new(0);
        let now = Instant::now();
        let sweep_now = || sweep(root.path(), 0, |_| true);
        budget.maintain_at(now, 0, sweep_now);
        assert!(path.exists());
        reader.unlock().unwrap();
        budget.maintain_at(now, 0, || panic!("retried before the sweep interval"));
        budget.maintain_at(now + SWEEP_INTERVAL, 0, sweep_now);
        assert!(!path.exists());
    }

    #[test]
    fn sweep_does_not_hold_the_usage_lock_or_lose_concurrent_writes() {
        let budget = CacheBudget::new(0);
        let now = Instant::now();
        budget.maintain_at(now, 0, || {
            budget.maintain_at(now, SWEEP_AFTER_BYTES, || panic!("overlapping sweep"));
            Ok(false)
        });
        let mut ran = false;
        budget.maintain_at(now + SWEEP_INTERVAL, 0, || {
            ran = true;
            Ok(false)
        });
        assert!(ran);
    }
}
