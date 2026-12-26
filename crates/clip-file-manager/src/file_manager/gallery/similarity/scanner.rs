//! Safe recursive directory traversal for image files.
use little_clip_core::drives::index_excluded;
use little_clip_core::kernel_interface::{Kind, classify_handle, pin};
use rustix::fs::{Mode, OFlags, ResolveFlags, openat2};
use std::{
    collections::HashSet,
    fs::File,
    os::fd::AsRawFd,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use super::super::super::filesystem::{Entry, read_entry};

/// Hard safety ceiling on photos loaded by a recursive scan, regardless of config.
pub(super) const HARD_MAX_PHOTOS: usize = 24_000;
/// Hard safety ceiling on distinct directories visited by a recursive scan.
const HARD_MAX_DIRS: usize = 50_000;

/// Recursively scans a directory for image files.
///
/// Avoids symlink cycles, bind mount recursion, and kernel filesystems. Returns early
/// with collected entries if `cancelled` is set or if `photo_limit` is reached.
pub fn scan_recursive_photos(
    root: &Path,
    observed_object: Option<(u64, u64)>,
    show_hidden: bool,
    photo_limit: usize,
    max_depth: usize,
    cancelled: &AtomicBool,
) -> Vec<Entry> {
    if index_excluded(root) {
        return Vec::new();
    }
    let effective_limit = photo_limit.min(HARD_MAX_PHOTOS);
    let Ok(anchor) = pin(root, false) else {
        return Vec::new();
    };
    let Some(anchor_object) = directory_object(&anchor) else {
        return Vec::new();
    };
    if observed_object.is_some_and(|observed| observed != anchor_object) {
        return Vec::new();
    }

    let mut visited = HashSet::new();
    let mut directories = vec![(PathBuf::from("."), 0)];
    let mut results = Vec::new();

    while let Some((relative, depth)) = directories.pop() {
        if cancelled.load(Ordering::Relaxed)
            || results.len() >= effective_limit
            || visited.len() >= HARD_MAX_DIRS
        {
            break;
        }
        if index_excluded(&root.join(&relative)) {
            continue;
        }
        let Some(directory) = scan_directory(&anchor, &relative, &mut visited) else {
            continue;
        };
        let Ok(reader) = std::fs::read_dir(format!("/proc/self/fd/{}", directory.as_raw_fd()))
        else {
            continue;
        };
        for child in reader.flatten() {
            if cancelled.load(Ordering::Relaxed) || results.len() >= effective_limit {
                break;
            }
            let Some((child, kind)) = visible_child(child, show_hidden) else {
                continue;
            };
            let relative_child = relative.join(child.file_name());
            if kind.is_dir()
                && depth < max_depth
                && visited.len() + directories.len() < HARD_MAX_DIRS
            {
                directories.push((relative_child, depth + 1));
            } else if kind.is_file()
                && let Some(photo) = admitted_photo(child, root, &relative_child)
            {
                results.push(photo);
            }
        }
    }
    let current = pin(root, false).ok().as_ref().and_then(directory_object);
    if current != Some(anchor_object) {
        results.clear();
    }
    results
}

fn visible_child(
    child: std::fs::DirEntry,
    show_hidden: bool,
) -> Option<(std::fs::DirEntry, std::fs::FileType)> {
    if !show_hidden && child.file_name().as_encoded_bytes().starts_with(b".") {
        return None;
    }
    let kind = child.file_type().ok()?;
    (!kind.is_symlink()).then_some((child, kind))
}

fn admitted_photo(child: std::fs::DirEntry, root: &Path, relative: &Path) -> Option<Entry> {
    let path = root.join(relative.strip_prefix(".").unwrap_or(relative));
    if index_excluded(&path) {
        return None;
    }
    let mut entry = read_entry(child, false);
    entry.path = path;
    (!entry.symlink && entry.is_photo()).then_some(entry)
}

fn directory_object(directory: &File) -> Option<(u64, u64)> {
    let metadata = directory.metadata().ok()?;
    metadata.is_dir().then(|| (metadata.dev(), metadata.ino()))
}

fn scan_directory(
    anchor: &File,
    relative: &Path,
    visited: &mut HashSet<(u64, u64)>,
) -> Option<File> {
    let directory = File::from(
        openat2(
            anchor,
            relative,
            OFlags::PATH | OFlags::CLOEXEC | OFlags::DIRECTORY,
            Mode::empty(),
            ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS,
        )
        .ok()?,
    );
    if classify_handle(&directory).ok()? != Kind::Content {
        return None;
    }
    visited
        .insert(directory_object(&directory)?)
        .then_some(directory)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_TEST_DIRECTORY_DEPTH: usize = 16;

    fn scan(
        root: &Path,
        show_hidden: bool,
        photo_limit: usize,
        max_depth: usize,
        cancelled: &AtomicBool,
    ) -> Vec<Entry> {
        scan_recursive_photos(root, None, show_hidden, photo_limit, max_depth, cancelled)
    }

    #[test]
    fn recursive_scan_does_not_follow_directory_aliases() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("outside.jpg"), b"outside").unwrap();
        std::os::unix::fs::symlink(outside.path(), folder.path().join("redirect")).unwrap();
        std::os::unix::fs::symlink("/proc", folder.path().join("kernel")).unwrap();
        let nested = folder.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        std::fs::write(nested.join("visible.jpg"), b"fixture").unwrap();

        let photos = scan(folder.path(), false, 10, 5, &AtomicBool::new(false));
        assert_eq!(photos.len(), 1);
        assert_eq!(photos[0].path, nested.join("visible.jpg"));
        assert!(
            scan(
                &folder.path().join("redirect"),
                false,
                10,
                5,
                &AtomicBool::new(false)
            )
            .is_empty()
        );
    }

    #[test]
    fn queued_scan_does_not_adopt_a_replacement_root() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("root");
        std::fs::create_dir(&root).unwrap();
        let original = directory_object(&pin(&root, false).unwrap()).unwrap();
        std::fs::rename(&root, folder.path().join("original")).unwrap();
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("replacement.jpg"), b"fixture").unwrap();
        assert!(
            scan_recursive_photos(&root, Some(original), false, 10, 5, &AtomicBool::new(false))
                .is_empty()
        );
    }

    #[test]
    fn recursive_scanner_skips_over_depth_branches_without_abandoning_siblings() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();

        // Branch A: shallow sibling with an image
        let branch_a = root.join("branch_a");
        std::fs::create_dir_all(&branch_a).unwrap();
        std::fs::write(branch_a.join("photo_a.jpg"), b"fake_jpeg").unwrap();

        // Branch B: deep branch exceeding the default configured depth.
        let mut deep = root.join("branch_b");
        for i in 0..=DEFAULT_TEST_DIRECTORY_DEPTH + 2 {
            deep = deep.join(format!("depth_{i}"));
        }
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("deep_photo.jpg"), b"fake_jpeg").unwrap();

        // Branch C: another shallow sibling with an image
        let branch_c = root.join("branch_c");
        std::fs::create_dir_all(&branch_c).unwrap();
        std::fs::write(branch_c.join("photo_c.png"), b"fake_png").unwrap();

        let cancelled = AtomicBool::new(false);
        let photos = scan(
            root,
            false,
            10_000,
            DEFAULT_TEST_DIRECTORY_DEPTH,
            &cancelled,
        );

        let names: Vec<String> = photos.into_iter().map(|e| e.name).collect();
        assert!(names.contains(&"photo_a.jpg".to_string()));
        assert!(names.contains(&"photo_c.png".to_string()));
        assert!(!names.contains(&"deep_photo.jpg".to_string()));
    }

    #[test]
    fn recursive_scanner_respects_hidden_toggle() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();

        std::fs::write(root.join("visible.jpg"), b"fake_jpeg").unwrap();
        std::fs::write(root.join(".hidden.jpg"), b"fake_jpeg").unwrap();

        let cancelled = AtomicBool::new(false);
        let without_hidden = scan(
            root,
            false,
            10_000,
            DEFAULT_TEST_DIRECTORY_DEPTH,
            &cancelled,
        );
        assert_eq!(without_hidden.len(), 1);
        assert_eq!(without_hidden[0].name, "visible.jpg");

        let with_hidden = scan(root, true, 10_000, DEFAULT_TEST_DIRECTORY_DEPTH, &cancelled);
        assert_eq!(with_hidden.len(), 2);
    }

    #[test]
    fn recursive_scanner_stops_at_configured_photo_limit() {
        let temp = tempfile::tempdir().unwrap();
        for index in 0..5 {
            std::fs::write(temp.path().join(format!("photo_{index}.jpg")), b"fixture").unwrap();
        }

        let photos = scan(
            temp.path(),
            false,
            3,
            DEFAULT_TEST_DIRECTORY_DEPTH,
            &AtomicBool::new(false),
        );
        assert_eq!(photos.len(), 3);
    }

    #[test]
    fn recursive_scanner_respects_configured_max_depth() {
        let temp = tempfile::tempdir().unwrap();
        let nested = temp.path().join("one").join("two").join("three");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("photo.jpg"), b"fixture").unwrap();

        let shallow = scan(temp.path(), false, 10, 2, &AtomicBool::new(false));
        assert!(shallow.is_empty());
        let deep = scan(temp.path(), false, 10, 3, &AtomicBool::new(false));
        assert_eq!(deep.len(), 1);
    }
    #[test]
    fn drive_no_index_policy_prunes_photo_subtrees_before_discovery() {
        use crate::file_manager::tests::{with_drive_policy, write_drive_policy};
        with_drive_policy(|view| {
            // A final symlink is never a scan root. Exercise a real child
            // reached through the alias, just as browsing a subfolder does.
            let album = view.join("album");
            std::fs::create_dir(&album).unwrap();
            let root = album.as_path();
            let excluded = root.join("excluded");
            std::fs::create_dir(&excluded).unwrap();
            std::fs::write(excluded.join("hidden.jpg"), b"fixture").unwrap();
            std::fs::write(root.join("visible.jpg"), b"fixture").unwrap();
            for (target, alias) in [
                (excluded.clone(), root.join("directory-alias")),
                (excluded.join("hidden.jpg"), root.join("file-alias.jpg")),
            ] {
                if let Err(error) = std::os::unix::fs::symlink(target, &alias) {
                    assert!(
                        std::env::var_os("LITTLE_CLIP_POLICY_DAEMON_TEST").is_some()
                            && matches!(error.raw_os_error(), Some(libc::EPERM | libc::EOPNOTSUPP)),
                        "Unexpected alias creation failure: {error}"
                    );
                    eprintln!("NATIVE_CONSUMER_SYMLINK_UNAVAILABLE={alias:?}: {error}");
                }
            }
            write_drive_policy(vec![excluded.clone()]);
            let photos = scan(root, true, 10, 5, &AtomicBool::new(false));
            assert_eq!(photos.len(), 1);
            assert_eq!(photos[0].name, "visible.jpg");
            assert!(scan(&excluded, true, 10, 5, &AtomicBool::new(false)).is_empty());
            write_drive_policy(vec![]);
            assert_eq!(scan(root, true, 10, 5, &AtomicBool::new(false)).len(), 2);
        });
    }
}
