//! Versioned guarded filesystem backups and partition images with reflink deltas.
use crate::{
    BackupKind, Drive, PartitionPhase, Result, cancelled, now,
    root::{Root, anchor},
    scan::{self, Limits},
    store::Store,
    sync,
};
use little_clip_core::{kernel_interface, process::CommandRequest};
use std::{
    collections::HashMap,
    fs::{self, File},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::{FileExt, PermissionsExt},
    },
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

mod collection;
mod image_control;
mod image_loop;
mod image_mount;
mod image_origin;
mod image_staging;
#[cfg(test)]
pub(crate) use image_control::unrecorded_loop_for_test;
pub(crate) use image_control::{
    ImageAction, ImageAuthority, ImagePhase, KIND as IMAGE_CONTROL_KIND,
};
pub(crate) use image_mount::{ImageMount, ImageProvider};
pub(crate) use image_origin::{Evidence as ImageEvidence, Origin as ImageOrigin};
pub(crate) use image_staging::KIND as IMAGE_STAGING_KIND;
mod metadata;
mod publication;
mod retention;
mod space_report;
mod staging;
pub(crate) use space_report::estimate_files;
#[cfg(test)]
pub(crate) fn recover_publications(db: &Store) -> Result<()> {
    recover_with_cancel(db, &AtomicBool::new(false))
}
pub(crate) fn recover_with_cancel(db: &Store, cancel: &AtomicBool) -> Result<()> {
    publication::recover(db, cancel)?;
    retention::recover(db, cancel)
}
pub(crate) fn recover_record(
    db: &Store,
    kind: &str,
    id: &str,
    cancel: &AtomicBool,
) -> Result<bool> {
    match kind {
        "backup-publication" => publication::recover_one(db, id, cancel),
        "backup-prune" => retention::resume_one(db, id, None, cancel),
        IMAGE_STAGING_KIND => image_staging::recover(db, id, cancel),
        "image-loop" => image_loop::recover(db, id, cancel),
        _ => Err("Unknown backup maintenance record".into()),
    }
}
pub(crate) use publication::{
    completed_manifest, current as current_version, read_manifest, read_manifest_with_parent,
};
pub(crate) use retention::{provider_lease, prune};

pub(crate) use crate::DriveBackup as Backup;

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Destination {
    #[serde(with = "little_clip_core::path_serde")]
    pub path: PathBuf,
}

/// Retains the policy boundary even after its last version or journal is removed.
pub(crate) fn remember_destination(db: &Store, path: &Path) -> Result<()> {
    if !path.is_absolute() {
        return Err("Backup destination policy requires an absolute path".into());
    }
    db.put(
        "backup-root",
        &little_clip_core::path_address::display_path(path),
        &Destination { path: path.into() },
    )
}

fn check_btrfs_tools() -> Result<()> {
    let output = CommandRequest::new("btrfs")
        .arg("--version")
        .timeout(Duration::from_secs(3))
        .max_output_bytes(8 * 1024)
        .own_process_group()
        .run()
        .map_err(|error| format!("Btrfs file backups require a working btrfs utility: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Btrfs file backup tooling is unavailable: {}",
            output.stderr_lossy().trim()
        )
        .into());
    }
    Ok(())
}
fn subvolume_read_only(root: &Root, read_only: bool) -> Result<()> {
    let pin = root.directory(Path::new(""), false)?;
    let (request, fd) = CommandRequest::new("btrfs")
        .args(["property", "set", "-ts"])
        .timeout(Duration::from_secs(30))
        .own_process_group()
        .inherit_handle(&pin)?;
    let output = request
        .arg(PathBuf::from(format!("/proc/self/fd/{fd}")))
        .args(["ro", if read_only { "true" } else { "false" }])
        .run()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "Cannot change owned Btrfs subvolume read-only property: {}",
            output.stderr_lossy()
        )
        .into());
    }
    root.validate()
}
fn command(args: &[&str], paths: &[(&File, &std::ffi::OsStr)]) -> Result<()> {
    let mut request = CommandRequest::new("btrfs")
        .args(args.iter().copied())
        .timeout(Duration::from_secs(60))
        .max_output_bytes(64 * 1024)
        .own_process_group();
    for (file, name) in paths {
        let (builder, fd) = request.inherit_handle(file)?;
        request = builder.arg(PathBuf::from(format!("/proc/self/fd/{fd}")).join(name));
    }
    let output = request.run().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "Btrfs operation failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(())
}
fn last(db: &Store, drive: &Drive, kind: BackupKind, bucket: &Path) -> Result<Option<Backup>> {
    if drive.part_uuid.is_none() && drive.filesystem_uuid.is_none() {
        return Ok(None);
    }
    let in_bucket = |backup: &Backup| backup.path.parent() == Some(bucket);
    if let Some(current) = publication::current(db, &drive.id, kind)?.filter(in_bucket) {
        return Ok(Some(current));
    }
    let mut offset = 0;
    loop {
        let versions: Vec<Backup> = db.list("backup", offset, 128)?;
        if versions.is_empty() {
            return Ok(None);
        }
        for version in versions {
            if version.drive == drive.id && version.kind == kind && in_bucket(&version) {
                return Ok(Some(version));
            }
        }
        offset += 128;
    }
}

pub(crate) fn check_btrfs_basis(
    db: &Store,
    destination: &Root,
    drive: &Drive,
    kind: BackupKind,
) -> Result<()> {
    if kind == BackupKind::Files {
        check_btrfs_tools()?;
    }
    let Some(bucket) = drive.backup_bucket()? else {
        return Ok(());
    };
    let prior = last(db, drive, kind, &destination.path.join(&bucket))?;
    let bucket = Path::new(&bucket);
    if prior.is_none() && destination.metadata(bucket)?.is_none() {
        return Ok(());
    }
    let parent = destination.subtree(bucket)?;
    parent.writable_directory().map_err(|error| {
        format!("Btrfs backup bucket is not writable/searchable by this user: {error}")
    })?;
    let Some(prior) = prior else {
        return Ok(());
    };
    match kind {
        BackupKind::Files => {
            staging::snapshot_basis(&parent, &prior)?;
        }
        BackupKind::Image => {
            image_basis(&parent, &prior)?;
        }
    }
    Ok(())
}

