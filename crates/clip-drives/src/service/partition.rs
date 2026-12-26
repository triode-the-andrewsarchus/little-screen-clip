//! Retained pre-unmount flushes and authorization leave the coordinator responsive.
use super::*;
use crate::root::Scope;
use little_clip_core::jobs::task::AcceptedWrite;
pub(super) mod preparation;
mod read_only;
mod view;
use view::MountView;

pub(super) type FilesystemAction = Arc<dyn Fn(&Drive) -> Result<()> + Send + Sync>;
type MountAction = Arc<dyn Fn(&Drive, Option<&MountView>) -> Result<()> + Send + Sync>;
pub(super) struct Authority {
    pub unmount: FilesystemAction,
    pub mount: MountAction,
    pub open_image: backup::ImageOpener,
    pub images: backup::ImageAuthority,
}
impl Default for Authority {
    fn default() -> Self {
        Self {
            unmount: Arc::new(unmount),
            mount: Arc::new(mount),
            open_image: Arc::new(backup::open_image),
            images: Default::default(),
        }
    }
}

#[derive(Clone)]
pub(super) struct BackupContext {
    pub original: Drive,
    pub source: Arc<crate::device::Source>,
    pub claims: Vec<Scope>,
    pub restore_mounted: bool,
    pub unmounted_by_job: bool,
    pub file_mode: FileBackupMode,
    pub read_only_mount: Option<read_only::OwnedMount>,
    pub(super) original_view: Option<Arc<MountView>>,
}
impl BackupContext {
    pub fn finish(
        &self,
        db: Result<&Store>,
        id: &str,
        inventory: &Inventory,
        authority: &Authority,
        result: Result<String>,
    ) -> Result<String> {
        if !self.needs_restore() {
            return result;
        }
        // Restoration is accepted cleanup: cancellation cannot discard a mount
        // already requested, nor erase the completed backup result.
        let checkpoint = match &db {
            Ok(db) => phase(db, id, PartitionPhase::RestoringMount),
            Err(error) => Err(error.to_string().into()),
        };
        // A live context still owns compensation if its journal write fails.
        // Device, namespace and owned-mount checks remain mandatory in restore.
        let restored = self.restore(inventory, authority);
        let message = match &restored {
            Ok(drive) => format!(
                "Partition mounted again at {}",
                drive
                    .mount
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ),
            Err(error) => format!("Mounted-state restoration failed: {error}"),
        };
        let recorded = db.and_then(|db| {
            db.update_operation(id, |operation| {
                let partition = operation
                    .partition
                    .as_mut()
                    .ok_or("Missing partition restoration context")?;
                partition.phase = if restored.is_ok() {
                    PartitionPhase::MountRestored
                } else {
                    PartitionPhase::MountRestoreFailed
                };
                partition.restore_error = restored.as_ref().err().map(ToString::to_string);
                Ok(())
            })?
            .ok_or_else(|| "Missing partition operation during restoration".into())
        });
        let message = match checkpoint {
            Ok(()) => message,
            Err(error) => format!("{message}; restoration checkpoint failed: {error}"),
        };
        let message = match recorded {
            Ok(()) => message,
            Err(error) => format!("{message}; restoration journal update failed: {error}"),
        };
        match result {
            Ok(result) => Ok(format!("{result}; {message}")),
            Err(error) => Err(format!("{error}; {message}").into()),
        }
    }
    fn restore(&self, inventory: &Inventory, authority: &Authority) -> Result<Drive> {
        if self.file_mode == FileBackupMode::ReadOnly {
            self.restore_read_only(inventory, authority)
        } else {
            self.restore_mounted(inventory, authority)
        }
    }
    fn needs_restore(&self) -> bool {
        self.restore_mounted && self.unmounted_by_job
    }
    fn restore_mounted(&self, inventory: &Inventory, authority: &Authority) -> Result<Drive> {
        self.source.validate()?;
        let before = self.observed(inventory)?;
        if before.mount.is_none()
            && let Err(error) = (authority.mount)(&self.original, self.original_view.as_deref())
        {
            return Err(format!(
                "Remount request failed: {error}; {}",
                mount_state(self.observed(inventory))
            )
            .into());
        }
        self.source.validate()?;
        let after = self.observed(inventory)?;
        if after.mount.is_none() || self.original.read_only != after.read_only {
            return Err(
                "Mount request returned, but the restored mount/access mode could not be confirmed"
                    .into(),
            );
        }
        self.confirm_view(&after, true)?;
        Ok(after)
    }
    fn confirm_view(&self, drive: &Drive, require_driver: bool) -> Result<()> {
        match &self.original_view {
            Some(view) => view.confirm(drive, require_driver),
            None => Ok(()),
        }
    }
    fn observed(&self, inventory: &Inventory) -> Result<Drive> {
        let mut drives = inventory()?
            .into_iter()
            .filter(|drive| drive.device == self.original.device);
        let observed = drives
            .next()
            .ok_or("Original partition is no longer available for remount")?;
        if drives.next().is_some() || !same_partition(&observed, &self.original) {
            return Err(
                "Partition lifetime or identity changed; refusing to mount a replacement".into(),
            );
        }
        Ok(observed)
    }
}

