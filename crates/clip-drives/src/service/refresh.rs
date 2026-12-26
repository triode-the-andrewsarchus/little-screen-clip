//! One retained status observer; fresh execution admission remains independent.
use super::*;
use little_clip_core::kernel_interface::{self, MountIdentity};
use std::collections::BTreeMap;
pub(super) const INITIAL_DISCOVERY: &str = "Checking mounted drives";
use little_clip_core::jobs::task::AcceptedWrite;

#[derive(PartialEq, Eq)]
enum MountedRoot {
    Unique(u64),
    Identity(MountIdentity),
}
impl MountedRoot {
    fn observe(drive: &Drive) -> Option<Self> {
        // Observation only. Fresh reconciliation admission owns its own pins.
        let pin = kernel_interface::pin(drive.mount.as_ref()?, true).ok()?;
        if let Ok(id) = kernel_interface::unique_mount_id(&pin) {
            return Some(Self::Unique(id));
        }
        MountIdentity::pinned(&pin).ok().map(Self::Identity)
    }
}

#[derive(PartialEq, Eq)]
struct MountedViews {
    primary: Option<MountedRoot>,
    btrfs: Vec<crate::mounts::Mount>,
}
impl MountedViews {
    fn observe_all(drives: &[Drive]) -> Vec<Self> {
        let mounts = if drives.iter().any(|drive| drive.filesystem == "btrfs") {
            crate::mounts::inventory().unwrap_or_default()
        } else {
            Vec::new()
        };
        drives
            .iter()
            .map(|drive| Self {
                primary: MountedRoot::observe(drive),
                btrfs: discovery::btrfs_views(drive, &mounts)
                    .unwrap_or_default()
                    .into_iter()
                    .cloned()
                    .collect(),
            })
            .collect()
    }
}

pub(super) struct Observation {
    drives: Result<Vec<Drive>>,
    mounts: Vec<MountedViews>,
    ram_availability: Result<BTreeMap<String, String>>,
}

fn ram_availability(
    database: &Path,
    config: &DriveConfig,
    drives: &[Drive],
) -> Result<BTreeMap<String, String>> {
    let (base, available) = ram_resources(config)?;
    let db = Store::existing(database, true)?;
    let destination =
        crate::ram::DestinationSpace::observe(&base.directory(Path::new(""), false)?)?;
    let reservations = crate::ram::Reservations::observe(
        config,
        &db.list("ram", 0, config.ram_max_sessions)?,
        &destination,
        available,
    )?;
    // The image budget grows with expanded file sizes and entry count. Use
    // the lower bound for the menu and repeat admission after the real scan.
    reservations.check(crate::ram::budget(config, 0, 0, 0)?)?;
    Ok(drives
        .iter()
        .filter(|drive| {
            drive.mount.is_some()
                && !drive.ambiguous
                && (1..config.ram_capacity_limit).contains(&drive.drive_capacity)
        })
        .filter_map(|drive| {
            crate::ram::budget(config, drive.capacity, 0, 0)
                .and_then(|minimum| reservations.check(minimum))
                .err()
                .map(|error| (drive.id.clone(), error.to_string()))
        })
        .collect())
}

fn observe(inventory: &Inventory, config: &DriveConfig, database: &Path) -> Observation {
    let drives = inventory();
    let mounts = drives
        .as_ref()
        .map(|drives| MountedViews::observe_all(drives))
        .unwrap_or_default();
    let ram_availability =
        ram_availability(database, config, drives.as_deref().unwrap_or_default());
    Observation {
        drives,
        mounts,
        ram_availability,
    }
}

