//! One-shot interleavings for unit tests and the explicit desktop fixture.
use super::*;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

static GATES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

#[derive(Clone, Copy)]
enum Point {
    Write(u64),
    #[cfg(test)]
    Quarantine,
    #[cfg(test)]
    LinkStage,
}

struct Entry {
    token: Arc<()>,
    root: Destination,
    target: PathBuf,
    point: Point,
    entered: mpsc::SyncSender<Checkpoint>,
    resume: mpsc::Receiver<()>,
    timeout: Duration,
}

enum Destination {
    Exact(Scope),
    BackupBucket(Scope),
}
impl Destination {
    fn matches(&self, scope: &Scope) -> bool {
        match self {
            Self::Exact(root) => root == scope,
            Self::BackupBucket(bucket) => {
                scope.namespace == bucket.namespace
                    && scope.identity.mount == bucket.identity.mount
                    && scope.path.parent() == Some(bucket.path.as_path())
                    && scope
                        .path
                        .file_name()
                        .is_some_and(|name| name.as_encoded_bytes().starts_with(b".incomplete-"))
            }
        }
    }
}
pub(crate) struct Checkpoint {
    pub file: File,
    pub path: PathBuf,
    pub written: u64,
}
pub(crate) struct Gate {
    token: Arc<()>,
    entered: mpsc::Receiver<Checkpoint>,
    resume: Option<mpsc::Sender<()>>,
}
impl Gate {
    #[cfg(test)]
    pub fn arm(root: &Root, target: &Path, after: u64) -> Self {
        Self::register(
            root,
            target,
            Point::Write(after),
            Destination::Exact(root.scope()),
            Duration::from_secs(20),
        )
    }
    pub fn backup_stage(bucket: &Root, target: &Path, after: u64) -> Self {
        Self::register(
            bucket,
            target,
            Point::Write(after),
            Destination::BackupBucket(bucket.scope()),
            Duration::from_secs(20),
        )
    }
    #[cfg(test)]
    pub fn link_stage(root: &Root, target: &Path) -> Self {
        Self::register(
            root,
            target,
            Point::LinkStage,
            Destination::Exact(root.scope()),
            Duration::from_secs(20),
        )
    }
    #[cfg(test)]
    pub fn quarantine(root: &Root, target: &Path) -> Self {
        Self::register(
            root,
            target,
            Point::Quarantine,
            Destination::Exact(root.scope()),
            Duration::from_secs(20),
        )
    }
    fn register(
        root: &Root,
        target: &Path,
        point: Point,
        destination: Destination,
        timeout: Duration,
    ) -> Self {
        assert!(!matches!(point, Point::Write(0)));
        root.validate().unwrap();
        assert!(root.namespace.known() && valid_relative(target));
        let (notify, entered) = mpsc::sync_channel(1);
        let (resume, wait) = mpsc::channel();
        let token = Arc::new(());
        let entry = Entry {
            token: token.clone(),
            root: destination,
            target: target.into(),
            point,
            entered: notify,
            resume: wait,
            timeout,
        };
        let mut gates = GATES.lock().unwrap();
        assert!(gates.len() < 16, "Copy gate registration budget exceeded");
        gates.push(entry);
        Self {
            token,
            entered,
            resume: Some(resume),
        }
    }
    #[cfg(test)]
    pub fn wait(&self) -> std::result::Result<Checkpoint, mpsc::RecvTimeoutError> {
        self.entered.recv_timeout(Duration::from_secs(15))
    }
    pub fn release(&mut self) {
        self.resume.take();
    }
}

/// Holds one write to an owned file-backup stage until the fixture releases it.
///
/// The release callback checks that the staged write reached the checkpoint.
/// Dropping the callback releases any held writer during fixture shutdown.
///
/// # Errors
/// Returns an error for an invalid root or relative file, or if release was
/// requested before the expected staged write was observed.
#[cfg(feature = "test-support")]
pub fn hold_fixture_backup(
    bucket: &Path,
    target: &Path,
) -> Result<impl FnOnce() -> Result<()> + Send + use<>> {
    let bucket = Root::open(bucket)?;
    bucket.validate()?;
    if !valid_relative(target) || target.as_os_str().is_empty() {
        return Err("Expected a relative backup fixture file".into());
    }
    Ok(fixture_release(
        Gate::backup_stage(&bucket, target, 1),
        bucket.path,
    ))
}