fn same_partition(actual: &Drive, expected: &Drive) -> bool {
    let mut comparison = actual.clone();
    comparison.mount = expected.mount.clone();
    // Labels are presentation and may differ in a caller's inventory view.
    comparison.label = expected.label.clone();
    // A read-only mount can become an unmounted writable block device; these
    // access observations are checked separately from the partition's lifetime.
    comparison.read_only = expected.read_only;
    comparison == *expected
}
fn mount_state(observed: Result<Drive>) -> &'static str {
    match observed {
        Ok(drive) if drive.mount.is_none() => "partition now appears unmounted",
        Ok(_) => "partition still appears mounted",
        Err(_) => "current partition state is unavailable",
    }
}

pub(super) struct Pending {
    pub drive: String,
    pub claims: Vec<Scope>,
    pub cancel: Arc<AtomicBool>,
    pub destination: Option<Arc<Root>>,
    envelope: Envelope,
    snapshot: Drive,
    config: DriveConfig,
    source: Option<Arc<crate::device::Source>>,
    stage: Stage,
}
enum Stage {
    Retiring(Scope),
    Flush(AcceptedWrite<Result<()>>),
    Unmount(AcceptedWrite<Result<Unmounted>>),
    Restore(AcceptedWrite<Result<String>>),
    ReadOnly(
        AcceptedWrite<Result<Box<read_only::Prepared>>>,
        Box<BackupContext>,
    ),
}
enum Completion {
    Retired,
    Flush(Result<()>),
    Unmount(Result<Unmounted>),
    Restored(Result<String>),
    ReadOnly(Result<Box<read_only::Prepared>>, Box<BackupContext>),
}
struct Unmounted {
    drive: Drive,
    original_view: Option<Arc<MountView>>,
}
pub(super) struct Admission {
    drive: Drive,
    source: Option<Arc<crate::device::Source>>,
    flush: Option<Arc<Root>>,
    destination: Option<Arc<Root>>,
    plans: Vec<reconciliation::Plan>,
    claims: Vec<Scope>,
}
impl Pending {
    pub fn is_backup(&self) -> bool {
        is_backup(&self.envelope.request)
    }
    fn poll(&self) -> Option<Completion> {
        match &self.stage {
            Stage::Retiring(_) => None,
            Stage::Flush(task) => task
                .poll()
                .map(|result| Completion::Flush(write_result(result))),
            Stage::Unmount(task) => task
                .poll()
                .map(|result| Completion::Unmount(write_result(result))),
            Stage::Restore(task) => task
                .poll()
                .map(|result| Completion::Restored(write_result(result))),
            Stage::ReadOnly(task, context) => task
                .poll()
                .map(|result| Completion::ReadOnly(write_result(result), context.clone())),
        }
    }
}

// Reconciliation results are persisted before flushing application writes and
// allowing the owner to advance to unmount.
fn flush_partition(
    state: PathBuf,
    operation: String,
    admission: Admission,
    cancel: &Arc<AtomicBool>,
) -> Result<()> {
    let Admission {
        plans,
        flush: root,
        source,
        ..
    } = admission;
    let db = Store::existing(&state.join("drives.sqlite"), false)?;
    let mut progress = job_progress(state, operation.clone());
    phase(&db, &operation, PartitionPhase::Flushing)?;
    for plan in plans {
        cancelled(cancel)?;
        let mut intent = reconciliation::Intent {
            queued: Instant::now(),
            pair: plan.pair.id.clone(),
            operation: None,
            cancel: cancel.clone(),
            paths: None,
            initialize: false,
            save: None,
            writeback: None,
        };
        intent.writeback = plan.writeback_checkpoint(&db, &intent)?;
        // Attribute committed writes to the parent job without treating
        // preflush as an explicit Sync for pair pause/status policy.
        let result = plan.run_with_cancel(&db, &intent, Some(&operation), &mut progress);
        reconciliation::persist_result(&db, &intent, &result)?;
        result?;
    }
    if let Some(root) = root {
        cancelled(cancel)?;
        // Include writes from ordinary applications, even when no sync
        // pair is enrolled. Retire this pin before admitting unmount.
        root.flush()?;
    }
    if let Some(source) = source {
        source.validate()?;
    }
    cancelled(cancel)
}