pub(super) struct Refresh {
    inventory: Inventory,
    database: PathBuf,
    jobs: little_clip_core::jobs::BackgroundJobs,
    desired: Option<DriveConfig>,
    pending: Option<(DriveConfig, AcceptedWrite<Result<Observation>>)>,
    again: bool,
    observed: bool,
    mounts: Vec<MountedViews>,
}
impl Refresh {
    pub(super) fn new(inventory: Inventory, database: PathBuf) -> Self {
        Self {
            inventory,
            database,
            jobs: little_clip_core::jobs::BackgroundJobs::new_named(1, 1, "drive-status"),
            desired: None,
            pending: None,
            again: false,
            observed: false,
            mounts: Vec::new(),
        }
    }
    pub(super) fn busy(&self) -> bool {
        self.pending.is_some() || self.again
    }
    pub(super) fn request(&mut self, config: &DriveConfig, fresh: bool) {
        self.desired = Some(config.clone());
        if let Some((active, _)) = &self.pending {
            self.again |= fresh || active != config;
        } else {
            let inventory = self.inventory.clone();
            let database = self.database.clone();
            let worker_config = config.clone();
            let task = write_task(&self.jobs, move || {
                Ok(observe(&inventory, &worker_config, &database))
            });
            self.pending = Some((config.clone(), task));
        }
    }
    fn poll(&mut self) -> Option<(DriveConfig, Result<Observation>)> {
        let delivered = self.pending.as_ref()?.1.poll()?;
        let (config, _) = self.pending.take().expect("delivered drive refresh");
        if std::mem::take(&mut self.again) {
            let desired = self.desired.clone().expect("queued refresh configuration");
            self.request(&desired, false);
        }
        Some((config, write_result(delivered)))
    }
}

impl Owner {
    pub(super) fn request_refresh(&mut self, fresh: bool) {
        if self.closing.load(Ordering::Acquire) && !fresh {
            return;
        }
        if self
            .refresh
            .desired
            .as_ref()
            .is_some_and(|old| old != &self.config)
            && let Ok(mut status) = self.shared.lock()
        {
            status.ram_unavailable = Some("Checking RAM storage availability".into());
            status.ram_unavailable_by_drive.clear();
        }
        self.refresh.request(&self.config, fresh);
    }
    pub(super) fn poll_refresh(&mut self) {
        let Some((config, result)) = self.refresh.poll() else {
            return;
        };
        let observed = std::mem::replace(&mut self.refresh.observed, true);
        if self.accept_refresh(&config, result) {
            // The first status observation establishes no prior cache lifetime.
            // Concurrent preparation has already verified its own fresh source.
            if observed {
                self.sync_roots.clear();
                self.sync_epoch = self.sync_epoch.wrapping_add(1);
            }
            if !self.closing.load(Ordering::Acquire) {
                self.automatic();
            }
        }
        let _ = self.publish_policy(false);
    }
    fn accept_refresh(&mut self, config: &DriveConfig, result: Result<Observation>) -> bool {
        let mut status = match self.shared.lock() {
            Ok(status) => status,
            Err(_) => return false,
        };
        let previous = status.drives.clone();
        let mut mounts = Vec::new();
        match result {
            Ok(observed) => {
                mounts = observed.mounts;
                match observed.drives {
                    Ok(drives) => {
                        status.drives = drives;
                        status.discovery_error = None;
                    }
                    Err(error) => {
                        status.drives.clear();
                        status.discovery_error = Some(error.to_string());
                    }
                }
                if config == &self.config {
                    status.ram_unavailable = observed
                        .ram_availability
                        .as_ref()
                        .err()
                        .map(ToString::to_string);
                    status.ram_unavailable_by_drive = observed.ram_availability.unwrap_or_default();
                }
            }
            Err(error) => {
                status.drives.clear();
                status.discovery_error = Some(error.to_string());
                if config == &self.config {
                    status.ram_unavailable = Some("RAM availability observation failed".into());
                    status.ram_unavailable_by_drive.clear();
                }
            }
        }
        status.backup_directory = self.config.backup_directory.clone();
        status.config = self.config.clone();
        let previous_mounts = std::mem::replace(&mut self.refresh.mounts, mounts);
        previous != status.drives || previous_mounts != self.refresh.mounts
    }
}
