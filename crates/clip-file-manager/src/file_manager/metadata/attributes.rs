//! Extra file columns are opt-in. Read link metadata without opening a target.
//! Every request uses a per-listing lookup shared by the bounded I/O jobs.
use super::{Choices, Entry, Field, ResultSummary, Summary, eligible, read, sorting};
use little_clip_core::{
    file_inventory::identity, file_source, mount_inventory, path_address::display_path,
};
use std::{
    collections::HashMap,
    fs,
    os::unix::fs::MetadataExt,
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Default)]
pub(super) struct Lookup {
    users: OnceLock<HashMap<u32, String>>,
    groups: OnceLock<HashMap<u32, String>>,
    mounts: OnceLock<Vec<mount_inventory::Mount>>,
}

impl Lookup {
    pub(super) fn read(
        &self,
        entry: &Entry,
        choices: &Choices,
        cancel: &AtomicBool,
    ) -> ResultSummary {
        let regular = eligible(entry);
        let result = if regular {
            read::with_choices(entry, choices, cancel)
        } else {
            Ok(Summary::default())
        };
        let family = result
            .as_ref()
            .ok()
            .and_then(|s| s.family)
            .unwrap_or_else(|| sorting::family(entry));
        if !choices.has_attributes(family) {
            return result;
        }
        // A corrupt header does not invalidate an independently verified mode or inode.
        let mut out = result.unwrap_or_default();
        let meta = link_stat(entry)?;
        for &key in Field::UNIVERSAL {
            if choices.enabled(family, key) {
                self.attribute(key, entry, &meta, cancel, &mut out);
            }
        }
        if cancel.load(Ordering::Relaxed) {
            return Err("File attribute read cancelled".into());
        }
        link_stat(entry)?;
        Ok(out)
    }

    fn attribute(
        &self,
        field: Field,
        entry: &Entry,
        meta: &fs::Metadata,
        cancel: &AtomicBool,
        out: &mut Summary,
    ) {
        match field {
            Field::Birth => {
                if let Ok(t) = meta.created() {
                    out.timestamp(field, t.into())
                }
            }
            Field::Accessed => {
                if let Ok(t) = meta.accessed() {
                    out.timestamp(field, t.into())
                }
            }
            Field::Changed => {
                if let Some(t) =
                    chrono::DateTime::from_timestamp(meta.ctime(), meta.ctime_nsec() as u32)
                {
                    out.timestamp(field, t)
                }
            }
            Field::Permissions => {
                let mode = meta.mode() & 0o7777;
                out.amount(field, mode.into(), format!("{mode:04o}"))
            }
            Field::Owner => account(out, field, meta.uid(), &self.users, "/etc/passwd"),
            Field::Group => account(out, field, meta.gid(), &self.groups, "/etc/group"),
            Field::Inode => out.number(field, meta.ino()),
            Field::Device => out.number(field, meta.dev()),
            Field::HardLinks => out.number(field, meta.nlink()),
            Field::Hidden => out.flag(field, entry.hidden),
            Field::ReadOnly => out.flag(field, meta.permissions().readonly()),
            Field::Symlink => link(entry, out),
            Field::Mount => self.mount(entry, meta, out),
            Field::Sha256 => checksum(entry, cancel, out),
            _ => {}
        }
    }
    fn mount(&self, entry: &Entry, meta: &fs::Metadata, out: &mut Summary) {
        let mounts = self
            .mounts
            .get_or_init(|| mount_inventory::inventory().unwrap_or_default());
        if let Some(m) = mounts
            .iter()
            .filter(|m| m.device == meta.dev() && entry.path.starts_with(&m.target))
            .max_by_key(|m| m.target.as_os_str().len())
        {
            out.text(Field::Mount, display_path(&m.target));
        }
    }
}

fn link_stat(entry: &Entry) -> Result<fs::Metadata, String> {
    let meta = fs::symlink_metadata(&entry.path).map_err(|e| e.to_string())?;
    if Some(identity(&meta)) != entry.identity {
        return Err("Entry changed since enumeration".into());
    }
    Ok(meta)
}