fn image_basis(parent: &Root, prior: &Backup) -> Result<File> {
    let name = prior
        .path
        .file_name()
        .ok_or("Missing prior partition-image name")?;
    let file = parent.input(Path::new(name))?;
    verify_image(prior, &file)?;
    Ok(file)
}
fn backup_parent(destination: &Root, drive: &Drive) -> Result<Root> {
    let key = drive
        .backup_bucket()?
        .unwrap_or_else(|| format!("unidentified-{}", uuid::Uuid::new_v4()));
    let pin = destination.directory(Path::new(&key), true)?;
    Root::open(&anchor(&pin))
}
#[derive(Clone, Copy)]
pub(crate) struct BackupJob<'a> {
    pub db: &'a Store,
    pub cancel: &'a AtomicBool,
    pub operation: Option<&'a str>,
}

#[cfg(test)]
impl<'a> BackupJob<'a> {
    pub fn untracked(db: &'a Store, cancel: &'a AtomicBool) -> Self {
        Self {
            db,
            cancel,
            operation: None,
        }
    }
}

pub(crate) fn files(
    job: BackupJob<'_>,
    drive: &Drive,
    source: &Root,
    destination: &Root,
    mut progress: impl FnMut(u64, u64),
) -> Result<Backup> {
    let BackupJob { db, cancel, .. } = job;
    source.validate()?;
    let parent = backup_parent(destination, drive)?;
    if source.overlap(&parent) {
        return Err("Backup destination overlaps the source".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    let temporary = format!(".incomplete-{id}");
    let completed = format!("{}-{id}", now());
    let prior = last(db, drive, BackupKind::Files, &parent.path)?;
    let incremental = parent.is_btrfs()?;
    let target = staging::file_tree(&parent, temporary.as_ref(), incremental, prior.as_ref())?;
    let staging = staging::Staging::begin(job, &id, &parent, &target)?;
    // The same disk-backed scan becomes the durable completed manifest.
    let manifest = publication::Manifest::new(&parent)?;
    let scan_id = format!("backup:{id}");
    let (written, fidelity) = collection::Collection {
        db: &manifest.db,
        id: &scan_id,
        source,
        target: &target,
        cancel,
        incremental,
        staging,
    }
    .run(&mut progress)?;
    if incremental {
        subvolume_read_only(&target, true)?;
    }
    source.validate()?;
    let backup = Backup {
        fidelity: Some(fidelity),
        manifest: None,
        manifest_sha256: None,
        sha256: None,
        id: id.clone(),
        drive: drive.id.clone(),
        evidence: drive.evidence.clone(),
        kind: BackupKind::Files,
        path: parent.path.join(&completed),
        created: now(),
        incremental,
        bytes_written: written,
        source_size: drive.capacity,
        mount: None,
        loop_object: None,
        revision: None,
        identity: Some(target.storage_identity()?),
    };
    publication::publish(
        job,
        &parent,
        manifest,
        backup,
        publication::Staged::Tree(temporary.as_ref()),
        drive,
    )
}
pub(crate) fn finish_directories(
    db: &Store,
    id: &str,
    target: &Root,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut statement=db.0.prepare("SELECT json FROM entries WHERE scan=?1 AND json_extract(json,'$.kind')='directory' ORDER BY path DESC")?;
    let rows = statement.query_map([id], |r| r.get::<_, String>(0))?;
    for row in rows {
        cancelled(cancel)?;
        let entry: scan::Entry = serde_json::from_str(&row?)?;
        apply_directory_metadata(target, &entry)?;
    }
    Ok(())
}
pub(crate) fn apply_directory_metadata(target: &Root, entry: &scan::Entry) -> Result<()> {
    let held = target.directory(&entry.path, false)?;
    let file = File::open(anchor(&held))?;
    apply_metadata(&file, entry)
}
fn apply_metadata(file: &File, entry: &scan::Entry) -> Result<()> {
    file.set_permissions(fs::Permissions::from_mode(entry.mode & 0o777))?;
    if let Some(time) = time(entry.modified, entry.nanos) {
        file.set_times(fs::FileTimes::new().set_modified(time))?;
    }
    file.sync_all()?;
    Ok(())
}
fn prepare_entry(
    db: &Store,
    target: &Root,
    entry: &scan::Entry,
    cancel: &AtomicBool,
) -> Result<()> {
    let Some(metadata) = target.metadata(&entry.path)? else {
        return Ok(());
    };
    let compatible = match entry.kind.as_str() {
        "file" => metadata.is_file(),
        "directory" => metadata.is_dir(),
        "symlink" => metadata.file_type().is_symlink(),
        _ => false,
    };
    if !compatible {
        let (parent, path) = target.parent(&entry.path, false)?;
        if metadata.is_dir() {
            let old = Root::open(&path)?;
            let coverage = scan::scan(
                db,
                &old,
                "backup-type-check",
                &Limits {
                    hashes: false,
                    ..Default::default()
                },
                cancel,
                |_, _| {},
            )?;
            if !coverage.complete {
                return Err(
                    "Cannot validate old backup directory before replacing its type".into(),
                );
            }
            old.validate()?;
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
        File::open(anchor(&parent))?.sync_all()?;
    } else if metadata.is_dir() {
        use std::os::unix::fs::PermissionsExt;
        let held = target.directory(&entry.path, false)?;
        File::open(anchor(&held))?.set_permissions(fs::Permissions::from_mode(
            metadata.permissions().mode() | 0o700,
        ))?;
    }
    Ok(())
}
fn remove_obsolete(db: &Store, source: &str, target: &Root, cancel: &AtomicBool) -> Result<()> {
    let target_id = format!("{source}:old");
    let coverage = scan::scan(
        db,
        target,
        &target_id,
        &Limits::default(),
        cancel,
        |_, _| {},
    )?;
    if !coverage.complete {
        return Err("Could not validate the prior backup tree".into());
    }
    let mut statement=db.0.prepare("SELECT json FROM entries WHERE scan=?1 AND path NOT IN (SELECT path FROM entries WHERE scan=?2) ORDER BY path DESC")?;
    let rows = statement.query_map(rusqlite::params![target_id, source], |r| {
        r.get::<_, String>(0)
    })?;
    for row in rows {
        cancelled(cancel)?;
        let entry: scan::Entry = serde_json::from_str(&row?)?;
        let (parent, path) = target.parent(&entry.path, false)?;
        if entry.kind == "directory" {
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
        }
        File::open(anchor(&parent))?.sync_all()?;
    }
    db.clear_scan(&target_id)?;
    Ok(())
}
pub(crate) fn time(seconds: i64, nanos: i64) -> Option<std::time::SystemTime> {
    if !(0..1_000_000_000).contains(&nanos) {
        return None;
    }
    if seconds >= 0 {
        std::time::UNIX_EPOCH.checked_add(Duration::new(seconds as u64, nanos as u32))
    } else {
        std::time::UNIX_EPOCH
            .checked_sub(Duration::from_secs(seconds.unsigned_abs()))?
            .checked_add(Duration::from_nanos(nanos as u64))
    }
}
pub(crate) fn run_udisks<T>(request: impl AsyncFnOnce(zbus::Connection) -> Result<T>) -> Result<T> {
    // The retained drive worker owns the request through its real reply and
    // cleanup. A deadline here could lose an already-created loop mapping.
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async { request(system_connection().await?).await })
}
async fn system_connection() -> Result<zbus::Connection> {
    zbus::Connection::system()
        .await
        .map_err(|error| error.to_string().into())
}
pub(crate) async fn udisks_proxy<'a>(
    connection: &zbus::Connection,
    path: &'a str,
    interface: &'a str,
) -> Result<zbus::Proxy<'a>> {
    zbus::Proxy::new(connection, "org.freedesktop.UDisks2", path, interface)
        .await
        .map_err(|error| error.to_string().into())
}
pub(crate) async fn udisks_path(connection: &zbus::Connection, drive: &Drive) -> Result<String> {
    let manager = udisks_proxy(
        connection,
        "/org/freedesktop/UDisks2/Manager",
        "org.freedesktop.UDisks2.Manager",
    )
    .await?;
    let options: HashMap<&str, zbus::Variant<'_>> = HashMap::new();
    let devices: Vec<zbus::OwnedObjectPath> = manager
        .call("GetBlockDevices", &(options,))
        .await
        .map_err(|e| e.to_string())?;
    for path in devices {
        let proxy =
            udisks_proxy(connection, path.as_str(), "org.freedesktop.UDisks2.Block").await?;
        let device: Vec<u8> = proxy
            .get_property("Device")
            .await
            .map_err(|e| e.to_string())?;
        if device.strip_suffix(&[0]).unwrap_or(&device)
            == drive.device.as_os_str().as_encoded_bytes()
        {
            return Ok(path.to_string());
        }
    }
    Err("Partition no longer exists in UDisks".into())
}
pub(crate) type ImageOpener =
    Arc<dyn Fn(&Drive, &crate::device::Source) -> Result<File> + Send + Sync>;

