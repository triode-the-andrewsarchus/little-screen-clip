//! Cancellable transfer operations and shared read-only mutation safety checks.
pub mod copy;
pub mod restore;

use little_clip_core::kernel_interface::require_content;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use std::{
    sync::{Condvar, Mutex},
    time::Duration,
};

pub fn tree(path: &Path, cancelled: &AtomicBool) -> Result<(), String> {
    let mut stack = vec![path.to_path_buf()];
    let mut visited = BTreeSet::new();
    let mut count = 0;
    while let Some(path) = stack.pop() {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        count += 1;
        if count > 200_000 {
            return Err("Safety preflight exceeds 200,000 entries; choose a smaller batch".into());
        }
        match require_content(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("{}: {error}", path.display())),
        }
        let metadata = std::fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
        if metadata.is_dir() {
            use std::os::unix::fs::MetadataExt;
            if !visited.insert((metadata.dev(), metadata.ino())) {
                return Err("Repeated directory in safety preflight".into());
            }
            for child in std::fs::read_dir(&path).map_err(|e| e.to_string())? {
                stack.push(child.map_err(|e| e.to_string())?.path());
            }
        }
    }
    Ok(())
}
pub fn batch(
    sources: &[PathBuf],
    destination: Option<&Path>,
    cancelled: &AtomicBool,
) -> Result<(), String> {
    if let Some(destination) = destination {
        require_content(destination).map_err(|e| e.to_string())?;
    }
    for source in sources {
        tree(source, cancelled)?;
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub enum Decision {
    Replace,
    Skip,
    Name(std::ffi::OsString),
}

#[derive(Clone)]
pub struct Conflict {
    pub source: PathBuf,
    pub destination: PathBuf,
}

#[derive(Default)]
pub struct Progress {
    pub title: String,
    pub current: PathBuf,
    pub done: usize,
    pub total: usize,
    pub bytes: u64,
    pub conflict: Option<Conflict>,
    decision: Option<(Decision, bool)>,
}

#[derive(Default)]
pub struct Control {
    pub cancelled: AtomicBool,
    pub progress: Mutex<Progress>,
    decision_ready: Condvar,
}

impl Control {
    pub fn new(title: String, total: usize) -> Self {
        Self {
            progress: Mutex::new(Progress {
                title,
                total,
                ..Progress::default()
            }),
            ..Self::default()
        }
    }

    pub fn decide(&self, decision: Decision, apply_all: bool) {
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .decision = Some((decision, apply_all));
        self.decision_ready.notify_all();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.decision_ready.notify_all();
    }

    pub fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err("Cancelled".into())
        } else {
            Ok(())
        }
    }

    fn conflict(&self, source: &Path, destination: &Path) -> Result<(Decision, bool), String> {
        let mut progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        progress.conflict = Some(Conflict {
            source: source.into(),
            destination: destination.into(),
        });
        loop {
            self.check()?;
            if let Some(decision) = progress.decision.take() {
                progress.conflict = None;
                return Ok(decision);
            }
            progress = self
                .decision_ready
                .wait_timeout(progress, Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}
