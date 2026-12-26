//! The hidden ordinary directory stays unavailable until every unmount owner exits.
use super::*;
use little_clip_core::{drives::StorageIdentity, kernel_interface::MountLifetime};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Record {
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    base: StorageIdentity,
    lease: StorageIdentity,
    mode: u32,
    mounted: Option<MountLifetime>,
    #[serde(default)]
    parent_guard: Option<ParentGuard>,
}
#[derive(Serialize, Deserialize)]
struct ParentGuard {
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    identity: StorageIdentity,
    mode: u32,
}

impl Record {
    fn capture(path: &Path, base: &File, lease: &File) -> Result<Self> {
        if kernel_interface::classify_handle(base)?.protected() {
            return Err("Catalog target is not an ordinary directory".into());
        }
        Ok(Self {
            path: path.into(),
            base: Root::open(&crate::root::anchor(base))?.storage_identity()?,
            lease: StorageIdentity::pinned(lease)?,
            mode: base.metadata()?.permissions().mode() & 0o7777,
            mounted: None,
            parent_guard: None,
        })
    }
}

pub(in crate::service) struct Reservation {
    state: Root,
    parent: File,
    pub lock: File,
    id: String,
    base: Option<File>,
    record: Record,
}
impl Reservation {
    fn lock(state: &Path, id: &str) -> Result<(Root, File, File)> {
        let state = Root::open(state)?;
        let parent = state.directory(Path::new("catalog-controls"), true)?;
        let path = crate::root::anchor(&parent).join(id);
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        if !file.metadata()?.is_file() {
            return Err("Catalog control lease is not an ordinary file".into());
        }
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock)
                    if started.elapsed() < Duration::from_secs(10) =>
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(error) => {
                    return Err(format!(
                        "Catalog control is still owned by an earlier helper: {error}"
                    )
                    .into());
                }
            }
        }
        file.sync_all()?;
        File::open(crate::root::anchor(&parent))?.sync_all()?;
        Ok((state, parent, file))
    }

    pub fn prepare(state: &Path, id: &str, path: &Path, db: &Store) -> Result<Self> {
        let (state, parent, lock) = Self::lock(state, id)?;
        let base = crate::root::pin_recorded_directory(path)?;
        let (record, recovering) = match db.get("catalog-target", id)? {
            Some(record) => (record, true),
            None => (Record::capture(path, &base, &lock)?, false),
        };
        let mut reservation = Self {
            state,
            parent,
            lock,
            id: id.into(),
            record,
            base: Some(base),
        };
        if recovering {
            reservation.restore(db)?;
        }
        let base = File::open(crate::root::anchor(
            reservation.base.as_ref().expect("retained ordinary target"),
        ))?;
        reservation.record.path = path.into();
        reservation.record.mode = base.metadata()?.permissions().mode() & 0o7777;
        reservation.record.mounted = None;
        reservation.base = Some(base);
        reservation.validate()?;
        let transaction = db.0.unchecked_transaction()?;
        db.0.execute("UPDATE version SET value=MAX(value,8)", [])?;
        db.put("catalog-target", id, &reservation.record)?;
        transaction.commit()?;
        Ok(reservation)
    }

    pub fn recover(state: &Path, id: &str, db: &Store) -> Result<Option<Self>> {
        let Some(record) = db.get("catalog-target", id)? else {
            return Ok(None);
        };
        let (state, parent, lock) = Self::lock(state, id)?;
        let reservation = Self {
            state,
            parent,
            lock,
            id: id.into(),
            base: None,
            record,
        };
        reservation.validate()?;
        Ok(Some(reservation))
    }

    pub fn arm(&mut self, db: &Store, mount: &Mount) -> Result<()> {
        self.validate()?;
        let pin = kernel_interface::pin(&mount.target, true)?;
        let lifetime = MountLifetime::capture(&pin)?;
        if lifetime.identity.mount != mount.id
            || mounts::at_target(&mounts::inventory()?, &mount.target)? != Some(mount)
        {
            return Err("Catalog mount changed before reserving its target".into());
        }
        let base = self
            .base
            .as_ref()
            .ok_or("Catalog ordinary target is missing")?;
        set_permissions(base, 0o000, 0o777)?;
        base.sync_all()?;
        self.record.mounted = Some(lifetime);
        db.put("catalog-target", &self.id, &self.record)?;
        Ok(())
    }

    pub fn require_mount(&self, mount: &Mount) -> Result<()> {
        self.validate()?;
        let lifetime = self.record.mounted.as_ref().ok_or(
            "Catalog target reservation was interrupted before confirmation; externally unmount the old view before retrying",
        )?;
        let pin = kernel_interface::pin(&mount.target, true)?;
        // Unmount admission identifies a mount, not a payload inode. A dead
        // FUSE server cannot answer getattr after its cache expires.
        if lifetime.namespace != kernel_interface::Namespace::current()
            || lifetime.boot != kernel_interface::current_boot_id()?
            || kernel_interface::unique_mount_id(&pin)? != lifetime.unique_mount
            || lifetime.identity.mount != mount.id
        {
            return Err("Catalog target reservation belongs to a different mount".into());
        }
        Ok(())
    }

    pub fn restore(&mut self, db: &Store) -> Result<()> {
        self.validate()?;
        self.restore_parent(db, None)?;
        let recovered;
        let base = if let Some(base) = &self.base {
            base
        } else {
            recovered = crate::root::pin_recorded_directory(&self.record.path)?;
            &recovered
        };
        if kernel_interface::classify_handle(base)?.protected()
            || Root::open(&crate::root::anchor(base))?.storage_identity()? != self.record.base
        {
            return Err("Catalog ordinary target changed; retaining its reservation".into());
        }
        // A recovered O_PATH pin cannot be fchmod'ed. Its proc descriptor still
        // addresses the captured ordinary directory, even after a parent rename.
        set_permissions(base, self.record.mode, 0o7777)?;
        File::open(crate::root::anchor(base))?.sync_all()?;
        db.remove("catalog-target", &self.id)?;
        Ok(())
    }

    pub fn unmount(&mut self, db: &Store, mount: &Mount) -> Result<()> {
        self.require_mount(mount)?;
        let Some(parent) = pin_unmount_parent(mount)? else {
            return Ok(());
        };
        self.reserve_parent(db, &parent, &mount.target)?;
        let name = mount
            .target
            .file_name()
            .ok_or("Catalog mount has no name")?;
        let command = remove_mount(&parent, name, &self.lock);
        // CommandRequest retains and reaps the actual helper. Its inherited
        // lease also prevents restart from releasing the slot prematurely.
        self.restore_parent(db, Some(&parent))?;
        if !mount_absent(&mounts::inventory()?, mount.id, &mount.target) {
            command?;
            return Err("Catalog unmount reported success but its mount is still present or the target changed".into());
        }
        Ok(())
    }

    fn reserve_parent(&mut self, db: &Store, parent: &File, target: &Path) -> Result<()> {
        if self.record.parent_guard.is_none() {
            self.record.parent_guard = Some(ParentGuard {
                path: target.parent().ok_or("Catalog mount has no parent")?.into(),
                identity: Root::open(&crate::root::anchor(parent))?.storage_identity()?,
                mode: parent.metadata()?.permissions().mode() & 0o7777,
            });
            db.put("catalog-target", &self.id, &self.record)?;
        }
        let guarded = self
            .record
            .parent_guard
            .as_ref()
            .expect("saved parent guard");
        if Root::open(&crate::root::anchor(parent))?.storage_identity()? != guarded.identity {
            return Err("Catalog mount parent changed; retaining its reservation".into());
        }
        set_permissions(parent, guarded.mode & !0o222, 0o222)?;
        File::open(crate::root::anchor(parent))?.sync_all()?;
        Ok(())
    }

    fn restore_parent(&mut self, db: &Store, retained: Option<&File>) -> Result<()> {
        let Some(guarded) = &self.record.parent_guard else {
            return Ok(());
        };
        let recovered;
        let parent = if let Some(parent) = retained {
            parent
        } else {
            recovered = crate::root::pin_recorded_directory(&guarded.path)?;
            &recovered
        };
        if kernel_interface::classify_handle(parent)?.protected()
            || Root::open(&crate::root::anchor(parent))?.storage_identity()? != guarded.identity
        {
            return Err("Catalog mount parent changed; retaining its permissions journal".into());
        }
        set_permissions(parent, guarded.mode, 0o7777)?;
        File::open(crate::root::anchor(parent))?.sync_all()?;
        self.record.parent_guard = None;
        db.put("catalog-target", &self.id, &self.record)?;
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        self.state.validate()?;
        let current = fs::symlink_metadata(crate::root::anchor(&self.parent).join(&self.id))?;
        let held = self.lock.metadata()?;
        if !current.is_file()
            || current.dev() != held.dev()
            || current.ino() != held.ino()
            || StorageIdentity::pinned(&self.lock)? != self.record.lease
        {
            return Err("Catalog control lease was replaced; retaining its reservation".into());
        }
        Ok(())
    }
}

