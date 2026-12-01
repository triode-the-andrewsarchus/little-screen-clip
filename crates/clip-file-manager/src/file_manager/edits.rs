//! Atomic naming operations. Never fall back to an overwriting rename.

use std::ffi::{CString, OsString};
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use super::{BackgroundJobs, FileManager, JobError, Navigation, display_path};
use crate::icons::Icon;

#[derive(Clone, Debug)]
pub(super) enum NamingAction {
    Folder,
    File,
    Rename(PathBuf),
    Content(super::content::Content),
}

impl NamingAction {
    pub(super) fn title(&self) -> &'static str {
        match self {
            Self::Folder => "New folder",
            Self::File => "New empty file",
            Self::Rename(_) => "Rename",
            Self::Content(_) => "Create from clipboard",
        }
    }
}

pub(super) struct NameDialog {
    pub action: NamingAction,
    pub parent: PathBuf,
    pub name: String,
    pub error: Option<String>,
    pub focus: bool,
    source_guard: Option<super::search::SourceGuard>,
}

#[derive(Clone)]
struct NamingOperation {
    action: NamingAction,
    parent: PathBuf,
    name: OsString,
    selection_revision: u64,
    source_guard: Option<super::search::SourceGuard>,
}

struct PendingEdit {
    operation: NamingOperation,
    admission: super::system_route::Admission,
    receiver: Option<mpsc::Receiver<Result<Result<PathBuf, String>, JobError>>>,
}

pub(super) struct EditReport {
    pub text: String,
    pub failed: bool,
}

#[derive(Default)]
pub(super) struct EditState {
    pub dialog: Option<NameDialog>,
    pending: Option<PendingEdit>,
    refresh_parent: Option<PathBuf>,
    pub report: Option<EditReport>,
}

impl FileManager {
    pub(super) fn edit_busy(&self) -> bool {
        self.edits.pending.is_some()
    }

    pub(super) fn can_edit(&self) -> bool {
        self.archive_context().is_none()
            && !self.archives.busy()
            && !self.search.has_offline_results()
            && self
                .directory
                .as_ref()
                .is_some_and(|directory| !directory.system)
            && self.pending.is_none()
            && !self.filesystem_busy()
            && self.edits.dialog.is_none()
    }

    pub(super) fn begin_naming(&mut self, action: NamingAction) {
        if !self.can_edit() {
            return;
        }
        let name = match &action {
            NamingAction::Folder => "New folder".into(),
            NamingAction::File => "New file.txt".into(),
            NamingAction::Rename(source) => {
                display_path(Path::new(source.file_name().unwrap_or_default()))
            }
            NamingAction::Content(content) => content.default_name(),
        };
        let source_guard = match &action {
            NamingAction::Rename(source) => self.search_source_guard(source),
            _ => None,
        };
        let parent = match &action {
            NamingAction::Rename(source) => source.parent().unwrap_or(self.path()).to_path_buf(),
            _ => self.path().to_path_buf(),
        };
        self.edits.dialog = Some(NameDialog {
            action,
            parent,
            name,
            error: None,
            focus: true,
            source_guard,
        });
    }

    pub(super) fn begin_rename(&mut self) {
        if self.selection_count() == 1
            && self.selection_is_mutable()
            && let Some(source) = self
                .location()
                .and_then(|location| location.selection.first())
                .cloned()
        {
            self.begin_naming(NamingAction::Rename(source));
        }
    }

    pub(super) fn name_content(&mut self, content: super::content::Content, parent: PathBuf) {
        if self.edits.dialog.is_some() || self.edit_busy() {
            let text = "Finish the current naming operation before pasting content.".to_string();
            self.set_status(Icon::Alert, text.clone(), true);
            self.edits.report = Some(EditReport { text, failed: true });
            return;
        }
        self.edits.dialog = Some(NameDialog {
            name: content.default_name(),
            action: NamingAction::Content(content),
            source_guard: None,
            parent,
            error: None,
            focus: true,
        });
    }

