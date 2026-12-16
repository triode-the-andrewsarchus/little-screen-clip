//! Small per-tool JSON documents. Both readers and writers use the revision
//! captured by the original guarded read, including across background jobs.
use little_clip_core::{
    file_source::{FileSource, create_file_in, read_file_snapshot_with_source},
    jobs::{BackgroundJobs, Pool, task::AcceptedWrite},
    kernel_interface::create_content_directory,
};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

use std::{sync::LazyLock, time::Duration};

// Short settings transactions must not queue behind model inference or media decoders.
pub(super) static STORAGE: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(Pool::Storage, 2, 16));

pub(super) struct Writer<T> {
    job: Option<AcceptedWrite<Result<T, String>>>,
    // Only submitted work is accepted. During a save, coalesce newer snapshots
    // of the same settings document without dropping the current completion.
    pending: Option<Box<dyn FnOnce() -> Result<T, String> + Send>>,
    pub error: Option<String>,
}

impl<T> Default for Writer<T> {
    fn default() -> Self {
        Self {
            job: None,
            pending: None,
            error: None,
        }
    }
}
impl<T: Send + 'static> Writer<T> {
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub fn start(
        &mut self,
        ctx: &egui::Context,
        save: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        self.error = None;
        if self.busy() {
            self.pending = Some(Box::new(save));
        } else {
            self.job = Some(AcceptedWrite::start(&STORAGE, save));
        }
        ctx.request_repaint();
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Option<T> {
        let job = self.job.as_ref()?;
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(25));
            return None;
        };
        self.job = self.pending.take().map(|save| {
            ctx.request_repaint();
            AcceptedWrite::start(&STORAGE, save)
        });
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(saved) => Some(saved),
            Err(e) => {
                self.error = Some(e);
                None
            }
        }
    }
}

const LIMIT: usize = 1024 * 1024;

#[derive(Clone)]
pub(super) struct JsonFile {
    path: PathBuf,
    source: Option<FileSource>,
}

impl JsonFile {
    pub fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<(Self, T), String> {
        let (file, bytes) = Self::snapshot(path)?;
        let value = match bytes {
            Some(bytes) => {
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid settings · {e}"))?
            }
            None => T::default(),
        };
        Ok((file, value))
    }

    // A full replacement can recover invalid JSON, but still needs a pinned revision.
    pub fn snapshot(path: &Path) -> Result<(Self, Option<Vec<u8>>), String> {
        let (bytes, source) = match read_file_snapshot_with_source(path, LIMIT) {
            Ok((bytes, source)) => (Some(bytes), Some(source)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (None, None),
            Err(e) => return Err(e.to_string()),
        };
        Ok((
            Self {
                path: path.to_owned(),
                source,
            },
            bytes,
        ))
    }

    pub fn write(&mut self, value: &impl Serialize) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
        if bytes.len() > LIMIT {
            return Err("Settings exceed 1 MiB".into());
        }
        self.source = Some(if let Some(source) = &self.source {
            source.write(&self.path, &bytes)?
        } else {
            let dir = create_content_directory(self.path.parent().ok_or("Missing user directory")?)
                .map_err(|e| e.to_string())?;
            FileSource::capture_file(&create_file_in(&self.path, &bytes, &dir)?)?
        });
        Ok(())
    }
}

#[test]
fn writer_finishes_accepted_save_before_latest_snapshot() {
    let ctx = egui::Context::default();
    let mut writer = Writer::default();
    let (tx, rx) = std::sync::mpsc::channel();
    writer.start(&ctx, move || {
        rx.recv().unwrap();
        Err("first".into())
    });
    writer.start(&ctx, || Ok(2));
    writer.start(&ctx, || Ok(3));
    assert_eq!(writer.poll(&ctx), None);
    tx.send(()).unwrap();
    let start = std::time::Instant::now();
    let mut saved = Vec::new();
    while writer.busy() {
        assert!(start.elapsed() < Duration::from_secs(5));
        saved.extend(writer.poll(&ctx));
        std::thread::yield_now();
    }
    assert_eq!(saved, [3]);
    assert_eq!(writer.error.as_deref(), Some("first"));
}
