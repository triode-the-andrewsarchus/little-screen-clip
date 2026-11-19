//! One-shot test interleavings at actual streamed staging writes; absent in binaries.
use super::*;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

static GATES: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

#[derive(Clone, Copy)]
enum Point {
    Write(u64),
    Quarantine,
}

struct Entry {
    token: Arc<()>,
    root: Scope,
    target: PathBuf,
    point: Point,
    entered: mpsc::SyncSender<Checkpoint>,
    resume: mpsc::Receiver<()>,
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
    pub fn arm(root: &Root, target: &Path, after: u64) -> Self {
        assert!(after > 0);
        Self::register(root, target, Point::Write(after))
    }
    pub fn quarantine(root: &Root, target: &Path) -> Self {
        Self::register(root, target, Point::Quarantine)
    }
    fn register(root: &Root, target: &Path, point: Point) -> Self {
        root.validate().unwrap();
        assert!(root.namespace.known() && valid_relative(target));
        let (notify, entered) = mpsc::sync_channel(1);
        let (resume, wait) = mpsc::channel();
        let token = Arc::new(());
        let entry = Entry {
            token: token.clone(),
            root: root.scope(),
            target: target.into(),
            point,
            entered: notify,
            resume: wait,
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
    pub fn wait(&self) -> std::result::Result<Checkpoint, mpsc::RecvTimeoutError> {
        self.entered.recv_timeout(Duration::from_secs(15))
    }
    pub fn release(&mut self) {
        self.resume.take();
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
pub(super) fn progress(root: &Root, target: &Path, file: &File) -> Result<impl FnMut(u64) + use<>> {
    let entry = take(root, target, |point| matches!(point, Point::Write(_)));
    let mut pending = entry
        .map(|entry| -> Result<_> {
            let Point::Write(after) = entry.point else {
                return Err("Unexpected copy gate boundary".into());
            };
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
        .position(|entry| entry.root == scope && entry.target == target && point(&entry.point))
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
    let _ = entry.resume.recv_timeout(Duration::from_secs(20));
}
/// Flush the renamed file and its filesystem before requesting USB removal.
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