    pub(super) fn submit_naming(&mut self) {
        let Some(dialog) = &mut self.edits.dialog else {
            return;
        };
        let name = match parse_name(&dialog.name) {
            Ok(name) => name,
            Err(error) => {
                dialog.error = Some(error);
                return;
            }
        };
        // Renaming to the identical byte sequence is a genuine no-op.
        if let NamingAction::Rename(source) = &dialog.action
            && source.file_name() == Some(name.as_os_str())
        {
            self.edits.dialog = None;
            return;
        }
        self.edits.pending = Some(PendingEdit {
            operation: NamingOperation {
                action: dialog.action.clone(),
                parent: dialog.parent.clone(),
                name,
                selection_revision: self.selection_revision,
                source_guard: dialog.source_guard.clone(),
            },
            receiver: None,
            admission: super::system_route::Admission::default(),
        });
        self.edits.dialog = None;
        self.edits.report = None;
    }

    pub(super) fn tick_edits(&mut self, jobs: &BackgroundJobs) {
        if self.transfers.mutation_running() {
            return;
        }
        if let Some(pending) = &mut self.edits.pending {
            let operation = pending.operation.clone();
            match pending.admission.poll(jobs, move || operation.preflight()) {
                Ok(false) => return,
                Ok(true) => {}
                Err(error) => {
                    let pending = self.edits.pending.take().expect("failed admission");
                    self.finish_edit(pending.operation, Err(error));
                    return;
                }
            }
            if pending.receiver.is_none() {
                let operation = pending.operation.clone();
                // A post-operation timeout would discard the result of a mutation
                // that already happened. Preserve completion and never auto-retry it.
                let (_, receiver) = jobs.submit(Duration::MAX, move || operation.execute());
                pending.receiver = Some(receiver);
            }
            match pending
                .receiver
                .as_ref()
                .expect("submitted edit")
                .try_recv()
            {
                Ok(Err(JobError::QueueFull)) => pending.receiver = None,
                Ok(result) => {
                    let pending = self
                        .edits
                        .pending
                        .take()
                        .expect("edit completion has an operation");
                    let result = result.unwrap_or_else(|error| {
                        Err(format!(
                            "Completion unavailable ({error}); inspect the folder before retrying"
                        ))
                    });
                    self.finish_edit(pending.operation, result);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    let pending = self
                        .edits
                        .pending
                        .take()
                        .expect("disconnected edit has an operation");
                    self.finish_edit(
                        pending.operation,
                        Err("Worker disconnected; inspect the folder before retrying".into()),
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && let Some(parent) = self.edits.refresh_parent.take()
            && parent == self.path()
        {
            self.navigate(parent, Navigation::Refresh);
        }
    }

    fn finish_edit(&mut self, operation: NamingOperation, result: Result<PathBuf, String>) {
        let title = operation.action.title();
        self.tree.refresh(operation.parent.clone());
        self.edits.refresh_parent = Some(operation.parent.clone());
        match result {
            Ok(path) => {
                if let NamingAction::Rename(source) = &operation.action {
                    self.follow_rename(source, &path);
                } else if self.path() == operation.parent
                    && self.selection_revision == operation.selection_revision
                {
                    self.select(path.clone());
                }
                let text = format!("{title}: {}", display_path(&path));
                self.set_status(Icon::Folder, text.clone(), false);
                self.edits.report = Some(EditReport {
                    text,
                    failed: false,
                });
            }
            Err(error) => {
                let text = format!("{title} failed: {error}");
                self.set_status(Icon::Alert, text.clone(), true);
                self.edits.report = Some(EditReport { text, failed: true });
                // Keep the captured destination and proposed name available for
                // correction. A failed filesystem operation is never retried automatically.
                self.edits.dialog = Some(NameDialog {
                    source_guard: operation.source_guard,
                    action: operation.action,
                    parent: operation.parent,
                    name: display_path(Path::new(&operation.name)),
                    error: Some(error),
                    focus: true,
                });
            }
        }
    }

    pub(super) fn follow_rename(&mut self, source: &Path, destination: &Path) {
        for location in &mut self.history {
            relocate(&mut location.path, source, destination);
            for selection in std::iter::once(&mut location.selection).chain(
                location
                    .selection_undo
                    .iter_mut()
                    .map(|snapshot| &mut snapshot.paths),
            ) {
                *selection = std::mem::take(selection)
                    .into_iter()
                    .map(|mut path| {
                        relocate(&mut path, source, destination);
                        path
                    })
                    .collect();
            }
            for path in [&mut location.selected, &mut location.anchor]
                .into_iter()
                .chain(
                    location
                        .selection_undo
                        .iter_mut()
                        .flat_map(|snapshot| [&mut snapshot.selected, &mut snapshot.anchor]),
                )
                .flatten()
            {
                relocate(path, source, destination);
            }
        }
        if let Some(directory) = &mut self.directory {
            relocate(&mut directory.path, source, destination);
            for entry in &mut directory.entries {
                if entry.path == source {
                    entry.name =
                        display_path(Path::new(destination.file_name().unwrap_or_default()));
                }
                relocate(&mut entry.path, source, destination);
            }
        }
        if let Some(request) = &mut self.pending
            && relocate(&mut request.path, source, destination)
        {
            request.job = None; // Reject a read of the old directory identity.
        }
        if let Some((path, _)) = &mut self.failed {
            relocate(path, source, destination);
        }
        let current = self.path().to_path_buf();
        if current.starts_with(destination) {
            self.edits.refresh_parent = Some(current.clone());
        }
        self.tree.reveal(&current);
        if !self.address_editing {
            self.address = display_path(&current);
        }
    }
}

pub(super) use little_clip_core::path_address::decode_file_name as parse_name;

impl NamingOperation {
    fn preflight(&self) -> Result<(), String> {
        if let Some(guard) = &self.source_guard {
            guard.check(&std::sync::atomic::AtomicBool::new(false))?;
        }
        little_clip_core::kernel_interface::require_content(&self.parent)
            .map_err(|e| e.to_string())?;
        if let NamingAction::Rename(source) = &self.action {
            if source.parent() != Some(self.parent.as_path()) {
                return Err("Rename source is outside the captured folder".into());
            }
            super::system_route::tree(source, &std::sync::atomic::AtomicBool::new(false))?;
        }
        Ok(())
    }

    fn stage_content(
        &self,
        content: &super::content::Content,
        directory: &std::fs::File,
    ) -> Result<PathBuf, String> {
        // Keep both directories anchored until staging cleanup and installation finish.
        let parent = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        let staging = tempfile::Builder::new()
            .prefix(".little-clip-copy-")
            .tempdir_in(&parent)
            .map_err(|e| e.to_string())?;
        let stage = little_clip_core::kernel_interface::pin(staging.path(), false)
            .map_err(|e| e.to_string())?;
        if !stage.metadata().map_err(|e| e.to_string())?.is_dir()
            || little_clip_core::kernel_interface::classify_handle(&stage)
                .map_err(|e| e.to_string())?
                .protected()
        {
            return Err("Captured-content staging directory changed or is protected".into());
        }
        let staged = PathBuf::from(format!("/proc/self/fd/{}", stage.as_raw_fd())).join("content");
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staged)
            .map_err(|e| e.to_string())?;
        file.write_all(&content.bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        let target = self.parent.join(&self.name);
        super::filesystem::rename_at_noreplace(
            stage.as_raw_fd(),
            std::ffi::OsStr::new("content"),
            directory.as_raw_fd(),
            &self.name,
        )
        .map_err(|e| e.to_string())?;
        Ok(target)
    }

    fn execute(&self) -> Result<PathBuf, String> {
        let directory = little_clip_core::kernel_interface::pin_content_directory(&self.parent)
            .map_err(|e| e.to_string())?;
        self.execute_in(&directory)
    }

    fn execute_in(&self, directory: &std::fs::File) -> Result<PathBuf, String> {
        self.preflight()?;
        if let NamingAction::Content(content) = &self.action {
            return self.stage_content(content, directory);
        }
        let name = CString::new(self.name.as_bytes()).map_err(|error| error.to_string())?;
        let fd = directory.as_raw_fd();
        let result = match &self.action {
            NamingAction::Folder => rustix::fs::mkdirat(
                directory,
                name.as_c_str(),
                rustix::fs::Mode::from_raw_mode(0o777),
            )
            .map_err(std::io::Error::from),
            NamingAction::File => rustix::fs::openat(
                directory,
                name.as_c_str(),
                rustix::fs::OFlags::WRONLY
                    | rustix::fs::OFlags::CREATE
                    | rustix::fs::OFlags::EXCL
                    | rustix::fs::OFlags::CLOEXEC,
                rustix::fs::Mode::from_raw_mode(0o666),
            )
            .map(drop)
            .map_err(std::io::Error::from),
            NamingAction::Rename(source) => {
                if source.parent() != Some(self.parent.as_path()) {
                    return Err("Rename source is outside the captured folder".into());
                }
                let source_name = source.file_name().ok_or("Missing source name")?;
                let anchored_source =
                    PathBuf::from(format!("/proc/self/fd/{fd}")).join(source_name);
                super::system_route::tree(
                    &anchored_source,
                    &std::sync::atomic::AtomicBool::new(false),
                )?;
                super::filesystem::rename_at_noreplace(fd, source_name, fd, &self.name)
                    .map_err(|e| e.to_string())?;
                Ok(())
            }
            NamingAction::Content(_) => unreachable!("content is staged above"),
        };
        result.map_err(|error| error.to_string())?;
        let destination = self.parent.join(&self.name);
        if let NamingAction::Rename(source) = &self.action
            && let Err(error) = super::photo_ratings::relocate(source, &destination)
        {
            tracing::warn!(%error, "File renamed; photo rating could not be relocated");
        }
        Ok(destination)
    }
}

/// File-backed studios use the same naming validation and no-overwrite installation as Files.
pub(super) fn rename_file(
    path: &Path,
    name: &str,
    expected: &crate::file_source::FileSource,
) -> Result<(PathBuf, crate::file_source::FileSource), String> {
    let operation = NamingOperation {
        action: NamingAction::Rename(path.into()),
        parent: path.parent().ok_or("Missing parent")?.into(),
        name: parse_name(name)?,
        selection_revision: 0,
        source_guard: None,
    };
    operation.preflight()?;
    let directory = little_clip_core::kernel_interface::pin_content_directory(&operation.parent)
        .map_err(|e| e.to_string())?;
    let anchored = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()))
        .join(path.file_name().ok_or("Missing filename")?);
    let file =
        crate::file_source::open_regular_file(&anchored, false).map_err(|e| e.to_string())?;
    if crate::file_source::FileSource::capture_file(&file)? != *expected {
        return Err("Source changed outside Files; reload before renaming".into());
    }
    if path.file_name() == Some(operation.name.as_os_str()) {
        return Ok((path.into(), expected.clone()));
    }
    operation.execute_in(&directory)?;
    let source = renamed_source(&directory, &file, &operation.name)?;
    Ok((source.path().to_path_buf(), source))
}

fn renamed_source(
    directory: &std::fs::File,
    file: &std::fs::File,
    name: &std::ffi::OsStr,
) -> Result<crate::file_source::FileSource, String> {
    let destination = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd())).join(name);
    let source = crate::file_source::FileSource::capture_file(file)
        .map_err(|e| format!("Rename completed, but its new identity is unavailable: {e}"))?;
    let installed = little_clip_core::kernel_interface::pin(&destination, false)
        .map_err(|e| format!("Rename completed, but its destination is unavailable: {e}"))?;
    if crate::file_source::FileSource::capture_file(&installed).map_err(|e| {
        format!("Rename completed, but its destination identity is unavailable: {e}")
    })? != source
    {
        return Err("Rename completed but the destination changed; inspect the folder".into());
    }
    Ok(source)
}