fn link(entry: &Entry, out: &mut Summary) {
    if !entry.symlink {
        out.text(Field::Symlink, "No");
        return;
    }
    let status = match fs::metadata(&entry.path) {
        Ok(_) => "Valid",
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => "Broken",
        Err(_) => "Inaccessible",
    };
    let target = fs::read_link(&entry.path)
        .map(|p| display_path(&p))
        .unwrap_or_default();
    out.text(Field::Symlink, format!("{status} → {target}"));
}

fn checksum(entry: &Entry, cancel: &AtomicBool, out: &mut Summary) {
    if !entry.regular_file
        || entry.symlink
        || entry.system.is_some()
        || entry.size_bytes > 256 << 20
    {
        return;
    }
    if let Ok((file, source)) = file_source::ReadCheck::default().open(&entry.path, None, cancel)
        && file.metadata().ok().map(|m| identity(&m)) == entry.identity
        && let Ok(hash) = source.sha256(&file, cancel, Duration::from_secs(9))
    {
        out.text(Field::Sha256, hash);
    }
}

// Local names only. Unknown IDs remain sortable without an NSS/network lookup.
fn account(
    out: &mut Summary,
    field: Field,
    id: u32,
    cache: &OnceLock<HashMap<u32, String>>,
    path: &str,
) {
    let index = cache.get_or_init(|| {
        let data =
            file_source::read_file_bytes(Path::new(path), 1 << 20, true, false).unwrap_or_default();
        String::from_utf8_lossy(&data)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                Some((fields.nth(1)?.parse().ok()?, name.to_owned()))
            })
            .collect()
    });
    let label = index
        .get(&id)
        .map_or_else(|| id.to_string(), |s| format!("{s} ({id})"));
    out.amount(field, u64::from(id), label);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_manager::metadata::ColumnEdit;

    #[test]
    fn opting_into_analysis_alone_preserves_reader_errors() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("broken.dcm"), "truncated").unwrap();
        let file = fs::read_dir(dir.path()).unwrap().next().unwrap().unwrap();
        let entry = little_clip_core::file_inventory::read_entry(file, false);
        let family = sorting::family(&entry);
        assert!(family.fields().contains(&Field::PatientId));
        let lookup = Lookup::default();
        let cancel = AtomicBool::new(false);
        let mut choices = Choices::default();
        choices.edit(family, ColumnEdit::Show(Field::PatientId, true));
        assert!(lookup.read(&entry, &choices, &cancel).is_err());
        choices.edit(family, ColumnEdit::Show(Field::Permissions, true));
        let got = lookup.read(&entry, &choices, &cancel).unwrap();
        assert!(!got.cell(Field::Permissions).is_empty());
        assert!(got.cell(Field::PatientId).is_empty());
    }

    #[test]
    fn filesystem_columns_do_not_require_a_reader_or_follow_a_link_for_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(".sample");
        fs::write(&file, "abc").unwrap();
        fs::hard_link(&file, dir.path().join("second")).unwrap();
        std::os::unix::fs::symlink(&file, dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink("missing", dir.path().join("broken")).unwrap();
        let lookup = Lookup::default();
        let cancel = AtomicBool::new(false);
        for item in fs::read_dir(dir.path()).unwrap() {
            let entry = little_clip_core::file_inventory::read_entry(item.unwrap(), false);
            let mut choices = Choices::default();
            for &field in Field::UNIVERSAL {
                choices.edit(sorting::family(&entry), ColumnEdit::Show(field, true));
            }
            let got = lookup.read(&entry, &choices, &cancel).unwrap();
            assert!(!got.cell(Field::Owner).is_empty());
            if entry.symlink {
                assert!(got.cell(Field::Sha256).is_empty());
                assert_eq!(
                    got.cell(Field::Symlink).starts_with("Broken"),
                    entry.name == "broken"
                );
            } else {
                assert_eq!(
                    got.cell(Field::Sha256),
                    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                );
                assert_eq!(got.cell(Field::HardLinks), "2");
                assert_eq!(
                    got.cell(Field::Hidden) == "Yes",
                    entry.name.starts_with('.')
                );
            }
        }
    }
}
