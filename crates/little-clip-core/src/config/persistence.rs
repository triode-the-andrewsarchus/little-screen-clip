//! Atomic configuration publication without losing concurrent setting updates.
use crate::kernel_interface::{PinnedContentDir, create_content_directory};
use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

fn resolve_target(path: &Path) -> io::Result<PathBuf> {
    // Preserve an existing symlink to a user's configuration file.
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(path),
        Ok(_) => Ok(path.to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path.to_owned()),
        Err(error) => Err(error),
    }
}

fn anchor(
    path: &Path,
    pin: fn(&Path) -> io::Result<PinnedContentDir>,
) -> io::Result<(PinnedContentDir, PathBuf)> {
    let resolved = resolve_target(path)?;
    let directory = resolved
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = resolved
        .file_name()
        .ok_or_else(|| io::Error::other("Missing configuration filename"))?;
    let held = pin(directory)?;
    let pinned = held.anchor().join(name);
    Ok((held, pinned))
}

fn stage(
    path: &Path,
    text: &str,
    permissions: Option<Permissions>,
) -> io::Result<tempfile::NamedTempFile> {
    let mut temp = tempfile::NamedTempFile::new_in(
        path.parent()
            .expect("anchored configuration path has a parent"),
    )?;
    if let Some(permissions) = permissions {
        temp.as_file().set_permissions(permissions)?;
    }
    temp.write_all(text.as_bytes())?;
    temp.as_file().sync_all()?;
    Ok(temp)
}

pub(super) fn write_template(path: &Path, text: &str) -> io::Result<bool> {
    let (_directory, path) = anchor(path, create_content_directory)?;
    match stage(&path, text, None)?.persist_noclobber(&path) {
        Ok(_) => Ok(true),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error.error),
    }
}

pub(super) fn save_settings(
    path: &Path,
    settings: &[(&str, &str, toml::Value)],
) -> Result<(), Box<dyn std::error::Error>> {
    edit(path, |document| {
        for (table, setting, value) in settings {
            super::update_setting(document, table, setting, value)?;
        }
        Ok(())
    })
}

/// Resolve once and hold the same directory through locking and publication.
/// Drive edits require an existing parent. First-run settings may create one.
pub(super) fn lock_config(
    path: &Path,
    pin: fn(&Path) -> io::Result<PinnedContentDir>,
) -> io::Result<(PinnedContentDir, PathBuf, File)> {
    let (directory, pinned) = anchor(path, pin)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .mode(0o600)
        .open(directory.anchor().join(".little-screen-clip-config.lock"))?;
    if !lock.metadata()?.is_file() {
        return Err(io::Error::other(
            "Configuration lock must be a regular file",
        ));
    }
    lock.lock()?;

    Ok((directory, pinned, lock))
}

/// Preserve the revision along with the text when a drive job may race
/// external editors. A dangling symlink is an occupied configuration path.
pub(super) fn guarded_snapshot(
    path: &Path,
) -> io::Result<Option<(Vec<u8>, crate::file_source::FileSource)>> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            crate::file_source::read_file_snapshot_with_source(path, 16 * 1024 * 1024).map(Some)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_for_update(path: &Path) -> io::Result<(String, Option<Permissions>)> {
    let mut text = String::new();
    let permissions = match crate::kernel_interface::open_content(path, false) {
        Ok(mut file) => {
            file.read_to_string(&mut text)?;
            Some(file.metadata()?.permissions())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    Ok((text, permissions))
}

pub(super) fn edit(
    path: &Path,
    apply: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<(), Box<dyn std::error::Error>>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (_directory, path, _lock) = lock_config(path, create_content_directory)?;
    let (text, permissions) = read_for_update(&path)?;
    let mut document = text.parse::<toml_edit::DocumentMut>()?;
    apply(&mut document)?;
    let current = document.to_string();
    let _: toml::Value = toml::from_str(&current)?;
    stage(&path, &current, permissions)?.persist(&path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_updates_keep_all_values_and_existing_comments() {
        let scratch = tempfile::tempdir().unwrap();
        let path = scratch.path().join("new/config.toml");
        assert!(
            write_template(&path, "# existing comment\n[display]\nrotate_180 = true\n").unwrap()
        );
        assert!(!write_template(&path, "").unwrap());
        std::thread::scope(|scope| {
            for key in ["first", "second", "third"] {
                let path = &path;
                scope.spawn(move || save_settings(path, &[("display", key, true.into())]).unwrap());
            }
        });
        let text = fs::read_to_string(&path).unwrap();
        let parsed: toml::Value = toml::from_str(&text).unwrap();
        assert!(text.contains("# existing comment"));
        for key in ["rotate_180", "first", "second", "third"] {
            assert_eq!(parsed["display"][key].as_bool(), Some(true));
        }
    }
}
