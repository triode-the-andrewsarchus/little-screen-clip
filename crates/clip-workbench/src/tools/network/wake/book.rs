use super::{Host, Result};
use little_clip_core::{
    config::get_user_config_path,
    file_source::{FileSource, create_file_in, read_file_snapshot_with_source},
    kernel_interface::create_content_directory,
};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub(super) struct Book {
    pub hosts: Vec<Host>,
    path: PathBuf,
    source: Option<FileSource>,
}

impl Book {
    pub fn load() -> Result<Self> {
        let path = get_user_config_path()
            .ok_or("No user configuration directory")?
            .with_file_name("wake-devices.json");
        Self::read(&path)
    }
    fn read(path: &Path) -> Result<Self> {
        let (hosts, source) = match read_file_snapshot_with_source(path, 1024 * 1024) {
            Ok((bytes, source)) => (
                serde_json::from_slice(&bytes).map_err(|e| format!("Invalid device book · {e}"))?,
                Some(source),
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Vec::new(), None),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            hosts,
            path: path.to_owned(),
            source,
        })
    }
    pub fn write(mut self) -> Result<Self> {
        let bytes = serde_json::to_vec_pretty(&self.hosts).map_err(|e| e.to_string())?;
        if bytes.len() > 1024 * 1024 {
            return Err("Device book exceeds 1 MiB".into());
        }
        self.source = Some(if let Some(source) = self.source {
            source.write(&self.path, &bytes)?
        } else {
            let dir = create_content_directory(self.path.parent().ok_or("Missing user directory")?)
                .map_err(|e| e.to_string())?;
            FileSource::capture_file(&create_file_in(&self.path, &bytes, &dir)?)?
        });
        Ok(self)
    }
}

#[test]
fn saved_devices_round_trip_and_reject_stale_edits() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config/wake-devices.json");
    let mut book = Book::read(&path).unwrap();
    book.hosts.push(Host {
        name: "Music".into(),
        mac: "02:11:22:33:44:55".into(),
        ..Default::default()
    });
    let stale = book.write().unwrap();
    let mut fresh = Book::read(&path).unwrap();
    assert_eq!(fresh.hosts[0].name, "Music");
    fresh.hosts.clear();
    fresh.write().unwrap();
    assert!(stale.write().is_err());
    assert!(Book::read(&path).unwrap().hosts.is_empty());
}