impl Owner {
    pub(super) fn continue_partition(&mut self, mut envelope: Envelope, admission: Admission) {
        if let Err(error) = self.validate_backup_request(&envelope) {
            self.finish_operation(&envelope.id, &envelope.cancel, Err(error));
            return;
        }
        let drive = admission.drive.clone();
        let source = admission.source.clone();
        let destination = admission.destination.clone();
        let claims = admission.claims.clone();
        if let Err(error) = self.admit_backup_destination(&envelope, destination.as_deref()) {
            self.finish_operation(&envelope.id, &envelope.cancel, Err(error));
            return;
        }
        // Only the destination and metadata scheduling claims survive unmount.
        drop(envelope.review.take());
        let initialized = (|| -> Result<()> {
            let mut operation = self
                .db
                .get::<DriveOperation>("operation", &envelope.id)?
                .ok_or("Missing accepted partition operation")?;
            operation.partition = Some(PartitionPreparation {
                drive: drive.clone(),
                destination: destination.as_ref().map(|root| root.path.clone()),
                phase: PartitionPhase::Flushing,
                unmounted_by_job: false,
                restore_mounted: restores_mount(&envelope.request),
                completed_backup: None,
                restore_error: None,
                file_mode: file_mode(&envelope.request),
                collection_mount: None,
            });
            self.db.put("operation", &envelope.id, &operation)
        })();
        if let Err(error) = initialized {
            self.finish_operation(&envelope.id, &envelope.cancel, Err(error));
            return;
        }
        let state = self.state.clone();
        let operation = envelope.id.clone();
        let cancel = envelope.cancel.clone();
        let task = write_task(&self.partition_jobs, move || {
            flush_partition(state, operation, admission, &cancel)
        });
        self.partition = Some(Pending {
            drive: drive.id.clone(),
            claims,
            cancel: envelope.cancel.clone(),
            destination,
            envelope,
            snapshot: drive,
            config: self.config.clone(),
            source,
            stage: Stage::Flush(task),
        });
    }

    pub(super) fn poll_partition(&mut self) {
        self.poll_partition_preparation();
        if let Some(watch) = &mut self.watch {
            watch.poll();
        }
        let completion = self.partition.as_ref().and_then(|job| match &job.stage {
            Stage::Retiring(scope) => (!self
                .watch
                .as_ref()
                .is_some_and(|watch| watch.busy_scope(scope)))
            .then_some(Completion::Retired),
            _ => job.poll(),
        });
        let Some(completion) = completion else {
            return;
        };
        let mut job = self
            .partition
            .take()
            .expect("polled retained partition job");
        match completion {
            Completion::Flush(Ok(())) => {
                if job.cancel.load(Ordering::Acquire) || self.closing.load(Ordering::Acquire) {
                    self.finish_operation(
                        &job.envelope.id,
                        &job.cancel,
                        Err("Flush completed; unmount cancelled before admission".into()),
                    );
                    return;
                }
                if job.snapshot.mount.is_none() {
                    self.partition_ready(job, Ok(None));
                    return;
                }
                let retirement = (|| {
                    let scope = job
                        .claims
                        .first()
                        .ok_or("Missing partition watch-retirement scope")?
                        .clone();
                    self.retire_partition(&scope)?;
                    Ok::<_, Error>(scope)
                })();
                match retirement {
                    Err(error) => self.finish_operation(&job.envelope.id, &job.cancel, Err(error)),
                    Ok(scope)
                        if self
                            .watch
                            .as_ref()
                            .is_some_and(|watch| watch.busy_scope(&scope)) =>
                    {
                        job.stage = Stage::Retiring(scope);
                        self.partition = Some(job);
                    }
                    Ok(_) => self.unmount_partition(job),
                }
            }
            Completion::Retired => self.unmount_partition(job),
            Completion::Flush(Err(error)) => {
                self.finish_operation(&job.envelope.id, &job.cancel, Err(error));
            }
            Completion::Unmount(result) => self.partition_ready(job, result.map(Some)),
            Completion::ReadOnly(result, fallback) => self.read_only_ready(job, result, fallback),
            Completion::Restored(result) => {
                self.finish_operation(&job.envelope.id, &job.cancel, result);
                self.automatic();
            }
        }
    }