// Path::strip_prefix compares components, so renaming "a" never rewrites "ab".
fn relocate(path: &mut PathBuf, source: &Path, destination: &Path) -> bool {
    if let Ok(suffix) = path.strip_prefix(source) {
        *path = destination.join(suffix);
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn rename_result_uses_the_pinned_directory_after_parent_replacement() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("parent");
        let moved = root.path().join("moved");
        std::fs::create_dir(&parent).unwrap();
        let original = parent.join("original.txt");
        std::fs::write(&original, b"original bytes").unwrap();
        let file = std::fs::File::open(&original).unwrap();
        let directory = little_clip_core::kernel_interface::pin_content_directory(&parent).unwrap();
        let name = std::ffi::OsStr::new("renamed.txt");
        super::super::filesystem::rename_at_noreplace(
            directory.as_raw_fd(),
            original.file_name().unwrap(),
            directory.as_raw_fd(),
            name,
        )
        .unwrap();

        std::fs::rename(&parent, &moved).unwrap();
        std::fs::create_dir(&parent).unwrap();
        std::fs::write(parent.join(name), b"replacement parent").unwrap();
        let source = renamed_source(&directory, &file, name).unwrap();
        assert_eq!(source.path(), moved.join(name));
        assert_eq!(std::fs::read(source.path()).unwrap(), b"original bytes");

        std::fs::set_permissions(source.path(), std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(
            renamed_source(&directory, &file, name).unwrap().path(),
            source.path()
        );

        std::fs::rename(moved.join(name), moved.join("again.txt")).unwrap();
        std::fs::write(moved.join(name), b"replacement entry").unwrap();
        assert!(renamed_source(&directory, &file, name).is_err());
    }
    #[test]
    fn captured_content_creation_keeps_exact_bytes_and_never_overwrites_or_leaks_staging() {
        let root = tempfile::tempdir().unwrap();
        let bytes = b"captured\0snapshot\r\n";
        let content =
            super::super::content::Content::capture(bytes.to_vec(), "text/plain").unwrap();
        let operation = NamingOperation {
            source_guard: None,
            action: NamingAction::Content(content),
            parent: root.path().into(),
            name: "snapshot.txt".into(),
            selection_revision: 0,
        };
        let path = operation.execute().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
        std::fs::write(&path, b"existing content").unwrap();
        assert!(operation.execute().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"existing content");
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
    #[test]
    fn captured_content_stays_in_the_validated_parent_after_path_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let parent = temp.path().join("parent");
        let moved = temp.path().join("moved");
        let redirected = temp.path().join("redirected");
        std::fs::create_dir(&parent).unwrap();
        std::fs::create_dir(&redirected).unwrap();
        let content =
            super::super::content::Content::capture(b"captured snapshot".to_vec(), "text/plain")
                .unwrap();
        let operation = NamingOperation {
            source_guard: None,
            action: NamingAction::Content(content.clone()),
            parent: parent.clone(),
            name: "snapshot.txt".into(),
            selection_revision: 0,
        };
        operation.preflight().unwrap();
        let directory = std::fs::File::open(&parent).unwrap();
        std::fs::rename(&parent, &moved).unwrap();
        symlink(&redirected, &parent).unwrap();
        operation.stage_content(&content, &directory).unwrap();
        assert!(
            !redirected.join("snapshot.txt").exists(),
            "parent replacement redirected the accepted write"
        );
        assert_eq!(
            std::fs::read(moved.join("snapshot.txt")).unwrap(),
            b"captured snapshot"
        );
        assert_eq!(std::fs::read_dir(&redirected).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(&moved).unwrap().count(), 1);
    }
    #[test]
    fn contained_file_rename_uses_its_actual_parent_without_relocating_to_the_browser_root() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("contained");
        std::fs::create_dir(&folder).unwrap();
        let source = folder.join("old.txt");
        std::fs::write(&source, b"contained bytes").unwrap();
        std::fs::write(root.path().join("new.txt"), b"root sibling").unwrap();
        let mut browser = FileManager::default();
        browser.commit(
            super::super::filesystem::read_directory(
                root.path(),
                &std::sync::atomic::AtomicBool::new(false),
            )
            .unwrap(),
            Navigation::New,
        );
        browser.begin_naming(NamingAction::Rename(source.clone()));
        let dialog = browser.edits.dialog.take().unwrap();
        assert_eq!(dialog.parent, folder);
        assert!(dialog.source_guard.is_none());
        let renamed = NamingOperation {
            action: dialog.action,
            parent: dialog.parent,
            name: "new.txt".into(),
            selection_revision: 0,
            source_guard: None,
        }
        .execute()
        .unwrap();
        assert_eq!(renamed, folder.join("new.txt"));
        assert!(!source.exists());
        assert_eq!(std::fs::read(renamed).unwrap(), b"contained bytes");
        assert_eq!(
            std::fs::read(root.path().join("new.txt")).unwrap(),
            b"root sibling"
        );
    }
    #[test]
    fn create_and_rename_never_overwrite_existing_files_or_links() {
        let root = tempfile::tempdir().unwrap();
        let operation = |action, name: &str| NamingOperation {
            source_guard: None,
            action,
            parent: root.path().into(),
            name: name.into(),
            selection_revision: 0,
        };
        let folder = operation(NamingAction::Folder, "folder").execute().unwrap();
        assert!(folder.is_dir());
        let source = operation(NamingAction::File, "file").execute().unwrap();
        assert_eq!(std::fs::metadata(&source).unwrap().len(), 0);
        std::fs::write(&source, b"keep").unwrap();
        assert!(operation(NamingAction::File, "file").execute().is_err());
        symlink("missing", root.path().join("link")).unwrap();
        assert!(
            operation(NamingAction::Rename(source.clone()), "link")
                .execute()
                .is_err()
        );
        assert_eq!(std::fs::read(&source).unwrap(), b"keep");
        let renamed = operation(NamingAction::Rename(source.clone()), "renamed")
            .execute()
            .unwrap();
        assert!(!source.exists());
        assert_eq!(std::fs::read(renamed).unwrap(), b"keep");
    }
    #[test]
    fn naming_tick_rejects_protected_destination_before_mutation_submission() {
        let root = tempfile::tempdir().unwrap();
        let alias = root.path().join("kernel");
        symlink("/sys", &alias).unwrap();
        let content =
            super::super::content::Content::capture(b"snapshot".to_vec(), "text/plain").unwrap();
        for action in [
            NamingAction::Folder,
            NamingAction::File,
            NamingAction::Content(content),
        ] {
            let mut manager = FileManager::new(root.path().into());
            manager.edits.dialog = Some(NameDialog {
                source_guard: None,
                action,
                parent: alias.clone(),
                name: "admission-test".into(),
                error: None,
                focus: false,
            });
            manager.submit_naming();
            let jobs = BackgroundJobs::new(1, 2);
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while manager.edit_busy() {
                manager.tick_edits(&jobs);
                if let Some(pending) = &manager.edits.pending {
                    assert!(pending.receiver.is_none());
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(manager.edits.report.as_ref().unwrap().failed);
            assert!(manager.edits.dialog.as_ref().unwrap().error.is_some());
        }
    }

    #[test]
    fn rename_preflight_checks_descendants_and_execution_rechecks_source() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("folder");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("ordinary"), b"kept").unwrap();
        let operation = NamingOperation {
            source_guard: None,
            action: NamingAction::Rename(source.clone()),
            parent: root.path().into(),
            name: "renamed".into(),
            selection_revision: 0,
        };
        operation.preflight().unwrap();
        symlink("/proc/uptime", source.join("kernel")).unwrap();
        assert!(operation.preflight().is_err());
        assert!(operation.execute().is_err());
        assert!(!root.path().join("renamed").exists());
        assert_eq!(std::fs::read(source.join("ordinary")).unwrap(), b"kept");
    }
}
