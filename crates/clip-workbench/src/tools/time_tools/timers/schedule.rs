//! Countdown persistence and delivery. A short file transaction serializes
//! edits with expiry claims. Only the headless worker delivers notifications.
use super::{Duration, Timer};
use crate::tools::{BackgroundJobs, Task, settings::JsonFile};
use little_clip_core::{config::get_user_config_path, ipc::RuntimeDirectory};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{File, OpenOptions},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

#[derive(Default, Serialize, Deserialize)]
struct Schedule {
    timers: Vec<Timer>,
    delivered: BTreeSet<u64>,
}

impl Schedule {
    fn replace(&mut self, timers: Vec<Timer>) {
        self.timers = timers;
        self.delivered
            .retain(|id| self.timers.iter().any(|t| t.id == *id));
    }
    fn pending(&self) -> impl Iterator<Item = (&Timer, i64)> {
        self.timers
            .iter()
            .filter(|t| !self.delivered.contains(&t.id) && !t.dismissed)
            .filter_map(|t| Some((t, t.deadline?)))
    }
    fn next(&self) -> Option<i64> {
        self.pending().map(|(_, at)| at).min()
    }
    fn claim(&mut self, now: i64) -> Vec<String> {
        let due: Vec<_> = self
            .pending()
            .filter(|(_, at)| *at <= now)
            .map(|(t, _)| (t.id, t.label.clone()))
            .collect();
        due.into_iter()
            .map(|(id, name)| {
                self.delivered.insert(id);
                name
            })
            .collect()
    }
}

struct Store {
    path: PathBuf,
    transaction: File,
    worker: File,
}
fn lock_file(dir: &Path, name: &str) -> Result<File, String> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(name))
        .map_err(|e| e.to_string())
}
impl Store {
    fn open() -> Result<Self, String> {
        let path = get_user_config_path()
            .ok_or("No timer settings directory")?
            .with_file_name("countdowns.json");
        let runtime = RuntimeDirectory::create().map_err(|e| e.to_string())?;
        Self::at(path, &runtime.anchor())
    }
    fn at(path: PathBuf, dir: &Path) -> Result<Self, String> {
        Ok(Self {
            path,
            transaction: lock_file(dir, "little-clip-countdowns.lock")?,
            worker: lock_file(dir, "little-clip-countdowns.worker")?,
        })
    }
    fn transaction<R>(&self, change: impl FnOnce(&mut Schedule) -> (R, bool)) -> Result<R, String> {
        self.transaction.lock().map_err(|e| e.to_string())?;
        let result = (|| {
            let (mut file, mut schedule) = JsonFile::read::<Schedule>(&self.path)?;
            let (value, changed) = change(&mut schedule);
            if changed {
                file.write(&schedule)?;
            }
            Ok(value)
        })();
        self.transaction.unlock().map_err(|e| e.to_string())?;
        result
    }
    fn sync(&self, edit: Option<Vec<Timer>>) -> Result<(Option<Vec<Timer>>, bool), String> {
        self.transaction(move |s| {
            let changed = edit.is_some();
            if let Some(timers) = edit {
                s.replace(timers);
            }
            (
                (
                    if changed {
                        None
                    } else {
                        Some(s.timers.clone())
                    },
                    s.next().is_some(),
                ),
                changed,
            )
        })
    }
    fn claim(&self, now: i64) -> Result<(Vec<String>, Option<i64>), String> {
        self.transaction(|s| {
            let due = s.claim(now);
            let changed = !due.is_empty();
            ((due, s.next()), changed)
        })
    }
    fn acquire(&self) -> Result<bool, String> {
        match self.worker.try_lock() {
            Ok(()) => Ok(true),
            Err(std::fs::TryLockError::WouldBlock) => Ok(false),
            Err(std::fs::TryLockError::Error(e)) => Err(e.to_string()),
        }
    }
    fn serve(&self, mut deliver: impl FnMut(&str)) -> Result<(), String> {
        if !self.acquire()? {
            return Ok(());
        }
        loop {
            let (due, next) = self.claim(super::now())?;
            for label in due {
                deliver(&label);
            }
            if let Some(deadline) = next {
                // Revalidate prior to delivery. New starts and pauses are observed
                // within one second even across suspend or a wall-clock change.
                let ms = deadline.saturating_sub(super::now()).clamp(1, 1000);
                thread::sleep(Duration::from_millis(ms as u64));
            } else {
                // If a save saw us running just as we were about to exit, it did
                // not launch a replacement. Recheck *after* dropping the lease.
                self.worker.unlock().map_err(|e| e.to_string())?;
                if !self.transaction(|s| (s.next().is_some(), false))? || !self.acquire()? {
                    return Ok(());
                }
            }
        }
    }
}