    fn unmount_partition(&mut self, mut job: Pending) {
        let drive = job.snapshot.clone();
        let selector = selector(&job.envelope.request)
            .expect("validated partition request")
            .to_owned();
        let inventory = self.inventory.clone();
        let unmount = self.authority.unmount.clone();
        let cancel = job.cancel.clone();
        let state = self.state.clone();
        let operation = job.envelope.id.clone();
        let source = job.source.clone();
        let preserve_view = restores_mount(&job.envelope.request);
        job.stage = Stage::Unmount(write_task(&self.partition_jobs, move || {
            let db = Store::existing(&state.join("drives.sqlite"), false)?;
            phase(&db, &operation, PartitionPhase::Unmounting)?;
            let original_view = MountView::capture(&drive, source.as_deref(), preserve_view)?;
            let drive = unmount_checked(
                &drive,
                &selector,
                &inventory,
                &unmount,
                &cancel,
                source.as_deref(),
            )?;
            Ok(Unmounted {
                drive,
                original_view,
            })
        }));
        self.partition = Some(job);
    }

    fn partition_ready(&mut self, job: Pending, result: Result<Option<Unmounted>>) {
        let backup = job.is_backup();
        let unmounted_by_job =
            result.as_ref().is_ok_and(|drive| drive.is_some()) && job.snapshot.mount.is_some();
        let Unmounted {
            drive,
            original_view,
        } = match result {
            Ok(unmounted) => unmounted.unwrap_or_else(|| Unmounted {
                drive: job.snapshot.clone(),
                original_view: None,
            }),
            Err(error) => {
                self.finish_operation(&job.envelope.id, &job.cancel, Err(error));
                self.automatic();
                return;
            }
        };
        let checkpoint = phase(&self.db, &job.envelope.id, PartitionPhase::Unmounted);
        if backup {
            let Some(source) = job.source.clone() else {
                self.finish_operation(&job.envelope.id, &job.cancel, Err("Partition unmounted; missing retained device pin; no backup collection or remount was started".into()));
                return;
            };
            let context = BackupContext {
                original: job.snapshot.clone(),
                source,
                claims: job.claims.clone(),
                restore_mounted: restores_mount(&job.envelope.request),
                unmounted_by_job,
                file_mode: file_mode(&job.envelope.request),
                read_only_mount: None,
                original_view,
            };
            let stopped = checkpoint.map_err(|error| format!("Partition is confirmed unmounted; checkpoint failed: {error}; no backup copy was started").into())
                .and_then(|()| {
                    if job.cancel.load(Ordering::Acquire) || self.closing.load(Ordering::Acquire) {
                        Err("Partition is unmounted; backup copy cancelled before admission. Local and RAM edits are retained".into())
                    } else { Ok(()) }
                });
            if let Err(error) = stopped {
                self.finish_partition_backup(job, context, Err(error));
            } else if context.file_mode == FileBackupMode::ReadOnly {
                self.start_read_only(job, context);
            } else {
                self.launch_bulk(
                    job.envelope,
                    drive,
                    job.config,
                    job.destination.into_iter().collect(),
                    Some(context),
                );
            }
        } else {
            let message = match checkpoint {
                Ok(()) => "Partition unmounted; RAM copy retained".into(),
                Err(error) => format!(
                    "Partition is confirmed unmounted; checkpoint failed: {error}; RAM copy retained"
                ),
            };
            self.finish_operation(&job.envelope.id, &job.cancel, Ok(message));
        }
        self.automatic();
    }

