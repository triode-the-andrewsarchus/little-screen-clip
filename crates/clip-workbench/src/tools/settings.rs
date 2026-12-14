//! Small per-tool JSON documents. Both readers and writers use the revision
//! captured by the original guarded read, including across background jobs.
use little_clip_core::{
    file_source::{FileSource, create_file_in, read_file_snapshot_with_source},
    kernel_interface::create_content_directory,
};
use serde::{Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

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
