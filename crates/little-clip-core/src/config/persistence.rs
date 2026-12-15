//! Atomic configuration publication without losing concurrent setting updates.
use std::{
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Read, Write},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::{Path, PathBuf},
};

fn anchor(path: &Path) -> io::Result<(File, PathBuf)> {
    // Preserve an existing symlink to a user's configuration file.
    let resolved = match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => fs::canonicalize(path)?,
        Ok(_) => path.to_owned(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => path.to_owned(),
        Err(error) => return Err(error),
    };
    let directory = resolved
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = resolved
        .file_name()
        .ok_or_else(|| io::Error::other("Missing configuration filename"))?;
    let held = crate::kernel_interface::create_content_directory(directory)?;
    let pinned = PathBuf::from(format!("/proc/self/fd/{}", held.as_raw_fd())).join(name);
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
    let (_directory, path) = anchor(path)?;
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

fn lock_config(path: &Path) -> io::Result<File> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .mode(0o600)
        .open(path.with_file_name(".little-screen-clip-config.lock"))?;
    if !lock.metadata()?.is_file() {
        return Err(io::Error::other(
            "Configuration lock must be a regular file",
        ));
    }
    lock.lock()?;

    Ok(lock)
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
    let (_directory, path) = anchor(path)?;
    let _lock = lock_config(&path)?;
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