    fn finish_partition_backup(
        &mut self,
        mut job: Pending,
        context: BackupContext,
        result: Result<String>,
    ) {
        if !context.needs_restore() {
            self.finish_operation(&job.envelope.id, &job.cancel, result);
            return;
        }
        let state = self.state.clone();
        let operation = job.envelope.id.clone();
        let inventory = self.inventory.clone();
        let authority = self.authority.clone();
        job.stage = Stage::Restore(write_task(&self.partition_jobs, move || {
            let db = Store::existing(&state.join("drives.sqlite"), false);
            context.finish(
                db.as_ref().map_err(|error| error.to_string().into()),
                &operation,
                &inventory,
                &authority,
                result,
            )
        }));
        self.partition = Some(job);
    }

    fn retire_partition(&mut self, scope: &Scope) -> Result<()> {
        self.previews
            .lock()
            .map_err(|_| "Backup review storage unavailable")?
            .retain(|_, review| {
                !scope.overlap(&review.destination.scope())
                    && !review
                        .source
                        .as_ref()
                        .is_some_and(|root| scope.overlap(&root.scope()))
            });
        self.sync_roots
            .retain(|_, (a, b)| !scope.overlap(&a.scope()) && !scope.overlap(&b.scope()));
        self.unidentified_ram
            .retain(|_, root| !scope.overlap(&root.scope()));
        if let Some(watch) = &mut self.watch {
            watch.remove_scope(scope);
        }
        Ok(())
    }
}

pub(super) fn selector(request: &DriveRequest) -> Result<&str> {
    match request {
        DriveRequest::Eject { drive }
        | DriveRequest::Backup {
            drive,
            kind: BackupKind::Image,
            ..
        }
        | DriveRequest::ReadOnlyBackup { drive } => Ok(drive),
        _ => Err("Invalid pre-unmount request".into()),
    }
}
fn is_backup(request: &DriveRequest) -> bool {
    matches!(
        request,
        DriveRequest::Backup { .. } | DriveRequest::ReadOnlyBackup { .. }
    )
}

fn file_mode(request: &DriveRequest) -> FileBackupMode {
    match request {
        DriveRequest::ReadOnlyBackup { .. } => FileBackupMode::ReadOnly,
        _ => FileBackupMode::Live,
    }
}
fn restores_mount(request: &DriveRequest) -> bool {
    file_mode(request) == FileBackupMode::ReadOnly
        || matches!(
            request,
            DriveRequest::Backup {
                restore_mounted: true,
                ..
            }
        )
}
pub(super) fn phase(db: &Store, id: &str, phase: PartitionPhase) -> Result<()> {
    db.update_operation(id, |operation| {
        let partition = operation
            .partition
            .as_mut()
            .ok_or("Missing partition preparation journal")?;
        partition.phase = phase;
        if matches!(
            phase,
            PartitionPhase::CopyingImage | PartitionPhase::VerifyingImage
        ) {
            operation.bytes = 0;
        }
        if phase == PartitionPhase::Unmounted {
            partition.unmounted_by_job = partition.drive.mount.is_some();
        }
        operation.state = if matches!(
            phase,
            PartitionPhase::Flushing | PartitionPhase::Unmounting | PartitionPhase::Unmounted
        ) {
            "preparing"
        } else {
            "running"
        }
        .into();
        operation.message = phase.description().into();
        Ok(())
    })?
    .ok_or_else(|| "Missing accepted partition operation".into())
}
fn unmount_checked(
    drive: &Drive,
    selector: &str,
    inventory: &Inventory,
    unmount: &FilesystemAction,
    cancel: &AtomicBool,
    source: Option<&crate::device::Source>,
) -> Result<Drive> {
    if let Some(source) = source {
        source.validate()?;
    }
    if discovery::select(inventory()?, selector)? != *drive {
        return Err("Partition changed before unmount; refusing to unmount a replacement".into());
    }
    cancelled(cancel)?;
    if let Err(error) = unmount(drive) {
        let observed = inventory().and_then(|drives| discovery::select(drives, selector));
        let state = mount_state(observed);
        return Err(format!(
            "Unmount request failed: {error}; {state}. No backup copy was started"
        )
        .into());
    }
    if let Some(source) = source {
        source
            .validate()
            .map_err(|error| format!("Unmount completed; {error}. No backup copy was started"))?;
    }
    let observed = inventory().and_then(|drives| discovery::select(drives, selector))
        .map_err(|error| format!("Unmount completed; could not confirm current partition state: {error}. No backup copy was started"))?;
    if !same_partition(&observed, drive) || observed.mount.is_some() {
        return Err("Unmount returned, but partition identity or mount state could not be confirmed; image copy was not started".into());
    }
    Ok(observed)
}
pub(super) fn unmount(drive: &Drive) -> Result<()> {
    let result = filesystem_action(drive, "unmount", None);
    if !matches!(&result, Err(Error::Message(message)) if message.starts_with("UDisks requires permission"))
    {
        return result;
    }
    let mount = drive
        .mount
        .as_deref()
        .ok_or("Partition mount is unavailable")?;
    let mount_id = little_clip_core::kernel_interface::unique_mount_id(
        &little_clip_core::kernel_interface::pin(mount, true)?,
    )?;
    authorize_filesystem("unmount", serde_json::to_vec(&(drive, mount_id))?)
}

