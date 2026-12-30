//! The helper never sees a host directory. First give it metadata, then only
//! the chunk keys of the selected plane, checked relative to the retained root.
use super::{AtomicBool, Deserialize, DocumentResources, File, FileSource, Ordering, Packet};
use std::io::{self, Read};
use tempfile::NamedTempFile;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) struct Store {
    dir: DocumentResources,
    metadata: Vec<Member>,
    limited: bool,
}

struct Member {
    name: String,
    source: FileSource,
}

#[derive(Deserialize)]
pub(super) struct Plan {
    pub(super) group: String,
    pub(super) keys: Vec<String>,
}

pub(super) fn member(group: &str, key: &str) -> String {
    if group.is_empty() {
        key.to_owned()
    } else {
        format!("{group}/{key}")
    }
}

fn chunk_key(key: &str) -> bool {
    if key == "c" {
        return true;
    }
    let indices = key
        .strip_prefix("c/")
        .or_else(|| key.strip_prefix("c."))
        .unwrap_or(key);
    key.len() <= 1024
        && indices
            .split(['/', '.'])
            .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Store {
    pub(super) fn open(
        file: &File,
        dir: &DocumentResources,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let root = dir.directory_reference(".").map_err(|e| e.to_string())?;
        let mut store = Self {
            dir: DocumentResources::from(root),
            metadata: vec![],
            limited: false,
        };
        let original = FileSource::capture_file(file)?;
        let mut pending = vec![String::new()];
        let mut budget = 2048;
        while let Some(group) = pending.pop() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled Zarr scan".into());
            }
            if store.metadata.len() >= 510 || budget == 0 {
                store.limited = true;
                break;
            }
            if store.collect(&group)? {
                store.children(&group, &mut pending, &mut budget)?;
            }
        }
        if !store
            .metadata
            .iter()
            .any(|m| !m.name.contains('/') && m.source == original)
        {
            return Err("Zarr root metadata changed or unavailable".into());
        }
        Ok(store)
    }

    fn collect(&mut self, group: &str) -> Result<bool, String> {
        for marker in ["zarr.json", ".zarray", ".zgroup"] {
            let name = member(group, marker);
            let Some(file) = self.optional(&name)? else {
                continue;
            };
            let source = FileSource::capture_file(&file)?;
            self.metadata.push(Member { name, source });
            if marker == "zarr.json" {
                let metadata: serde_json::Value =
                    serde_json::from_reader(file.take(256 << 10)).map_err(|e| e.to_string())?;
                return Ok(metadata["node_type"] == "group");
            }
            let name = member(group, ".zattrs");
            if let Some(attrs) = self.optional(&name)? {
                self.metadata.push(Member {
                    name,
                    source: FileSource::capture_file(&attrs)?,
                });
            }
            return Ok(marker == ".zgroup");
        }
        Ok(false)
    }

    fn children(
        &mut self,
        group: &str,
        pending: &mut Vec<String>,
        budget: &mut usize,
    ) -> Result<(), String> {
        let dir = self
            .dir
            .directory_reference(if group.is_empty() { "." } else { group })
            .map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(dir.anchor()).map_err(|e| e.to_string())? {
            if *budget == 0 {
                self.limited = true;
                break;
            }
            *budget -= 1;
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            let Ok(name) = entry.file_name().into_string() else {
                self.limited = true;
                continue;
            };
            let name = member(group, &name);
            if name.len() <= 500 && !name.contains('\\') {
                pending.push(name)
            } else {
                self.limited = true;
            }
        }
        Ok(())
    }

    fn optional(&self, name: &str) -> Result<Option<File>, String> {
        match self.dir.open_reference(name) {
            Ok(file) => Ok(Some(file)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn chunks(&self, plan: Plan) -> Result<Vec<Member>, String> {
        if plan.keys.len() > 256
            || !self.metadata.iter().any(|m| {
                m.name == member(&plan.group, ".zarray")
                    || m.name == member(&plan.group, "zarr.json")
            })
        {
            return Err("Invalid Zarr array or chunk count".into());
        }
        let mut chunks = Vec::new();
        for key in plan.keys {
            if !chunk_key(&key) {
                return Err("Invalid Zarr chunk key".into());
            }
            let name = member(&plan.group, &key);
            // A missing chunk means the array's declared fill value.
            if let Some(file) = self.optional(&name)? {
                chunks.push(Member {
                    name,
                    source: FileSource::capture_file(&file)?,
                });
            }
        }
        Ok(chunks)
    }

    fn snapshot(&self, chunks: &[Member], cancel: &AtomicBool) -> Result<NamedTempFile, String> {
        let mut temp = NamedTempFile::new().map_err(|e| e.to_string())?;
        let mut zip = ZipWriter::new(temp.as_file_mut());
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut remaining = 64_u64 << 20;
        for m in self.metadata.iter().chain(chunks) {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled Zarr read".into());
            }
            let size = m.source.observed_size();
            remaining = remaining
                .checked_sub(size)
                .ok_or("Zarr slice exceeds 64 MiB of stored data")?;
            let mut file = self
                .dir
                .open_reference(&m.name)
                .map_err(|e| e.to_string())?;
            m.source.check_file(&file)?;
            zip.start_file(&m.name, options)
                .map_err(|e| e.to_string())?;
            io::copy(&mut (&mut file).take(size), &mut zip).map_err(|e| e.to_string())?;
            m.source.check_file(&file)?;
        }
        zip.finish().map_err(|e| e.to_string())?;
        Ok(temp)
    }

    pub(super) fn decode(
        &self,
        cancel: &AtomicBool,
        decode: impl Fn(&File, &str) -> Result<Packet, String>,
    ) -> Result<Packet, String> {
        let mut packet = decode(self.snapshot(&[], cancel)?.as_file(), "plan")?;
        let mut chunks = vec![];
        if let Some(plan) = packet.plan.take() {
            chunks = self.chunks(plan)?;
            packet = decode(self.snapshot(&chunks, cancel)?.as_file(), "read")?;
        }
        for m in self.metadata.iter().chain(&chunks) {
            let file = self
                .dir
                .open_reference(&m.name)
                .map_err(|e| e.to_string())?;
            m.source.check_file(&file)?;
        }
        packet.limited |= self.limited;
        Ok(packet)
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.metadata.capacity() * size_of::<Member>()
            + self
                .metadata
                .iter()
                .map(|m| m.name.capacity() + m.source.path().as_os_str().len())
                .sum::<usize>()
    }
}

#[cfg(test)]
#[test]
fn only_index_keys_are_read() {
    for key in ["0", "c", "1.2.34", "c/45/2", "c.0.0.5"] {
        assert!(chunk_key(key));
    }
    for key in [
        "",
        "/0",
        "../../.env",
        "0/../0",
        "c//1",
        "1.2/",
        "zarr.json",
        "c/0.txt",
        "c/٠",
    ] {
        assert!(!chunk_key(key));
    }
}

#[cfg(test)]
#[test]
fn chunk_links_cannot_escape_the_retained_store() {
    use std::{fs, os::unix::fs::symlink};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data.zarr");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".zarray"), b"{}").unwrap();
    fs::write(temp.path().join("other"), b"outside").unwrap();
    symlink("../other", root.join("0")).unwrap();
    let dir = DocumentResources::in_directory(&root).unwrap();
    let store = Store::open(
        &dir.open_reference(".zarray").unwrap(),
        &dir,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(
        store
            .chunks(Plan {
                group: String::new(),
                keys: vec!["0".into()]
            })
            .is_err()
    );
    assert!(
        store
            .chunks(Plan {
                group: "../".into(),
                keys: vec!["0".into()]
            })
            .is_err()
    );
}