/// Holds a partition image after its first copy checkpoint in the owned VM.
/// The release callback verifies that the image reached the checkpoint.
///
/// # Errors
/// Returns an error if the backup bucket is invalid or the stage was never reached.
///
/// # Panics
/// Panics outside the disposable guest.
#[cfg(feature = "test-support")]
pub fn hold_fixture_image(bucket: &Path) -> Result<impl FnOnce() -> Result<()> + Send + use<>> {
    crate::require_disposable_guest();
    let bucket = Root::open(bucket)?;
    let gate = Gate::register(
        &bucket,
        Path::new(""),
        Point::Write(1),
        Destination::Exact(bucket.scope()),
        Duration::from_secs(75),
    );
    Ok(fixture_release(gate, bucket.path))
}

#[cfg(feature = "test-support")]
fn fixture_release(mut gate: Gate, bucket: PathBuf) -> impl FnOnce() -> Result<()> + Send {
    move || {
        let checkpoint = gate.entered.try_recv().map_err(|error| error.to_string())?;
        if !checkpoint.path.starts_with(&bucket)
            || checkpoint.written == 0
            || checkpoint.file.metadata()?.len() < checkpoint.written
        {
            return Err("Backup fixture did not hold a staged payload write".into());
        }
        gate.release();
        Ok(())
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        GATES
            .lock()
            .unwrap()
            .retain(|entry| !Arc::ptr_eq(&entry.token, &self.token));
        self.release();
    }
}
struct Pending {
    entry: Entry,
    after: u64,
    file: File,
    path: PathBuf,
    written: u64,
}
pub(crate) fn progress(root: &Root, target: &Path, file: &File) -> Result<impl FnMut(u64) + use<>> {
    let entry = take(root, target, |point| matches!(point, Point::Write(_)));
    let mut pending = entry
        .map(|entry| -> Result<_> {
            #[cfg(test)]
            let Point::Write(after) = entry.point else {
                return Err("Unexpected copy gate boundary".into());
            };
            #[cfg(not(test))]
            let Point::Write(after) = entry.point;
            Ok(Pending {
                entry,
                after,
                file: file.try_clone()?,
                path: fs::read_link(anchor(file))?,
                written: 0,
            })
        })
        .transpose()?;
    Ok(move |bytes| {
        let reached = pending.as_mut().is_some_and(|pending| {
            pending.written += bytes;
            pending.written >= pending.after
        });
        if reached {
            let pending = pending.take().unwrap();
            pending
                .file
                .sync_all()
                .expect("staging checkpoint fsync failed before removal");
            pause(pending.entry, pending.file, pending.path, pending.written);
        }
    })
}

fn take(root: &Root, target: &Path, point: impl Fn(&Point) -> bool) -> Option<Entry> {
    let scope = root.scope();
    let mut gates = GATES.lock().unwrap();
    gates
        .iter()
        .position(|entry| {
            entry.root.matches(&scope) && entry.target == target && point(&entry.point)
        })
        .map(|index| gates.swap_remove(index))
}
fn pause(entry: Entry, file: File, path: PathBuf, written: u64) {
    let _ = entry.entered.send(Checkpoint {
        file,
        path,
        written,
    });
    // A dropped controller releases the accepted writer too. Neither boundary
    // retains the registry mutex or retires write ownership while held.
    let _ = entry.resume.recv_timeout(entry.timeout);
}
/// Flush the renamed file and its filesystem before requesting USB removal.
#[cfg(test)]
pub(super) fn quarantined(root: &Root, target: &Path, parent: &File, path: &Path) -> Result<()> {
    let Some(entry) = take(root, target, |point| matches!(point, Point::Quarantine)) else {
        return Ok(());
    };
    let file = kernel_interface::open_content(path, false)?;
    let bytes = file.metadata()?.len();
    file.sync_all()?;
    File::open(anchor(parent))?.sync_all()?;
    root.flush()?;
    let path = fs::read_link(anchor(&file))?;
    pause(entry, file, path, bytes);
    Ok(())
}

#[cfg(test)]
pub(crate) fn link_staged(root: &Root, target: &Path, path: &Path) -> Result<()> {
    let Some(entry) = take(root, target, |point| matches!(point, Point::LinkStage)) else {
        return Ok(());
    };
    let parent = File::open(path.parent().ok_or("Missing link staging parent")?)?;
    let file = root.pin_child(&parent, path.file_name().ok_or("Missing staged link")?)?;
    let path = fs::read_link(anchor(&file))?;
    pause(entry, file, path, 0);
    Ok(())
}
