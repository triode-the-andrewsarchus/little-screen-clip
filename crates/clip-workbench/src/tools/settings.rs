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
    pub error: Option<String>,
}

impl<T> Default for Writer<T> {
    fn default() -> Self {
        Self {
            job: None,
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
        self.job = Some(AcceptedWrite::start(&STORAGE, save));
        ctx.request_repaint();
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Option<T> {
        let job = self.job.as_ref()?;
        let Some(result) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(25));
            return None;
        };
        self.job = None;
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
        let (value, source) = match read_file_snapshot_with_source(path, LIMIT) {
            Ok((bytes, source)) => (
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid settings · {e}"))?,
                Some(source),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (T::default(), None),
            Err(e) => return Err(e.to_string()),
        };
        Ok((
            Self {
                path: path.to_owned(),
                source,
            },
            value,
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