fn authorize_filesystem(verb: &str, admission: Vec<u8>) -> Result<()> {
    let helper = super::catalog_mounts::executable()?;
    let output = CommandRequest::new("pkexec")
        .arg("--disable-internal-agent")
        .arg(helper)
        .arg(format!("--{verb}-partition"))
        .stdin_bytes(admission)
        .timeout(Duration::MAX)
        .max_output_bytes(64 * 1024)
        .own_process_group()
        .die_with_parent()
        .run()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "Partition {verb} authorization failed; local and RAM edits retained: {}",
            output.stderr_lossy()
        )
        .into());
    }
    Ok(())
}

/// Revalidate an admitted partition after administrative authorization and unmount it.
///
/// # Errors
/// Returns an error for a changed partition, missing privilege or failed unmount.
pub fn authorized_partition_unmount(drive: &Drive, expected_mount_id: u64) -> Result<()> {
    // SAFETY: geteuid has no arguments or memory preconditions.
    if unsafe { libc::geteuid() } != 0 {
        return Err("Partition authority requires administrative authorization".into());
    }
    let mount = drive
        .mount
        .as_deref()
        .ok_or("The admitted partition has no mounted filesystem")?;
    let mount_id = little_clip_core::kernel_interface::unique_mount_id(
        &little_clip_core::kernel_interface::pin(mount, true)?,
    )?;
    if mount_id != expected_mount_id {
        return Err("Partition mount changed during administrative authorization".into());
    }
    // This runs after pkexec's prompt. The fresh inventory includes the kernel
    // disk sequence, so a returned device cannot inherit the old request.
    let source = crate::device::Source::capture(drive)?;
    source.validate()?;
    filesystem_action(drive, "unmount", None)
}
fn mount(drive: &Drive, view: Option<&MountView>) -> Result<()> {
    let result = filesystem_action(drive, "mount", view);
    if !matches!(&result, Err(Error::Message(message)) if message.starts_with("UDisks requires permission"))
    {
        return result;
    }
    authorize_filesystem("mount", serde_json::to_vec(&(drive, view))?)
}

/// Revalidate and mount a partition after administrative authorization.
///
/// # Errors
/// Returns an error for an invalid admission, missing privilege, changed partition or failed mount.
pub fn authorized_partition_mount(admission: &[u8]) -> Result<()> {
    // SAFETY: geteuid has no arguments or memory preconditions.
    if unsafe { libc::geteuid() } != 0 {
        return Err("Partition authority requires administrative authorization".into());
    }
    let (drive, view): (Drive, Option<MountView>) = serde_json::from_slice(admission)?;
    let source = crate::device::Source::capture(&drive)?;
    source.validate()?;
    let account = mounting_account()?;
    backup::run_udisks(async |connection| {
        let path = backup::udisks_path(&connection, &drive).await?;
        let proxy =
            backup::udisks_proxy(&connection, &path, "org.freedesktop.UDisks2.Filesystem").await?;
        let mut options = std::collections::HashMap::new();
        options.insert("auth.no_user_interaction", zbus::Variant::from(true));
        options.insert("as-user", zbus::Variant::from(account.as_str()));
        let mut mount_options = view
            .as_ref()
            .map_or_else(Vec::new, MountView::mount_options);
        if drive.read_only {
            mount_options.push("ro".into());
        }
        let mount_options = mount_options.join(",");
        options.insert("options", zbus::Variant::from(mount_options.as_str()));
        if let Some(view) = &view {
            options.insert("fstype", zbus::Variant::from(view.request_driver()));
        }
        source.validate()?;
        filesystem_target(&drive, true)?;
        let _: String = proxy
            .call("Mount", &(options,))
            .await
            .map_err(|error| error.to_string())?;
        Ok(())
    })
}
fn mounting_account() -> Result<String> {
    let caller: u32 = std::env::var("PKEXEC_UID")
        .map_err(|_| "Missing administrative authorization caller")?
        .parse()
        .map_err(|_| "Invalid administrative authorization caller")?;
    let account = CommandRequest::new("/usr/bin/id")
        .args(["-un", "--"])
        .arg(caller.to_string())
        .max_output_bytes(4096)
        .run()
        .map_err(|error| error.to_string())?;
    if !account.status.success() {
        return Err("Cannot identify the mounting user".into());
    }
    Ok(account.stdout_lossy().trim().to_owned())
}