pub(crate) fn open_image(drive: &Drive, source: &crate::device::Source) -> Result<File> {
    run_udisks(async |connection| {
        let path = udisks_path(&connection, drive).await?;
        let proxy =
            udisks_proxy(&connection, path.as_str(), "org.freedesktop.UDisks2.Block").await?;
        let options: HashMap<&str, zbus::Variant<'_>> = HashMap::new();
        source.validate()?;
        let descriptor: zbus::OwnedFd = proxy
            .call("OpenForBackup", &(options,))
            .await
            .map_err(|e| format!("UDisks authorization or exclusive read failed: {e}"))?;
        let fd: OwnedFd = descriptor.into();
        Ok(File::from(fd))
    })
}
pub(crate) fn image(
    job: BackupJob<'_>,
    drive: &Drive,
    source: &crate::device::Source,
    destination: &Root,
    opener: &ImageOpener,
    mut progress: impl FnMut(PartitionPhase, u64) -> Result<()>,
) -> Result<Backup> {
    if drive.mount.is_some() {
        return Err(
            "Unmount the partition before imaging it; flush pending RAM/sync changes first".into(),
        );
    }
    source.validate()?;
    progress(PartitionPhase::OpeningImage, 0)?;
    let input = opener(drive, source)?;
    let validate = || {
        source.validate_input(&input)?;
        let mut capacity = 0_u64;
        // SAFETY: BLKGETSIZE64 writes one u64 through a live authorized device descriptor.
        if unsafe {
            libc::ioctl(
                input.as_raw_fd(),
                0x80081272_u64 as libc::c_ulong,
                &mut capacity,
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        if capacity != drive.capacity {
            return Err("Partition capacity changed before image publication".into());
        }
        Ok(())
    };
    image_from(job, drive, destination, &input, &mut progress, validate)
}
pub(crate) fn image_from(
    job: BackupJob<'_>,
    drive: &Drive,
    destination: &Root,
    input: &File,
    progress: impl FnMut(PartitionPhase, u64) -> Result<()>,
    validate_source: impl Fn() -> Result<()>,
) -> Result<Backup> {
    if drive.capacity == 0 {
        return Err("Partition capacity is unknown; cannot create a complete image".into());
    }
    destination.check_file_size(drive.capacity)?;
    validate_source()?;
    let parent = backup_parent(destination, drive)?;
    let mut staged = image_staging::Image::allocate(job, &parent, drive)?;
    let result = collect_image(job, drive, input, &mut staged, progress, validate_source);
    staged.finish(job.db, result)
}

fn collect_image(
    job: BackupJob<'_>,
    drive: &Drive,
    input: &File,
    staged: &mut image_staging::Image<'_>,
    mut progress: impl FnMut(PartitionPhase, u64) -> Result<()>,
    validate_source: impl Fn() -> Result<()>,
) -> Result<Backup> {
    let BackupJob { db, cancel, .. } = job;
    let parent = staged.parent;
    let prior = last(db, drive, BackupKind::Image, &parent.path)?;
    let clone = if parent.is_btrfs()?
        && let Some(prior) = &prior
    {
        let previous = image_basis(parent, prior)?;
        rustix::fs::ioctl_ficlone(staged.file.as_file(), &previous).map_err(|error| {
            format!("Unable to reflink prior partition image: {error}. Previous image retained.")
        })?;
        true
    } else {
        false
    };
    #[cfg(any(test, feature = "test-support"))]
    let mut checkpoint =
        crate::root::copy_gate::progress(parent, Path::new(""), staged.file.as_file())?;
    #[cfg(any(test, feature = "test-support"))]
    let mut verification = crate::root::copy_gate::progress(
        parent,
        Path::new("image-verification"),
        staged.file.as_file(),
    )?;
    #[cfg(any(test, feature = "test-support"))]
    let mut copied = 0_u64;
    #[cfg(any(test, feature = "test-support"))]
    let mut verified = 0_u64;
    let (written, digest) = copy_image(
        input,
        staged.file.as_file_mut(),
        drive.capacity,
        clone,
        cancel,
        |phase, offset| {
            progress(phase, offset)?;
            #[cfg(any(test, feature = "test-support"))]
            {
                match phase {
                    PartitionPhase::CopyingImage => {
                        checkpoint(offset - copied);
                        copied = offset;
                    }
                    PartitionPhase::VerifyingImage => {
                        verification(offset - verified);
                        verified = offset;
                    }
                    _ => {}
                }
            }
            Ok(())
        },
        &validate_source,
    )?;
    validate_source()?;
    parent.validate()?;
    staged.file.as_file().sync_all()?;
    let name = format!("{}-{}.img", now(), staged.id);
    let path = parent.path.join(&name);
    let backup = Backup {
        fidelity: None,
        manifest: None,
        manifest_sha256: None,
        sha256: Some(digest),
        id: staged.id.clone(),
        drive: drive.id.clone(),
        evidence: drive.evidence.clone(),
        kind: BackupKind::Image,
        path: path.clone(),
        created: now(),
        incremental: clone,
        bytes_written: written,
        source_size: drive.capacity,
        mount: None,
        loop_object: None,
        revision: None,
        identity: Some(crate::StorageIdentity::pinned(staged.file.as_file())?),
    };
    let manifest = publication::Manifest::new(parent)?;
    progress(PartitionPhase::PublishingImage, drive.capacity)?;
    publication::publish(
        job,
        parent,
        manifest,
        backup,
        publication::Staged::Image(&mut staged.file),
        drive,
    )
}
fn copy_image(
    input: &File,
    output: &mut File,
    size: u64,
    delta: bool,
    cancel: &AtomicBool,
    mut progress: impl FnMut(PartitionPhase, u64) -> Result<()>,
    validate_source: impl Fn() -> Result<()>,
) -> Result<(u64, String)> {
    let mut buffer = vec![0; 256 * 1024];
    let mut old = vec![0; buffer.len()];
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    let mut written = 0;
    output.set_len(size)?;
    // Both passes use the same bounded reads and lifetime checks. The second
    // pass checks every output byte against the still-owned source descriptor.
    for verify in [false, true] {
        let phase = if verify {
            PartitionPhase::VerifyingImage
        } else {
            PartitionPhase::CopyingImage
        };
        progress(phase, 0)?;
        let mut offset = 0;
        while offset < size {
            cancelled(cancel)?;
            if offset % (64 * 1024 * 1024) == 0 {
                validate_source()?;
            }
            let n = (size - offset).min(buffer.len() as u64) as usize;
            input.read_exact_at(&mut buffer[..n], offset)?;
            if verify {
                output.read_exact_at(&mut old[..n], offset)?;
                if old[..n] != buffer[..n] {
                    return Err(
                        "Image verification failed; source changed or output is damaged".into(),
                    );
                }
            } else {
                digest.update(&buffer[..n]);
                let equal = delta
                    && output.read_exact_at(&mut old[..n], offset).is_ok()
                    && old[..n] == buffer[..n];
                if !equal && (buffer[..n].iter().any(|b| *b != 0) || delta) {
                    output.write_all_at(&buffer[..n], offset)?;
                    written += n as u64;
                }
            }
            offset += n as u64;
            progress(phase, offset)?;
        }
    }
    Ok((written, format!("{:x}", digest.finalize())))
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) mod collection;
    mod metadata;
    pub(super) fn drive(mount: Option<PathBuf>) -> Drive {
        Drive {
            id: "part:test".into(),
            label: "Test".into(),
            device: "/dev/not-real".into(),
            mount,
            part_uuid: Some("test".into()),
            filesystem_uuid: Some("fs".into()),
            filesystem: "vfat".into(),
            capacity: 1048576,
            drive_capacity: 1048576,
            disk_sequence: Some(1),
            partition_layout: None,
            removable: true,
            read_only: false,
            block_read_only: None,
            evidence: "fixture".into(),
            ambiguous: false,
        }
    }
    pub(super) struct FileFixture {
        pub(super) db: Store,
        pub(super) source: Root,
        pub(super) destination: Root,
        pub(super) drive: Drive,
        pub(super) cancel: AtomicBool,
        pub(super) temp: tempfile::TempDir,
    }
    impl FileFixture {
        pub(super) fn backup(&self, progress: impl FnMut(u64, u64)) -> Result<Backup> {
            files(
                BackupJob::untracked(&self.db, &self.cancel),
                &self.drive,
                &self.source,
                &self.destination,
                progress,
            )
        }
        fn prepare_blocked_reference(&self, contents: &[u8]) -> (Backup, PathBuf, PathBuf) {
            let first = self.backup(|_, _| {}).unwrap();
            let pointer = first.path.parent().unwrap().join("current-files.json");
            let retained = self.temp.path().join("old-current.json");
            fs::rename(&pointer, &retained).unwrap();
            fs::create_dir(&pointer).unwrap();
            fs::write(self.source.path.join("file"), contents).unwrap();
            assert!(self.backup(|_, _| {}).is_err());
            (first, pointer, retained)
        }
        pub(super) fn new(contents: &[u8]) -> Self {
            let temp = tempfile::tempdir().unwrap();
            let source = Root::create(&temp.path().join("source")).unwrap();
            let destination = Root::create(&temp.path().join("backups")).unwrap();
            fs::write(source.path.join("file"), contents).unwrap();
            let db = Store::open(&temp.path().join("db")).unwrap();
            let drive = drive(Some(source.path.clone()));
            Self {
                db,
                source,
                destination,
                drive,
                cancel: AtomicBool::new(false),
                temp,
            }
        }
    }
    #[test]
    fn bulk_backups_refuse_replacements_of_their_admitted_roots() {
        for replaced in ["source", "destination"] {
            let temp = tempfile::tempdir().unwrap();
            let source = Root::create(&temp.path().join("source")).unwrap();
            let destination = Root::create(&temp.path().join("destination")).unwrap();
            fs::write(source.path.join("file"), b"admitted source").unwrap();
            let drive = drive(Some(source.path.clone()));
            let db = Store::open(&temp.path().join("db")).unwrap();
            let path = temp.path().join(replaced);
            fs::rename(&path, path.with_extension("original")).unwrap();
            fs::create_dir(&path).unwrap();
            fs::write(path.join("canary"), b"unrelated replacement").unwrap();
            let cancel = AtomicBool::new(false);
            let error = files(
                BackupJob::untracked(&db, &cancel),
                &drive,
                &source,
                &destination,
                |_, _| {},
            )
            .unwrap_err();
            assert!(
                error.to_string().contains("replaced or removed"),
                "{replaced}: {error}"
            );
            if replaced == "destination" {
                let input = File::open(source.path.join("file")).unwrap();
                assert!(
                    image_from(
                        BackupJob::untracked(&db, &cancel),
                        &drive,
                        &destination,
                        &input,
                        |_, _| Ok(()),
                        || Ok(())
                    )
                    .is_err()
                );
            }
            assert!(!destination.path.join("test").exists());
            assert_eq!(
                fs::read(path.join("canary")).unwrap(),
                b"unrelated replacement"
            );
            assert!(db.list::<Backup>("backup", 0, 10).unwrap().is_empty());
        }
    }
    #[test]
    fn filesystem_backup_versions_are_complete_and_independent() {
        let fixture = FileFixture::new(b"first");
        let first = fixture.backup(|_, _| {}).unwrap();
        fs::write(fixture.source.path.join("file"), b"second").unwrap();
        let second = fixture.backup(|_, _| {}).unwrap();
        assert_ne!(first.path, second.path);
        assert_eq!(fs::read(first.path.join("file")).unwrap(), b"first");
        assert_eq!(fs::read(second.path.join("file")).unwrap(), b"second");
        let manifest = Store::existing(second.manifest.as_ref().unwrap(), true).unwrap();
        let entry = scan::entry(
            &manifest,
            &format!("backup:{}", second.id),
            Path::new("file"),
        )
        .unwrap()
        .unwrap();
        use sha2::{Digest, Sha256};
        assert_eq!(entry.hash, Some(format!("{:x}", Sha256::digest(b"second"))));
        assert_eq!(
            publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            second.id
        );
        let reference: Backup = serde_json::from_slice(
            &fs::read(second.path.parent().unwrap().join("current-files.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(reference.id, second.id);
        publication::check_manifest(&first, &AtomicBool::new(false)).unwrap();
        publication::check_manifest(&second, &AtomicBool::new(false)).unwrap();
    }
    #[test]
    fn interrupted_reference_installation_is_recovered_without_recopying_or_advancing_early() {
        let fixture = FileFixture::new(b"first");
        let (first, pointer, retained) = fixture.prepare_blocked_reference(b"second");
        assert_eq!(
            publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            first.id
        );
        assert_eq!(
            fixture.db.list::<Backup>("backup", 0, 100).unwrap().len(),
            1
        );
        fs::remove_dir(&pointer).unwrap();
        fs::rename(&retained, &pointer).unwrap();
        recover_publications(&fixture.db).unwrap();
        let second = publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
            .unwrap()
            .unwrap();
        assert_ne!(second.id, first.id);
        assert_eq!(fs::read(first.path.join("file")).unwrap(), b"first");
        assert_eq!(fs::read(second.path.join("file")).unwrap(), b"second");
        recover_publications(&fixture.db).unwrap();
        assert_eq!(
            fixture.db.list::<Backup>("backup", 0, 100).unwrap().len(),
            2
        );
        let recorded: Backup = serde_json::from_slice(&fs::read(pointer).unwrap()).unwrap();
        assert_eq!(recorded.id, second.id);
    }
    #[test]
    fn retrying_an_older_prepared_backup_cannot_replace_a_newer_current_version() {
        let fixture = FileFixture::new(b"first");
        let (_first, pointer, retained) = fixture.prepare_blocked_reference(b"prepared second");
        let mut pending: serde_json::Value = fixture
            .db
            .list("backup-publication", 0, 1)
            .unwrap()
            .pop()
            .unwrap();
        pending["backup"]["created"] = u64::MAX.into();
        let prepared: Backup = serde_json::from_value(pending["backup"].clone()).unwrap();
        fixture
            .db
            .put("backup-publication", &prepared.id, &pending)
            .unwrap();
        fs::remove_dir(&pointer).unwrap();
        fs::rename(&retained, &pointer).unwrap();
        fs::write(fixture.source.path.join("file"), b"newest third").unwrap();
        let newest = fixture.backup(|_, _| {}).unwrap();
        recover_publications(&fixture.db).unwrap();
        assert_eq!(
            publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            newest.id
        );
        let reference: Backup = serde_json::from_slice(&fs::read(pointer).unwrap()).unwrap();
        assert_eq!(reference.id, newest.id);
        assert_eq!(
            fs::read(prepared.path.join("file")).unwrap(),
            b"prepared second"
        );
        assert_eq!(fs::read(newest.path.join("file")).unwrap(), b"newest third");
        assert_eq!(fixture.db.list::<Backup>("backup", 0, 10).unwrap().len(), 3);
    }
    #[test]
    fn recovery_refuses_a_modified_manifest_and_exposes_the_retained_artifact() {
        let fixture = FileFixture::new(b"first");
        let (first, pointer, retained) = fixture.prepare_blocked_reference(b"second");
        let pending: serde_json::Value = fixture
            .db
            .list("backup-publication", 0, 1)
            .unwrap()
            .pop()
            .unwrap();
        let prepared: Backup = serde_json::from_value(pending["backup"].clone()).unwrap();
        let manifest = Store::existing(prepared.manifest.as_ref().unwrap(), false).unwrap();
        manifest.put("tampered", "test", &true).unwrap();
        drop(manifest);
        fs::remove_dir(&pointer).unwrap();
        fs::rename(&retained, &pointer).unwrap();
        recover_publications(&fixture.db).unwrap();
        assert_eq!(
            publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            first.id
        );
        let failures: Vec<crate::DriveRecovery> = fixture.db.list("recovery", 0, 10).unwrap();
        assert_eq!(failures.len(), 1);
        assert!(matches!(
            failures[0].cause,
            crate::RecoveryCause::ChangedIdentityOrContent
        ));
        assert_eq!(failures[0].artifact, prepared.path);
        assert_eq!(fs::read(prepared.path.join("file")).unwrap(), b"second");
    }
    #[test]
    fn pruning_removes_matching_manifests_and_preserves_current_across_clock_changes() {
        let fixture = FileFixture::new(b"one");
        let mut first = fixture.backup(|_, _| {}).unwrap();
        fs::write(fixture.source.path.join("file"), b"two").unwrap();
        let second = fixture.backup(|_, _| {}).unwrap();
        fs::write(fixture.source.path.join("file"), b"three").unwrap();
        let third = fixture.backup(|_, _| {}).unwrap();
        first.created = u64::MAX;
        fixture.db.put("backup", &first.id, &first).unwrap();
        prune(&fixture.db, &fixture.drive.id, 1, &fixture.cancel).unwrap();
        assert!(!second.path.exists());
        assert!(!second.manifest.unwrap().exists());
        assert!(third.path.exists());
        assert!(third.manifest.as_ref().unwrap().exists());
        assert_eq!(
            publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            third.id
        );
        let reference: Backup = serde_json::from_slice(
            &fs::read(third.path.parent().unwrap().join("current-files.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(reference.id, third.id);
    }
    #[test]
    fn cancellation_after_a_completed_copy_keeps_old_current_and_retains_partial_data() {
        let fixture = FileFixture::new(b"first");
        let first = fixture.backup(|_, _| {}).unwrap();
        fs::write(fixture.source.path.join("file"), b"changed").unwrap();
        fs::write(fixture.source.path.join("later"), b"later").unwrap();
        let parent = first.path.parent().unwrap();
        let progress = |_, _| {
            let completed_partial = fs::read_dir(parent).unwrap().flatten().any(|entry| {
                entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b".incomplete-")
                    && entry.path().join("file").is_file()
            });
            if completed_partial {
                fixture
                    .cancel
                    .store(true, std::sync::atomic::Ordering::Release);
            }
        };
        assert!(fixture.backup(progress).is_err());
        assert!(fixture.cancel.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(
            publication::current(&fixture.db, &fixture.drive.id, BackupKind::Files)
                .unwrap()
                .unwrap()
                .id,
            first.id
        );
        assert_eq!(fs::read(first.path.join("file")).unwrap(), b"first");
        assert!(fs::read_dir(parent).unwrap().flatten().any(|e| {
            e.file_name()
                .as_encoded_bytes()
                .starts_with(b".incomplete-")
                && fs::read(e.path().join("file")).ok().as_deref() == Some(b"changed".as_slice())
        }));
    }
    #[test]
    fn an_image_name_collision_retains_the_prepared_bytes_for_recovery() {
        let fixture = FileFixture::new(b"unused");
        let drive = drive(None);
        let bytes = vec![21; drive.capacity as usize];
        let input_path = fixture.temp.path().join("source.img");
        fs::write(&input_path, &bytes).unwrap();
        let job = BackupJob::untracked(&fixture.db, &fixture.cancel);
        let first = image_from(
            job,
            &drive,
            &fixture.destination,
            &File::open(input_path).unwrap(),
            |_, _| Ok(()),
            || Ok(()),
        )
        .unwrap();
        let parent = Root::open(first.path.parent().unwrap()).unwrap();
        let mut staged = tempfile::NamedTempFile::new_in(&parent.path).unwrap();
        staged.as_file_mut().write_all_at(&bytes, 0).unwrap();
        staged.as_file().sync_all().unwrap();
        let staged_path = staged.path().to_owned();
        let mut next = first.clone();
        next.id = uuid::Uuid::new_v4().to_string();
        next.path = parent.path.join(format!("{}.img", next.id));
        next.revision = None;
        next.identity = Some(crate::StorageIdentity::pinned(staged.as_file()).unwrap());
        let canary = b"occupied by another file";
        fs::write(&next.path, canary).unwrap();
        let result = publication::publish(
            job,
            &parent,
            publication::Manifest::new(&parent).unwrap(),
            next.clone(),
            publication::Staged::Image(&mut staged),
            &drive,
        );
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("artifact identity changed")
        );
        drop(staged);
        assert_eq!(fs::read(&staged_path).unwrap(), bytes);
        assert_eq!(fs::read(&next.path).unwrap(), canary);
        assert_eq!(
            current_version(&fixture.db, &drive.id, BackupKind::Image)
                .unwrap()
                .unwrap()
                .id,
            first.id
        );

        fs::remove_file(&next.path).unwrap();
        recover_publications(&fixture.db).unwrap();
        assert!(!staged_path.exists());
        assert_eq!(
            current_version(&fixture.db, &drive.id, BackupKind::Image)
                .unwrap()
                .unwrap()
                .id,
            next.id
        );
        assert_eq!(fs::read(&next.path).unwrap(), bytes);
    }

    #[test]
    fn image_is_exact_including_nonzero_unused_sectors() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("source");
        let bytes = vec![7; 1048576];
        fs::write(&source, &bytes).unwrap();
        let input = File::open(source).unwrap();
        let db = Store::open(&temp.path().join("db")).unwrap();
        let phases = std::cell::RefCell::new(Vec::new());
        let reject = std::cell::Cell::new(None);
        let make = |validate: &dyn Fn() -> Result<()>| {
            image_from(
                BackupJob::untracked(&db, &AtomicBool::new(false)),
                &drive(None),
                &Root::create(&temp.path().join("backups")).unwrap(),
                &input,
                |phase, _| {
                    let mut phases = phases.borrow_mut();
                    if phases.last() != Some(&phase) {
                        phases.push(phase);
                    }
                    if reject.get() == Some(phase) {
                        Err("owned checkpoint write failure".into())
                    } else {
                        Ok(())
                    }
                },
                validate,
            )
        };
        let result = make(&|| Ok(())).unwrap();
        assert_eq!(fs::read(&result.path).unwrap(), bytes);
        use sha2::{Digest, Sha256};
        assert_eq!(result.sha256, Some(format!("{:x}", Sha256::digest(&bytes))));
        publication::check_manifest(&result, &AtomicBool::new(false)).unwrap();
        assert_eq!(
            *phases.borrow(),
            [
                PartitionPhase::CopyingImage,
                PartitionPhase::VerifyingImage,
                PartitionPhase::PublishingImage
            ]
        );
        phases.borrow_mut().clear();
        let checks = std::cell::Cell::new(0);
        let error = make(&|| {
            checks.set(checks.get() + 1);
            if checks.get() == 3 {
                Err("owned disk lifetime changed during verification".into())
            } else {
                Ok(())
            }
        })
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("lifetime changed during verification")
        );
        assert_eq!(checks.get(), 3);
        assert_eq!(
            phases.borrow().last(),
            Some(&PartitionPhase::VerifyingImage)
        );
        reject.set(Some(PartitionPhase::PublishingImage));
        assert!(
            make(&|| Ok(()))
                .unwrap_err()
                .to_string()
                .contains("checkpoint write failure")
        );
        assert_eq!(
            publication::current(&db, &drive(None).id, BackupKind::Image)
                .unwrap()
                .unwrap()
                .id,
            result.id
        );
        assert_eq!(db.list::<Backup>("backup", 0, 10).unwrap().len(), 1);
    }
}

#[cfg(test)]
mod btrfs_tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;
    mod basis;
    struct Fixture(tempfile::TempDir);
    impl Fixture {
        fn new() -> Self {
            let base = std::env::var_os("LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR")
                .expect("set LITTLE_CLIP_DRIVE_TEST_BACKUP_DIR");
            Self(
                tempfile::Builder::new()
                    .prefix("little-clip-btrfs-test-")
                    .tempdir_in(base)
                    .unwrap(),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            if let Ok(entries) = fs::read_dir(self.0.path().join("backups/test")) {
                for entry in entries.flatten() {
                    if fs::symlink_metadata(entry.path())
                        .is_ok_and(|m| m.is_dir() && m.ino() == 256)
                    {
                        let _ = CommandRequest::new("btrfs")
                            .args(["property", "set", "-ts"])
                            .arg(entry.path())
                            .args(["ro", "false"])
                            .run();
                        let _ = CommandRequest::new("btrfs")
                            .args(["subvolume", "delete"])
                            .arg(entry.path())
                            .run();
                    }
                }
            }
        }
    }
    #[test]
    #[ignore = "requires an explicitly selected writable Btrfs fixture directory"]
    fn btrfs_small_file_and_image_edits_preserve_old_versions_and_share_extents() {
        let fixture = Fixture::new();
        let data = fixture.0.path().join("source");
        fs::create_dir(&data).unwrap();
        let mut bytes = (0..8 * 1024 * 1024)
            .map(|n| (n % 251) as u8)
            .collect::<Vec<_>>();
        fs::write(data.join("large"), &bytes).unwrap();
        let drive = Drive {
            id: "part:test".into(),
            label: "Fixture".into(),
            device: "/dev/not-real".into(),
            mount: Some(data.clone()),
            part_uuid: Some("test".into()),
            filesystem_uuid: None,
            filesystem: "vfat".into(),
            capacity: bytes.len() as u64,
            drive_capacity: bytes.len() as u64,
            disk_sequence: Some(1),
            partition_layout: None,
            removable: true,
            read_only: false,
            block_read_only: None,
            evidence: "fixture".into(),
            ambiguous: false,
        };
        let db = Store::open(&fixture.0.path().join("db")).unwrap();
        let destination = fixture.0.path().join("backups");
        let cancel = AtomicBool::new(false);
        let source_root = Root::open(&data).unwrap();
        let destination_root = Root::create(&destination).unwrap();
        let make_files = || {
            files(
                BackupJob::untracked(&db, &cancel),
                &drive,
                &source_root,
                &destination_root,
                |_, _| {},
            )
        };
        let make_image = |input: &File| {
            image_from(
                BackupJob::untracked(&db, &cancel),
                &drive,
                &destination_root,
                input,
                |_, _| Ok(()),
                || Ok(()),
            )
        };
        rustix::fs::setxattr(
            data.join("large"),
            "user.version",
            b"first",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        rustix::fs::setxattr(
            data.join("large"),
            "user.removed",
            b"old",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        let first = make_files().unwrap();
        bytes[4096..8192].fill(42);
        fs::write(data.join("large"), &bytes).unwrap();
        let second = make_files().unwrap();
        assert!(first.incremental && second.incremental);
        assert!(second.bytes_written <= 256 * 1024);
        assert_ne!(fs::read(first.path.join("large")).unwrap(), bytes);
        assert_eq!(fs::read(second.path.join("large")).unwrap(), bytes);
        rustix::fs::setxattr(
            data.join("large"),
            "user.version",
            b"metadata-only",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        rustix::fs::removexattr(data.join("large"), "user.removed").unwrap();
        let third = make_files().unwrap();
        assert_eq!(third.bytes_written, 0);
        let mut attribute = [0; 64];
        let count =
            rustix::fs::getxattr(third.path.join("large"), "user.version", &mut attribute[..])
                .unwrap();
        assert_eq!(&attribute[..count], b"metadata-only");
        assert_eq!(
            rustix::fs::getxattr(third.path.join("large"), "user.removed", &mut attribute[..]),
            Err(rustix::io::Errno::NODATA)
        );
        let count = rustix::fs::getxattr(
            second.path.join("large"),
            "user.version",
            &mut attribute[..],
        )
        .unwrap();
        assert_eq!(&attribute[..count], b"first");
        let count =
            rustix::fs::getxattr(first.path.join("large"), "user.removed", &mut attribute[..])
                .unwrap();
        assert_eq!(&attribute[..count], b"old");
        assert_eq!(third.fidelity.as_ref().unwrap().omitted_fields, 0);
        let source = File::open(data.join("large")).unwrap();
        let image1 = make_image(&source).unwrap();
        bytes[1024 * 1024..1024 * 1024 + 4096].fill(19);
        fs::write(data.join("large"), &bytes).unwrap();
        let source = File::open(data.join("large")).unwrap();
        let image2 = make_image(&source).unwrap();
        assert!(image2.incremental);
        assert!(image2.bytes_written <= 256 * 1024);
        assert_eq!(fs::read(&image2.path).unwrap(), bytes);
        assert_ne!(fs::read(&image1.path).unwrap(), bytes);
        let output = CommandRequest::new("btrfs")
            .args(["filesystem", "du", "--raw", "--summarize"])
            .arg(&first.path)
            .arg(&second.path)
            .arg(&third.path)
            .arg(&image1.path)
            .arg(&image2.path)
            .run()
            .unwrap();
        assert!(output.status.success());
        eprintln!("{}", String::from_utf8_lossy(&output.stdout));
    }

    #[test]
    #[ignore = "requires an explicitly selected writable Btrfs fixture directory"]
    fn btrfs_versions_preserve_link_groups_and_split_removed_relationships_independently() {
        let fixture = Fixture::new();
        let source = Root::create(&fixture.0.path().join("source")).unwrap();
        let destination = Root::create(&fixture.0.path().join("backups")).unwrap();
        let db = Store::open(&fixture.0.path().join("db")).unwrap();
        let drive = super::tests::drive(Some(source.path.clone()));
        let cancel = AtomicBool::new(false);
        let file = source.path.join("file");
        let alias = source.path.join("alias");
        fs::write(&file, b"original").unwrap();
        fs::hard_link(&file, &alias).unwrap();
        let make = || {
            files(
                BackupJob::untracked(&db, &cancel),
                &drive,
                &source,
                &destination,
                |_, _| {},
            )
            .unwrap()
        };
        let first = make();
        assert_eq!(first.bytes_written, b"original".len() as u64);
        fs::write(&file, b"new bytes").unwrap();
        let second = make();
        assert_eq!(second.bytes_written, b"new bytes".len() as u64);
        for version in [&first, &second] {
            assert!(version.incremental);
            let file = fs::metadata(version.path.join("file")).unwrap();
            assert_eq!(
                file.ino(),
                fs::metadata(version.path.join("alias")).unwrap().ino()
            );
            assert_eq!(file.nlink(), 2);
            assert_eq!(version.fidelity.as_ref().unwrap().omitted_fields, 0);
            publication::check_manifest(version, &AtomicBool::new(false)).unwrap();
        }
        fs::remove_file(&alias).unwrap();
        fs::write(&alias, b"independent").unwrap();
        let third = make();
        assert_ne!(
            fs::metadata(third.path.join("file")).unwrap().ino(),
            fs::metadata(third.path.join("alias")).unwrap().ino()
        );
        assert_eq!(fs::metadata(third.path.join("file")).unwrap().nlink(), 1);
        assert_eq!(fs::read(third.path.join("file")).unwrap(), b"new bytes");
        assert_eq!(fs::read(third.path.join("alias")).unwrap(), b"independent");
        assert_eq!(fs::read(first.path.join("alias")).unwrap(), b"original");
        assert_eq!(fs::read(second.path.join("alias")).unwrap(), b"new bytes");
        assert_eq!(fs::metadata(second.path.join("alias")).unwrap().nlink(), 2);
        publication::check_manifest(&third, &AtomicBool::new(false)).unwrap();
    }
}

fn verify_image(backup: &Backup, file: &File) -> Result<()> {
    let source = little_clip_core::file_source::FileSource::capture_file(file)?;
    let actual = source.revision_key();
    if backup.identity.as_ref() != Some(&crate::StorageIdentity::pinned(file)?)
        || backup
            .revision
            .as_ref()
            .is_none_or(|old| old.get(8..) != actual.get(8..))
    {
        return Err("Backup image identity or revision changed".into());
    }
    Ok(())
}
