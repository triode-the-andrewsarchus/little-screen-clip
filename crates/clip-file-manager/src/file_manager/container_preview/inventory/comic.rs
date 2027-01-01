//! TAR, RAR and 7-Zip comics use the normal read-only archive inventory.
//! Keep ordinal lookup independent of the reader's natural page order.
use super::{ARCHIVE_ENTRIES, Child, Members, scan};
use std::{collections::BTreeMap, fs::File, io::Seek, path::Path, sync::atomic::AtomicBool};

pub(in crate::file_manager) struct Sequential {
    source: File,
    kind: &'static Path,
    ordinals: BTreeMap<String, usize>,
}

impl Sequential {
    pub fn load(mut source: File, path: &Path, token: &AtomicBool) -> Result<Self, String> {
        let kind = match path
            .extension()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("cbt") => Path::new("pages.tar"),
            Some("cbr") => Path::new("pages.rar"),
            Some("cb7") => Path::new("pages.7z"),
            _ => return Err("Unsupported comic type".into()),
        };
        let listing = scan(
            &mut source,
            kind,
            token,
            Members {
                display_limit: Some(ARCHIVE_ENTRIES),
                ..Default::default()
            },
        )?;
        if !listing.verified {
            return Err("Too many comic book members".into());
        }
        let ordinals = listing
            .children
            .into_iter()
            .filter_map(|entry| match entry {
                Child::Member {
                    name,
                    ordinal,
                    directory: false,
                    ..
                } => Some((name, ordinal)),
                _ => None,
            })
            .collect();
        Ok(Self {
            source,
            kind,
            ordinals,
        })
    }

    pub fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.ordinals.keys().cloned()
    }

    pub fn member(
        &mut self,
        name: &str,
        limit: usize,
        token: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        let ordinal = *self.ordinals.get(name).ok_or("Unknown comic member")?;
        self.source.rewind().map_err(|error| error.to_string())?;
        let listing = scan(
            &mut self.source,
            self.kind,
            token,
            Members {
                target: Some(ordinal),
                member_limit: Some(limit),
                display_limit: Some(0),
                ..Default::default()
            },
        )?;
        listing.payload.ok_or_else(|| "Missing comic member".into())
    }
}