fn filesystem_target(drive: &Drive, mounting: bool) -> Result<PathBuf> {
    // Choose the authority selector first. If its link disappears after
    // this point, UDisks must fail its lookup using the same selector.
    let target = disk_sequence_target(drive)?.unwrap_or_else(|| drive.device.clone());

    // Admission and the actual authority call can be separated by a wait.
    // A newly attached partition may already use the same /dev name.
    let selector = drive.device.to_str().ok_or("Invalid UDisks device name")?;
    let current = discovery::select(discovery::discover()?, selector)?;
    let expected_mount = if mounting { None } else { drive.mount.as_ref() };
    if !same_partition(&current, drive) || current.mount.as_ref() != expected_mount {
        return Err("Partition lifetime or mount changed before the UDisks request".into());
    }

    Ok(target)
}

fn disk_sequence_target(drive: &Drive) -> Result<Option<PathBuf>> {
    let Some(sequence) = drive.disk_sequence.filter(|&value| value != 0) else {
        return Ok(None);
    };
    let name = match drive.partition_layout.as_deref() {
        Some(PartitionLayout {
            number: Some(partition),
            ..
        }) => format!("{sequence}-part{partition}"),
        Some(_) => return Ok(None),
        None => sequence.to_string(),
    };
    let link = Path::new("/dev/disk/by-diskseq").join(name);
    match fs::canonicalize(&link) {
        // udisksctl matches this literal udev symlink against the block
        // object's links. Passing the canonical node would lose the lifetime.
        Ok(device) if device == fs::canonicalize(&drive.device)? => Ok(Some(link)),
        Ok(_) => Err("Disk-sequence link does not name the accepted partition".into()),
        // Some udev versions/devices do not publish a disk-sequence link.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn filesystem_action(drive: &Drive, verb: &str, view: Option<&MountView>) -> Result<()> {
    run_filesystem_request(filesystem_request(drive, verb, view)?, verb)
}

pub(super) fn filesystem_request(
    drive: &Drive,
    verb: &str,
    view: Option<&MountView>,
) -> Result<CommandRequest> {
    let device = filesystem_target(drive, verb == "mount")?;
    // UDisks resolves the selector before checking authorization. While a
    // prompt is open it can keep an old object whose device name has already
    // been reused. Administrative authorization runs before the helper performs
    // this fresh noninteractive filesystem request.
    let mut request = CommandRequest::new("udisksctl")
        .args([verb, "--no-user-interaction", "--block-device"])
        .arg(device);
    if verb == "mount" {
        if let Some(view) = view {
            request = request.args(["--filesystem-type", view.request_driver()]);
        }
        let mut options = view.map_or_else(Vec::new, MountView::mount_options);
        if drive.read_only {
            options.push("ro".into());
        }
        if !options.is_empty() {
            request = request.arg("--options").arg(options.join(","));
        }
    }
    // Keep the accepted authority request until its actual reply/child exit.
    Ok(request
        .timeout(Duration::MAX)
        .max_output_bytes(64 * 1024)
        .own_process_group()
        .die_with_parent())
}

pub(super) fn run_filesystem_request(request: CommandRequest, verb: &str) -> Result<()> {
    let output = request.run().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let detail = output.stderr_lossy();
        if detail.contains("org.freedesktop.UDisks2.Error.NotAuthorized") {
            return Err(format!(
                "UDisks requires permission to {verb} the partition. Use your desktop to {verb} it if needed. Local and RAM edits were retained."
            )
            .into());
        }
        return Err(
            format!("Could not {verb} partition; local and RAM edits retained: {detail}").into(),
        );
    }
    Ok(())
}
