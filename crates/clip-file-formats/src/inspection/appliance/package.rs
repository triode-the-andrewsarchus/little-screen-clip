//! Seek across disk payloads. Bound bytes actually read as well as entries:
//! the tar reader can consume PAX/GNU metadata before returning the first entry.
use super::*;
use std::{
    collections::BTreeMap,
    io::{self, Seek, SeekFrom},
};

struct Headers<'a> {
    file: &'a File,
    remaining: usize,
    cancel: &'a AtomicBool,
}

impl Read for Headers<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("Appliance preview cancelled"));
        }
        if self.remaining == 0 {
            return Err(io::Error::other("OVA metadata exceeds the preview budget"));
        }
        let len = buf.len().min(self.remaining);
        let count = self.file.read(&mut buf[..len])?;
        self.remaining -= count;
        Ok(count)
    }
}

impl Seek for Headers<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

#[derive(Default)]
pub(super) struct Package {
    descriptor: String,
    files: BTreeMap<String, u64>,
}

impl Package {
    pub(super) fn scan(&mut self, file: &File, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        let length = file.metadata().map_err(|e| e.to_string())?.len();
        let mut archive = tar::Archive::new(Headers {
            file,
            remaining: 12 << 20,
            cancel,
        });
        let entries = archive.entries_with_seek().map_err(|e| e.to_string())?;
        let mut xml = None;
        for (index, entry) in entries.enumerate() {
            if index >= 4096 {
                return Err("OVA has too many members".into());
            }
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.header().entry_type().is_dir() {
                continue;
            }
            let path = self.record(&entry, length)?;
            if path
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ovf"))
            {
                if xml.is_some() {
                    return Err("Ambiguous OVA with multiple descriptors".into());
                }
                self.descriptor = path;
                xml = Some(descriptor(entry)?);
            }
        }
        xml.ok_or_else(|| "OVA has no OVF descriptor".into())
    }

    fn record(
        &mut self,
        entry: &tar::Entry<'_, Headers<'_>>,
        length: u64,
    ) -> Result<String, String> {
        if !entry.header().entry_type().is_file() {
            return Err("OVA contains a link or special entry".into());
        }
        if entry
            .raw_file_position()
            .checked_add(entry.size())
            .is_none_or(|end| end > length)
        {
            return Err("Truncated OVA member".into());
        }
        let raw = entry.path_bytes();
        let path = std::str::from_utf8(&raw)
            .map_err(|_| "Invalid OVA path")?
            .trim_start_matches("./");
        if path.len() > 4096
            || path.contains(['\\', '\0'])
            || path.split('/').any(|p| matches!(p, "" | "." | ".."))
        {
            return Err("Invalid OVA member path".into());
        }
        if self.files.insert(path.to_owned(), entry.size()).is_some() {
            return Err("Duplicate OVA member".into());
        }
        Ok(path.to_owned())
    }

    pub(super) fn reference(&self, href: &str, size: &str) -> String {
        if self.files.is_empty() {
            return "External reference · not opened".into();
        }
        let base = self.descriptor.rsplit_once('/').map_or("", |(dir, _)| dir);
        let decoded = percent_encoding::percent_decode_str(href).decode_utf8_lossy();
        let relative = decoded.trim_start_matches("./");
        let path = if base.is_empty() {
            relative.to_owned()
        } else {
            format!("{base}/{relative}")
        };
        match self.files.get(&path) {
            None => "Not in package".into(),
            Some(n) if size.parse::<u64>().is_ok_and(|declared| declared != *n) => {
                format!("Size mismatch · {n} bytes in package")
            }
            Some(n) => format!("In package · {}", format_size(*n)),
        }
    }

    pub(super) fn inventory(&self, diagram: &mut Diagram) -> Result<(), String> {
        if self.files.is_empty() {
            return Ok(());
        }
        diagram.sheet("Package")?;
        for (path, size) in &self.files {
            let kind = if *path == self.descriptor {
                "Descriptor"
            } else {
                "Package member"
            };
            diagram.node(
                path,
                kind,
                &format!("{} · {size} bytes", format_size(*size)),
                None,
                None,
            )?;
        }
        Ok(())
    }

    pub(super) fn sizes(&self) -> Vec<u64> {
        self.files.values().copied().collect()
    }

    pub(super) fn count(&self) -> usize {
        self.files.len()
    }
}