fn set_permissions(directory: &File, mode: u32, mask: u32) -> Result<()> {
    fs::set_permissions(
        crate::root::anchor(directory),
        fs::Permissions::from_mode(mode),
    )?;
    if directory.metadata()?.permissions().mode() & mask != mode & mask {
        return Err(
            "Catalog target filesystem cannot enforce its recorded reservation permissions".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target_fixture() -> (tempfile::TempDir, Store, PathBuf) {
        let temp = tempfile::tempdir().unwrap();
        let db = Store::open(&temp.path().join("drives.sqlite")).unwrap();
        let path = temp.path().join("view");
        fs::create_dir(&path).unwrap();
        (temp, db, path)
    }

    #[test]
    fn prepared_target_recovers_permissions_and_rejects_a_replaced_directory() {
        let (temp, db, path) = target_fixture();
        let state = temp.path();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        let reservation = Reservation::prepare(state, "owned", &path, &db).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        drop(reservation);
        let reservation = Reservation::prepare(state, "owned", &path, &db).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o750
        );
        drop(reservation);
        fs::rename(&path, state.join("original")).unwrap();
        fs::create_dir(&path).unwrap();
        let original = fs::metadata(&path).unwrap().permissions().mode();
        assert!(Reservation::prepare(state, "owned", &path, &db).is_err());
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode(), original);
        assert!(
            db.get::<Record>("catalog-target", "owned")
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn replaced_lease_cannot_release_an_earlier_targets_reservation() {
        let (temp, db, path) = target_fixture();
        let state = temp.path();
        let reservation = Reservation::prepare(state, "owned", &path, &db).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        drop(reservation);
        fs::rename(
            state.join("catalog-controls/owned"),
            state.join("catalog-controls/old"),
        )
        .unwrap();
        fs::write(state.join("catalog-controls/owned"), b"").unwrap();
        assert!(Reservation::recover(state, "owned", &db).is_err());
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0);
        assert!(
            db.get::<Record>("catalog-target", "owned")
                .unwrap()
                .is_some()
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn inherited_native_lease_outlives_its_parent_reservation() {
        let (temp, db, path) = target_fixture();
        let state = temp.path();
        let reservation = Reservation::prepare(state, "owned", &path, &db).unwrap();
        let ready = state.join("ready");
        let (request, _) = CommandRequest::new("sh")
            .args(["-c", "printf ready > \"$1\"; exec sleep 30", "owned-lease"])
            .arg(&ready)
            .die_with_parent()
            .inherit_handle(&reservation.lock)
            .unwrap();
        let mut child = crate::test_child::Owned(request.build_command().spawn().unwrap());
        let started = Instant::now();
        while !ready.exists() {
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(request);
        drop(reservation);
        let probe = File::open(state.join("catalog-controls/owned")).unwrap();
        assert!(matches!(
            probe.try_lock(),
            Err(std::fs::TryLockError::WouldBlock)
        ));
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        probe.try_lock().unwrap();
    }
}