fn launch() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg("--internal-countdown")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not start timer service · {e}"))?;
    // The helper intentionally outlives this application. Reap it if it
    // finishes before the workbench closes.
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}
type Loaded = Result<Option<Vec<Timer>>, String>;
fn synchronize(edit: Option<Vec<Timer>>) -> Loaded {
    let store = Store::open()?;
    let (snapshot, pending) = store.sync(edit)?;
    if pending && store.acquire()? {
        store.worker.unlock().map_err(|e| e.to_string())?;
        launch()?;
    }
    Ok(snapshot)
}
#[derive(Default)]
pub(super) struct Persistence {
    loaded: bool,
    job: Option<Task<Loaded>>,
    pub dirty: bool,
    pub error: Option<String>,
}
impl Persistence {
    pub fn ready(&self) -> bool {
        self.loaded || cfg!(test)
    }
    pub fn poll(&mut self, ctx: &egui::Context, timers: &mut Vec<Timer>) -> bool {
        if cfg!(test) {
            return false;
        }
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(Some(restored)) => {
                    *timers = restored;
                    self.loaded = true;
                }
                Ok(None) => {}
                Err(e) => {
                    self.error = Some(e);
                    self.dirty = false;
                }
            }
        }
        if self.job.is_none() && self.error.is_none() && (!self.loaded || self.dirty) {
            let edit = self.loaded.then(|| timers.clone());
            self.dirty = false;
            self.job = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                synchronize(edit)
            }));
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(40));
        }
        self.loaded && self.job.is_some()
    }
}

// Use the desktop notification protocol directly, with plain-text summaries.
// The user label is never interpreted as a shell command or notification markup.
async fn notify(label: &str) -> zbus::Result<()> {
    let bus = zbus::Connection::session().await?;
    let service = "org.freedesktop.Notifications";
    let summary = format!("{label} finished");
    let actions: Vec<&str> = Vec::new();
    let hints =
        std::collections::HashMap::from([("category", zbus::zvariant::Value::from("alarm.clock"))]);
    bus.call_method(
        Some(service),
        "/org/freedesktop/Notifications",
        Some(service),
        "Notify",
        &(
            "Little Screen Clip",
            0_u32,
            "alarm-symbolic",
            summary,
            "",
            actions,
            hints,
            -1_i32,
        ),
    )
    .await?;
    Ok(())
}

pub(crate) fn run_countdown_worker() {
    let run = || -> Result<(), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Store::open()?.serve(|name| {
            let result = rt.block_on(async {
                tokio::time::timeout(Duration::from_secs(4), notify(name)).await
            });
            if !matches!(result, Ok(Ok(()))) {
                eprintln!("Timer notification failed · {result:?}");
            }
        })
    };
    if let Err(e) = run() {
        eprintln!("Countdown worker failed · {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::super::now;
    use super::*;
    #[test]
    fn persisted_countdown_delivers_once_after_owner_exits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("countdowns.json");
        let open = || Store::at(path.clone(), dir.path()).unwrap();
        let start = now() - 2500;
        let tea = Timer::new("Tea & <coffee>".into(), 2, start);
        let mut paused = Timer::new("Hold".into(), 5, start);
        paused.pause(start + 1000);
        let archived = Timer::new("Deleted".into(), 1, start);
        {
            let owner = open();
            owner
                .sync(Some(vec![tea.clone(), paused.clone(), archived]))
                .unwrap();
            owner.sync(Some(vec![tea.clone(), paused.clone()])).unwrap();
        }
        let mut calls = vec![];
        open().serve(|name| calls.push(name.to_owned())).unwrap();
        assert_eq!(calls, ["Tea & <coffee>"]);
        let (restored, pending) = open().sync(None).unwrap();
        let restored = restored.unwrap();
        assert!(!pending);
        assert_eq!(restored[1].left_ms(now()), 4000);
        open().sync(Some(restored)).unwrap();
        open().serve(|_| panic!("duplicate alert")).unwrap();
        paused.resume(now() - 5000);
        open().sync(Some(vec![paused])).unwrap();
        open().serve(|name| calls.push(name.to_owned())).unwrap();
        assert_eq!(calls, ["Tea & <coffee>", "Hold"]);
    }
    #[test]
    fn another_worker_cannot_claim_the_same_alarm() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("countdowns.json");
        let a = Store::at(path.clone(), dir.path()).unwrap();
        let b = Store::at(path, dir.path()).unwrap();
        let timer = Timer::new("One".into(), 1, 500);
        assert!(a.sync(Some(vec![timer])).unwrap().1);
        assert!(a.acquire().unwrap());
        assert!(!b.acquire().unwrap());
        assert_eq!(a.claim(1499).unwrap(), (vec![], Some(1500)));
        assert_eq!(a.claim(1500).unwrap(), (vec!["One".to_owned()], None));
        assert_eq!(b.claim(1501).unwrap(), (vec![], None));
    }
}
